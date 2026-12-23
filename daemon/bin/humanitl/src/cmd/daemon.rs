//! `humanitl daemon status` und `humanitl daemon install`, und sein
//! Gegenstück `humanitl daemon uninstall` (HUM-077).
//!
//! `status` ist ein dünner Client (ADR-018): verbinden, `GetInfo` rufen,
//! ausgeben. Was der Daemon kann, sagt er selbst; die Kommandozeile erfindet
//! nichts dazu.
//!
//! `install` ist das eine Unterkommando, das etwas auf dem Rechner des
//! Menschen zurücklässt. Was es schreibt und wohin, steht in [`crate::cmd::unit`];
//! hier steht, was drum herum geschieht, und das sind vier Zusagen:
//!
//! - **Es zeigt die Datei, bevor es sie schreibt.** Der ganze Text der Unit
//!   und beide `systemctl`-Aufrufe gehen vor dem ersten Schreibzugriff auf
//!   `stderr`, an [`crate::render::Renderer`] vorbei ([`announce`]); `-q`
//!   schaltet das nicht ab. Unter `--json` liest ein Programm, und dem gehört
//!   ein Objekt auf `stdout` und ein leeres `stderr` (`docs/cli.md`): Text und
//!   Befehle stehen dann in diesem Objekt (`unit_text`, `commands`).
//! - **Erst die Prüfungen, dann die Kopie.** Aus einem `AppImage` werden
//!   Daemon, Shim, Domain-Katalog und Sandbox-Profil nach
//!   `~/.local/lib/humanitl/<version>.<stempel>/` kopiert ([`image`]). Das
//!   geschieht erst nach der Ankündigung und nach jeder Prüfung, die den Lauf
//!   ablehnen kann (`DAEMON_005`, `DAEMON_010`); scheitert danach
//!   noch etwas, zeigt `current` wieder dorthin, wohin es vorher zeigte, und
//!   die neue Kopie geht ([`Staged`]).
//! - **`--print` schreibt nichts.** Wer erst lesen will, bekommt genau
//!   dieselbe Datei zu sehen, die der Aufruf ohne den Schalter schriebe.
//! - **Die Units des Pakets werden nicht kopiert.** Liegen sie unter
//!   `/usr/lib/systemd/user`, schreibt der Befehl nichts und aktiviert Socket
//!   und Dienst des Pakets ([`install_packaged`], HUM-053). Eine eigene
//!   ältere Unit unter `~/.config/systemd/user`, die sie verdeckte, legt es
//!   vorher beiseite; eine fremde lässt es liegen und bricht ab (HUM-211,
//!   HUM-167). Das gilt nicht aus
//!   einem `AppImage` und nicht mit `--bin-dir`: Beide nennen ausdrücklich
//!   einen anderen Daemon.
//! - **Nie mit `sudo`.** Der Daemon ist ein Nutzerdienst; jeder Aufruf hier
//!   ist `systemctl --user`.
//! - **Ein Fehlschlag lässt nichts liegen.** Nimmt systemd die Unit nicht an,
//!   wird der Zustand von vorher wiederhergestellt — die Datei **und** die
//!   Verweise, die `enable --now` angelegt hat — und `daemon-reload` noch
//!   einmal gefahren, damit auch systemds Bild davon stimmt.
//!
//! Die erste Zusage hängt an der Reihenfolge in [`install`]: Der Plan aus
//! [`crate::cmd::unit::prepare`] steht fest, bevor [`announce`] etwas sagt.
//! `prepare` liest nur, also ist vor der Ankündigung nach wie vor nichts
//! geschrieben — aber die Ankündigung nennt jetzt, was wirklich geschieht, und
//! nicht, was ein Aufruf im Regelfall täte.

use std::path::{Path, PathBuf};
use std::time::Duration;

use humanitl_config::system_tool::{NoTool, SystemTool, find_tool};
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::{PROTO_MAJOR, PROTO_MINOR, v1};
use humanitl_sandbox::userns;
use serde_json::json;

use crate::cli::{DaemonCmd, InstallArgs, LogsArgs};
use crate::cmd::{Context, EXIT_OK, Failure, status_diagnostic, unit};
use crate::render::{table, tick};

mod agent_session;
mod image;
mod launchd;
mod manager;
mod packaged;
pub(crate) mod retire;
mod running;
mod uninstall;

use packaged::{install_packaged, packaged_units};
use uninstall::uninstall;

/// Wie lange ein `systemctl`-Aufruf höchstens dauern darf.
///
/// Ohne Frist hinge `daemon install` an einem systemd, das seinen Bus nicht
/// findet — und der Mensch säße vor einem Befehl, der eine Datei geschrieben
/// hat und nicht mehr zurückkommt.
const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(20);

/// Das Wort, unter dem `--print` in der Ausgabe steht.
const PRINT_ACTION: &str = "print";

/// Wie lange `daemon install` auf die erste Antwort des Daemons wartet.
///
/// Der Befehl ist erst fertig, wenn der Dienst redet. Ohne diese Runde endete
/// er mit einem Häkchen hinter `systemctl`, während der Daemon längst
/// abgestürzt wäre, und der Mensch erführe es beim nächsten Befehl.
const READY_TIMEOUT: Duration = Duration::from_secs(5);

/// Der Abstand zwischen zwei Versuchen, den Daemon zu erreichen.
const READY_PAUSE: Duration = Duration::from_millis(100);

/// Das Verzeichnis unter `$HOME`, in das ein `AppImage` seine Binaries legt.
///
/// Der Pfad `/tmp/.mount_*` eines laufenden `AppImage`s verschwindet mit dem
/// Prozess; ein `ExecStart` darauf zeigte beim nächsten Anmelden ins Leere
/// (HUM-070). Deshalb werden Daemon und Shim herauskopiert, und mit ihnen
/// Katalog und Profil, die der Daemon neben sich sucht (HUM-165, [`image`]).
const LIB_DIR: &str = ".local/lib/humanitl";

/// Der Name des Verweises auf die zuletzt installierte Fassung.
const CURRENT_LINK: &str = "current";

/// Die Variablen, die `systemctl --user` mitbekommt.
///
/// Nicht die ganze Umgebung: In ihr stehen Tokens und Schlüssel des Nutzers.
/// Nicht die leere: Ohne `$XDG_RUNTIME_DIR` und `$DBUS_SESSION_BUS_ADDRESS`
/// findet `systemctl --user` den Bus der Sitzung nicht und antwortet „Failed
/// to connect to user scope bus" — dieselbe Lehre wie in
/// `humanitl_sandbox::doctor` (HUM-075, Punkt 5).
const SESSION_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Was `journalctl` von der Umgebung bekommt: die Sitzung, das Terminal für
/// die Farben, Sprache und Zeitzone.
const JOURNAL_ENV: &[&str] = &[
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
    "TERM",
    "NO_COLOR",
    "LANG",
    "LC_ALL",
    "LC_TIME",
    "TZ",
];

/// Führt `humanitl daemon <cmd>` aus.
///
/// # Errors
///
/// `DAEMON_001`, wenn kein Daemon antwortet, `DAEMON_002`, wenn er eine
/// andere Major-Version des Vertrags spricht, `DAEMON_005` bis `DAEMON_008`,
/// `DAEMON_010` und `DAEMON_011` für die Wege, auf denen `install` nicht
/// durchkommt, `DAEMON_010` und `DAEMON_012` für `logs`, `DAEMON_005`,
/// `DAEMON_010` und `DAEMON_014` für `uninstall`.
pub async fn run(ctx: &Context, cmd: &DaemonCmd) -> Result<u8, Failure> {
    // Unter macOS ist der Dienst ein launchd-Agent, keine systemd-Unit
    // (HUM-324).
    if cfg!(target_os = "macos") {
        return launchd::run(ctx, cmd).await;
    }
    refuse_root(cmd, humanitl_config::system_tool::runs_as_root())?;
    match cmd {
        DaemonCmd::Status => status(ctx).await,
        DaemonCmd::Install(args) => {
            let appimage = ctx.env.non_empty("APPIMAGE").is_some();
            if let Some(image) = ctx.env.non_empty("APPIMAGE")
                && let Err(why) = record_appimage(&ctx.paths.data_dir(), Path::new(image))
            {
                ctx.render
                    .detail(&format!("the AppImage path was not recorded: {why}"));
            }
            let mut skip = args.refresh.then(|| refresh_skip(ctx, appimage)).flatten();
            // Erneuern heißt neu starten. Ohne Prüfung beendete der Neustart
            // eine laufende Sitzung, sobald ein neues AppImage startet, etwa
            // nach einem Update aus der App (HUM-382, Review). Erst wenn der
            // Daemon selbst sagt, dass ihn nichts hält, und geendet hat, wird
            // `current` umgestellt; sonst bleibt die Kopie, wie sie ist, und
            // der nächste Start des AppImages versucht es wieder.
            if args.refresh && skip.is_none() {
                let outcome = retire::outcome(ctx).await;
                // Ein Daemon vor Vertrag 1.19 kennt die Bitte nicht; für ihn
                // gilt dieselbe Regel wie im Neustart der App: weiter nur,
                // wenn ein frisches `Sandbox(Status)` keine Sitzung zeigt.
                let old_daemon_idle = if outcome == retire::Outcome::Unsupported {
                    match ctx.connect_running().await {
                        Ok(mut client) => {
                            agent_session::ask(&mut client).await
                                == agent_session::AgentSession::None
                        }
                        Err(_) => false,
                    }
                } else {
                    false
                };
                skip = refresh_gate(outcome, old_daemon_idle);
                if outcome == retire::Outcome::Retired {
                    wait_until_gone(ctx).await;
                }
            }
            match skip {
                Some(skip) => {
                    report_refresh_skip(ctx, &skip);
                    Ok(EXIT_OK)
                }
                None => install(ctx, args).await,
            }
        }
        DaemonCmd::Logs(args) => logs(ctx, args),
        DaemonCmd::Restart => restart(ctx).await,
        DaemonCmd::Uninstall(args) => uninstall(ctx, args).await,
        DaemonCmd::RetireIfIdle => retire::retire_if_idle(ctx).await,
    }
}

/// Was aus dem Versuch wurde, systemd von der Unit zu erzählen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activation {
    /// `daemon-reload` und `enable --now` sind durchgelaufen.
    Enabled,
    /// `--no-start`: Es wurde nichts gerufen.
    Skipped,
    /// Es gibt kein `systemctl` in `PATH`. Die Unit liegt trotzdem richtig da.
    NoSystemctl,
}

impl Activation {
    /// Das Wort für die Ausgabe.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Skipped => "skipped",
            Self::NoSystemctl => "no systemctl",
        }
    }
}

/// `daemon install`.
async fn install(ctx: &Context, args: &InstallArgs) -> Result<u8, Failure> {
    let current = std::env::current_exe().map_err(|error| {
        Failure::new(
            Diagnostic::builder(codes::DAEMON_007, Severity::Blocking)
                .why(format!(
                    "the path of the running humanitl could not be read ({error}), so the unit \
                     has no ExecStart to name"
                ))
                .build(),
        )
    })?;
    let source = args.bin_dir.clone().unwrap_or_else(|| {
        current
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    });
    let appimage = ctx.env.non_empty("APPIMAGE").is_some();
    if let Some(units) = packaged_units(ctx, args, appimage) {
        return install_packaged(ctx, args, &units).await;
    }
    let daemon = exec_start(ctx, args, &current, &source, appimage)?;
    let contents = unit::render(&daemon, userns_restricted(ctx)).map_err(Failure::new)?;
    let path = unit::unit_path(&ctx.paths);
    let systemctl = systemctl_or_note(ctx);
    let names = [unit::UNIT_NAME];
    let commands = planned_commands(args.no_start, systemctl.as_ref(), &names);

    // Ohne Nutzersitzung nimmt systemd die Unit nicht an. Das steht vor dem
    // ersten Schreibzugriff fest, und der Befund nennt den einen Fix, der
    // hilft, statt nach einem gescheiterten `systemctl` ein `DAEMON_008` mit
    // `systemctl --user status` vorzuschlagen, das ebenso scheitert.
    require_user_session(ctx, args)?;

    let mut result = InstallReport {
        unit: &path,
        exec_start: &daemon,
        unit_text: Some(&contents),
        commands: &commands,
        enable: &names,
        action: PRINT_ACTION,
        activation: Activation::Skipped,
        binaries: None,
        restarted: false,
        ready: None,
        set_aside: None,
        shadowed_by: None,
    };
    if args.print {
        if !ctx.render.is_json() {
            announce(
                &headline(&path, None),
                &contents,
                args,
                systemctl.as_ref(),
                &names,
            );
        }
        report(ctx, &result);
        return Ok(EXIT_OK);
    }

    // Erst den Plan, dann die Ankündigung. [`unit::prepare`] liest nur; es
    // schreibt nichts, und die Zusage „sichtbar, bevor es geschieht" bleibt
    // damit unberührt. Umgekehrt wäre die Ankündigung eine Behauptung: Liegt
    // dort die Unit von jemand anderem (`DAEMON_005`) oder steht schon genau
    // dieser Text da, dann hätte der Mensch gelesen, dass seine Datei
    // geschrieben wird, und geschrieben wird sie nicht.
    let plan = unit::prepare(&path, &contents).map_err(Failure::new)?;
    if !ctx.render.is_json() {
        announce(
            &headline(&path, Some(&plan)),
            &contents,
            args,
            systemctl.as_ref(),
            &names,
        );
    }

    let staged = appimage
        .then(|| stage(ctx, &source))
        .transpose()
        .map_err(Failure::new)?;
    let written = UnitOnDisk {
        path: &path,
        plan: &plan,
    };
    // Der Stand der Aktivierung vor diesem Lauf, für die Rücknahme nach einem
    // gescheiterten Neustart ([`restart_service`]).
    let enabled_before = unit::Enablement::read_for(&unit::unit_dir(&ctx.paths), &names);
    let finished = match unit::write(&path, &contents, &plan) {
        Ok(()) => start(ctx, args, systemctl.as_ref(), &names, &written).await,
        Err(diagnostic) => Err(Failure::new(diagnostic)),
    };
    // Scheitert es, ist die Unit zurückgenommen (`activate`) oder nie
    // geschrieben worden; also zeigt auch `current` wieder dorthin, wohin es
    // vorher zeigte. Sonst startete die alte Unit die neuen Binaries.
    //
    let started = match finished {
        Ok(started) => started,
        Err(failure) => {
            return Err(take_back(ctx, systemctl.as_ref(), staged.as_ref(), failure).await);
        }
    };

    let (restarted, ready) = settle(
        ctx,
        systemctl.as_ref(),
        &started,
        &written,
        staged.as_ref(),
        &enabled_before,
    )
    .await?;
    result.action = plan.as_str();
    result.activation = started.activation;
    result.binaries = staged.as_ref().map(|staged| staged.dir.as_path());
    result.restarted = restarted;
    result.ready = ready.as_deref();
    report(ctx, &result);
    Ok(EXIT_OK)
}

/// Ob `AppArmor` hier Nutzer-Namensräume sperrt (GitHub #343).
///
/// `HUMANITL_USERNS_RESTRICTION_FILE` nennt eine andere Datei als den Schalter
/// des Kernels; nur für Tests, wie `HUMANITL_SYSTEM_UNIT_DIR`.
fn userns_restricted(ctx: &Context) -> bool {
    match ctx.env.non_empty("HUMANITL_USERNS_RESTRICTION_FILE") {
        Some(file) => userns::restriction_in(Path::new(&file)),
        None => userns::restriction_in_force(),
    }
}

/// Nimmt die Kopie nach einer gescheiterten Aktivierung zurück
/// ([`Staged::restore`]), wenn es eine gibt, und reicht den Befund `failure`
/// unverändert weiter.
///
/// Ohne Prüfung des Ergebnisses: Hier startet danach nichts mehr, und der
/// Befund, der gleich zurückgeht, sagt, warum.
///
/// Was systemd über den Hauptprozess sagt, entscheidet mit, ob die neue Kopie
/// gehen darf: `enable --now` kann den Daemon aus ihr gestartet haben, bevor
/// es scheiterte (HUM-210). Ohne `systemctl` hat dieser Lauf systemd nicht
/// gerufen, also auch nichts aus der Kopie gestartet; dann prüft allein
/// `/proc`.
async fn take_back(
    ctx: &Context,
    systemctl: Option<&SystemTool>,
    staged: Option<&Staged>,
    failure: Failure,
) -> Failure {
    let Some(staged) = staged else {
        return failure;
    };
    let main = match systemctl {
        Some(systemctl) => main_pid(ctx, systemctl).await,
        None => running::MainPid::Absent,
    };
    let _ = staged.restore(main);
    failure
}

/// Was nach einer gelungenen Aktivierung noch geschieht: der Neustart, wenn
/// dieser Lauf geändert hat, was der Dienst startet, und danach das Aufräumen
/// alter Kopien. Dazu, ob neu gestartet wurde, und was der Daemon danach
/// sagt ([`wait_for_daemon`]).
///
/// `enable --now` startet einen Dienst, der nicht läuft, und lässt einen
/// laufenden in Ruhe. Hat dieser Lauf geändert, was `ExecStart` startet --
/// eine neue Kopie hinter `current` oder eine ersetzte Unit --, liefe der alte
/// Daemon sonst weiter, bis sich jemand abmeldet (HUM-077). Deshalb wird nach
/// jeder Kopie aus einem `AppImage` neu gestartet (HUM-210), auch nach der
/// ersten: Lief vorher schon ein Dienst dieses Namens, etwa aus einer Unit
/// unter `/etc` oder `/usr/lib`, die die neue jetzt verdeckt, ließe
/// `enable --now` ihn laufen, und das Update wirkte erst nach dem nächsten
/// Anmelden. Hat `enable --now` den Dienst eben erst aus der neuen Kopie
/// gestartet, kostet der Neustart nur einen zweiten Start.
///
/// Neu gestartet wird mit `try-restart` (HUM-210): Nach einem gelungenen
/// `enable --now` läuft der Dienst, und dann tut es dasselbe wie `restart`.
/// Ist er dazwischen abgestürzt, steht `current` schon auf der neuen Kopie,
/// und `Restart=on-failure` startet ihn von dort.
///
/// Alte Kopien gehen erst, wenn nachweislich niemand mehr aus ihnen läuft
/// (HUM-210, Befund M8): Die Aktivierung ist gelaufen, der Daemon antwortet mit
/// genau dieser Fassung, und kein Prozess kann sein Programm aus der Kopie
/// haben ([`running::runs_from`], im Zweifel bleibt sie). Sonst bleiben sie
/// liegen, und ein späterer Lauf räumt sie weg ([`Staged::retire_strays`]).
/// Ohne diese Prüfung verlöre ein Daemon, den der Neustart nicht erreicht hat,
/// mit seiner Kopie den Shim, und jede Sandbox scheiterte bis zum nächsten
/// Neustart mit `SANDBOX_011`. Ohne Aktivierung (`--no-start`, kein
/// `systemctl`) wird ohnehin nichts geräumt (HUM-077, Fallstricke).
async fn settle(
    ctx: &Context,
    systemctl: Option<&SystemTool>,
    started: &Started,
    written: &UnitOnDisk<'_>,
    staged: Option<&Staged>,
    enabled_before: &unit::Enablement,
) -> Result<(bool, Option<String>), Failure> {
    let enabled = started.activation == Activation::Enabled;
    let restart =
        enabled && (staged.is_some() || matches!(written.plan, unit::Written::Replaced { .. }));
    if restart && let Some(systemctl) = systemctl {
        let before = Before {
            files: enabled_before,
            manager: &started.manager_before,
        };
        restart_service(ctx, systemctl, written, staged, &before).await?;
    }
    let ready = if enabled {
        Some(wait_for_daemon(ctx).await)
    } else {
        None
    };
    if let Some(staged) = staged
        && let Some(systemctl) = systemctl
        && ready.as_deref() == Some(env!("CARGO_PKG_VERSION"))
    {
        let main = main_pid(ctx, systemctl).await;
        staged.retire_previous(main);
        staged.retire_strays(main);
    }
    Ok((restart, ready))
}

/// Was systemd über den Hauptprozess des Dienstes sagt; [`running::MainPid`].
///
/// Geht die Frage nicht durch, bleibt sie offen, und offen heißt beim
/// Aufräumen: Die Kopien bleiben.
async fn main_pid(ctx: &Context, systemctl: &SystemTool) -> running::MainPid {
    let call = ["--user", "show", "-p", "MainPID", unit::UNIT_NAME];
    match systemctl_capture(ctx, systemctl, &call).await {
        Ok(output) => running::MainPid::parse(&output),
        Err(_) => running::MainPid::Unknown,
    }
}

/// Startet den Dienst neu, nachdem dieser Lauf geändert hat, was er startet.
///
/// Scheitert der Neustart, geht alles auf den Stand von vorher: `current`
/// zeigt wieder auf die vorige Kopie, die Unit bekommt ihren alten Text, die
/// Verweise der Aktivierung, die dieser Lauf angelegt hat, gehen wieder, und
/// ein zweiter Neustart bringt den alten Daemon zurück.
///
/// **Der zweite Neustart nur, wenn beides nachweislich zurück ist** (HUM-077,
/// Review). Zeigt `current` noch auf die neue Kopie oder trägt die Unit noch
/// den neuen Text, startete er genau das, was eben gescheitert ist, und der
/// Befund behauptete trotzdem den alten Stand. Dann bleibt der Dienst aus, und
/// `DAEMON_008` sagt, was nicht zurückging.
///
/// **Hat dieser Lauf die Unit erst angelegt, gibt es keinen alten Dienst**, den
/// ein zweiter Neustart zurückbrächte: Die Unit ist nach der Rücknahme weg.
/// Dann wird der Dienst angehalten statt neu gestartet, damit
/// `Restart=on-failure` nicht auf eine Unit losgeht, die es nicht mehr gibt.
///
/// Der Satz im Befund entsteht aus dem, was der zweite Neustart wirklich
/// geantwortet hat.
async fn restart_service(
    ctx: &Context,
    systemctl: &SystemTool,
    written: &UnitOnDisk<'_>,
    staged: Option<&Staged>,
    before: &Before<'_>,
) -> Result<(), Failure> {
    let call = ["--user", "try-restart", unit::UNIT_NAME];
    // Der zweite Neustart nach der Rücknahme mit `restart`: Nach dem
    // gescheiterten ersten steht der Dienst auf `failed`, und `try-restart`
    // ließe ihn dort liegen.
    let again = ["--user", "restart", unit::UNIT_NAME];
    let Err(why) = systemctl_run(ctx, systemctl, &call).await else {
        return Ok(());
    };
    let created = matches!(written.plan, unit::Written::Created);
    let stopped = if created {
        let stop = systemctl_run(ctx, systemctl, &["--user", "stop", unit::UNIT_NAME]).await;
        // Räumt nur systemds Bild auf; ein Fehler dabei ist kein Befund.
        let _ = systemctl_run(ctx, systemctl, &["--user", "reset-failed", unit::UNIT_NAME]).await;
        Some(stop)
    } else {
        None
    };
    // Läuft der Neustart in seine Frist, kann systemd den Daemon aus der neuen
    // Kopie trotzdem gestartet haben; was es über den Hauptprozess sagt,
    // entscheidet mit, ob sie gehen darf (HUM-210).
    let copy_back = match staged {
        Some(staged) => staged.restore(main_pid(ctx, systemctl).await),
        None => Ok(()),
    };
    // Die Verweise zuerst über systemd, das sie dort wegnimmt, wo der
    // Verwalter sie angelegt hat; danach, was diese Kommandozeile selbst
    // findet. Beides vor der Unit: `disable` liest ihren `[Install]`-Abschnitt
    // (HUM-217).
    let systemd_back = before.manager.undo(ctx, systemctl).await;
    let links_back = before
        .files
        .rollback(&unit::unit_dir(&ctx.paths), written.path)
        .map_err(|diagnostic| diagnostic.why);
    let unit_back = unit::rollback(written.path, written.plan).map_err(|diagnostic| diagnostic.why);
    let failed: Vec<String> = [
        copy_back.err(),
        systemd_back.err(),
        links_back.err(),
        unit_back.err(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let reload = systemctl_run(ctx, systemctl, &["--user", "daemon-reload"]).await;
    let undone = if !failed.is_empty() {
        format!(
            "putting the previous state back failed ({}), so the service was not restarted \
             again",
            failed.join("; ")
        )
    } else if let Some(stop) = stopped {
        // Der Satz entsteht aus dem, was `stop` und `daemon-reload` sagten
        // (CONVENTIONS 4.38).
        let stop = match stop {
            Ok(()) => "the service was stopped rather than restarted".to_owned(),
            Err(error) => format!("stopping the service failed as well ({error})"),
        };
        let reload = match reload {
            Ok(()) => String::new(),
            Err(error) => format!("; systemctl --user daemon-reload failed ({error})"),
        };
        format!(
            "the unit this command created is gone again with its enablement, and {stop}{reload}"
        )
    } else {
        // Ohne `daemon-reload` hielte systemd noch die gescheiterte Unit im
        // Speicher; ein Neustart liefe dann auf ihr.
        match reload {
            Err(error) => format!(
                "the previous copy and unit are back in place, but systemctl --user \
                 daemon-reload failed ({error}), so the service was not restarted again"
            ),
            Ok(()) => match systemctl_run(ctx, systemctl, &again).await {
                Ok(()) => "the previous copy and unit are back in place and the service was \
                           restarted on them"
                    .to_owned(),
                Err(again) => format!(
                    "the previous copy and unit are back in place, but restarting the service \
                     on them failed as well ({again})"
                ),
            },
        }
    };
    Err(Failure::new(
        Diagnostic::builder(codes::DAEMON_008, Severity::Blocking)
            .why(format!(
                "systemctl {} did not go through ({why}); {undone}",
                call.join(" ")
            ))
            .fix(unit_fix(&[
                "systemctl",
                "--user",
                "status",
                unit::UNIT_NAME,
            ]))
            .build(),
    ))
}

/// Warum `daemon install --refresh` nichts zu tun hat.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RefreshSkip {
    /// Der Lauf kommt nicht aus einem `AppImage`.
    NotAppImage,
    /// Es gibt keine Installation aus einem `AppImage`, die zu erneuern wäre:
    /// Die erste bleibt ein Klick in der Einrichtung.
    NotInstalled,
    /// Die installierte Kopie ist schon diese Fassung.
    UpToDate(String),
    /// Eine Sitzung hält den Daemon, oder niemand kann es sagen; die Kopie
    /// bleibt, bis er frei ist (HUM-382).
    SessionHolds,
}

/// Vermerkt, aus welchem `AppImage` dieser Lauf kommt, unter
/// `<data_dir>/appimage-path` mit `0600` (HUM-382). Der Daemon ersetzt und
/// holt nur ein `AppImage` zurück, dessen Pfad hier steht oder das er selbst
/// installiert hat; ein beliebiger Pfad aus einer Anfrage genügt nicht.
fn record_appimage(data_dir: &Path, image: &Path) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    if !image.is_absolute() {
        return Err(format!("{} is not an absolute path", image.display()));
    }
    std::fs::create_dir_all(data_dir).map_err(|err| err.to_string())?;
    let record = data_dir.join(humanitl_ipc::update::APPIMAGE_RECORD);
    let next = data_dir.join(format!("{}.next", humanitl_ipc::update::APPIMAGE_RECORD));
    let _ = std::fs::remove_file(&next);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&next)
        .map_err(|err| format!("{}: {err}", next.display()))?;
    writeln!(file, "{}", image.display())
        .and_then(|()| file.sync_all())
        .map_err(|err| format!("{}: {err}", next.display()))?;
    std::fs::rename(&next, &record).map_err(|err| format!("{}: {err}", record.display()))
}

/// Ob `--refresh` nach der Bitte `retire-if-idle` weitermachen darf.
///
/// Nur wenn der Daemon geendet hat oder nachweislich keiner läuft (Token
/// oder Socket fehlen). Ein Daemon vor Vertrag 1.19, der die Bitte nicht
/// kennt, nur dann, wenn `old_daemon_idle` sagt, dass ein frisches
/// `Sandbox(Status)` keine Sitzung zeigt. Eine Sitzung, die ihn hält, und
/// eine unlesbare Antwort halten die Erneuerung an.
fn refresh_gate(outcome: retire::Outcome, old_daemon_idle: bool) -> Option<RefreshSkip> {
    match outcome {
        retire::Outcome::Retired | retire::Outcome::NoDaemon => None,
        retire::Outcome::Unsupported if old_daemon_idle => None,
        retire::Outcome::Unsupported | retire::Outcome::Busy | retire::Outcome::Unknown => {
            Some(RefreshSkip::SessionHolds)
        }
    }
}

/// Wartet, bis ein Daemon, der eben zugesagt hat zu enden, nicht mehr
/// antwortet; höchstens [`READY_TIMEOUT`]. Sonst sähe `enable --now` ihn noch
/// laufen, und `try-restart` fände ihn danach schon beendet: Der neue Daemon
/// startete gar nicht.
async fn wait_until_gone(ctx: &Context) {
    let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        if ctx.connect_running().await.is_err() {
            return;
        }
        tokio::time::sleep(READY_PAUSE).await;
    }
}

impl RefreshSkip {
    /// Das Wort für die Ausgabe.
    const fn as_str(&self) -> &'static str {
        match self {
            Self::NotAppImage => "not_appimage",
            Self::NotInstalled => "not_installed",
            Self::UpToDate(_) => "up_to_date",
            Self::SessionHolds => "session_holds",
        }
    }
}

/// `None`, wenn `--refresh` die installierte Kopie ersetzen soll; sonst der
/// Grund, aus dem nichts geschieht.
///
/// Erneuert wird nur, was schon da ist, und nur, was ein `AppImage`
/// angelegt hat: Die Unit unter `~/.config/systemd/user` muss den Verweis
/// `current` in `ExecStart` nennen, und `current` muss auf eine Kopie einer
/// anderen Fassung zeigen. Hat jemand den Dienst mit `daemon uninstall`
/// entfernt, fehlt die Unit, und der nächste Start des `AppImage` legt ihn
/// nicht still wieder an.
fn refresh_skip(ctx: &Context, appimage: bool) -> Option<RefreshSkip> {
    if !appimage {
        return Some(RefreshSkip::NotAppImage);
    }
    let link = lib_base(ctx).join(CURRENT_LINK);
    // Bis HUM-165 lag der Daemon flach in der Kopie, und die Unit nannte
    // `current/humanitld`. Auch eine solche Einrichtung wird erneuert; der
    // Lauf schreibt ihr dabei die Unit mit `current/bin/humanitld`.
    let execs = [image::daemon_in(&link), link.join(unit::DAEMON_NAME)]
        .map(|path| format!("ExecStart={}", path.display()));
    let unit = std::fs::read_to_string(unit::unit_path(&ctx.paths)).unwrap_or_default();
    let names_current = unit
        .lines()
        .any(|line| execs.iter().any(|exec| line.trim_end() == exec));
    if !unit::carries_marker(&unit) || !names_current {
        return Some(RefreshSkip::NotInstalled);
    }
    let installed = std::fs::read_link(&link).ok().and_then(|target| {
        target
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(copy_version)
            .map(str::to_owned)
    });
    match installed {
        None => Some(RefreshSkip::NotInstalled),
        Some(version) if version == env!("CARGO_PKG_VERSION") => {
            Some(RefreshSkip::UpToDate(version))
        }
        Some(_) => None,
    }
}

/// Die Fassung aus dem Namen einer Kopie `<version>.<nanos>-<pid>`; `None`
/// für jeden anderen Namen.
///
/// Dieselbe Form, die [`stage`] vergibt. Nur Verzeichnisse mit einem solchen
/// Namen hat `daemon install` angelegt, und nur solche räumt es wieder weg.
fn copy_version(name: &str) -> Option<&str> {
    let (version, stamp) = name.rsplit_once('.')?;
    let (nanos, pid) = stamp.split_once('-')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    (!version.is_empty() && digits(nanos) && digits(pid)).then_some(version)
}

/// Sagt, dass `--refresh` nichts getan hat, und warum.
fn report_refresh_skip(ctx: &Context, skip: &RefreshSkip) {
    let installed = match skip {
        RefreshSkip::UpToDate(version) => Some(version.as_str()),
        _ => None,
    };
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "action": skip.as_str(),
            "installed": installed,
            "version": env!("CARGO_PKG_VERSION"),
        }));
        return;
    }
    ctx.render.note(&match skip {
        RefreshSkip::NotAppImage => {
            "--refresh: this humanitl does not run from an AppImage; nothing to do".to_owned()
        }
        RefreshSkip::NotInstalled => "--refresh: no service installed from an AppImage; \
                                       nothing to do"
            .to_owned(),
        RefreshSkip::UpToDate(version) => {
            format!("--refresh: the installed copy is already {version}; nothing to do")
        }
        RefreshSkip::SessionHolds => {
            "--refresh: an agent session holds the background service; the copy \
                                      is refreshed on the next start after the session"
                .to_owned()
        }
    });
}

/// Sagt systemd von den Units, wenn der Lauf das soll und kann.
async fn start(
    ctx: &Context,
    args: &InstallArgs,
    systemctl: Option<&SystemTool>,
    names: &[&str],
    written: &UnitOnDisk<'_>,
) -> Result<Started, Failure> {
    let unaided = |activation| Started {
        activation,
        manager_before: manager::ManagerEnablement::default(),
    };
    let own_unit = written.path.starts_with(unit::unit_dir(&ctx.paths));
    match (args.no_start, systemctl) {
        // Auch ohne Aktivierung darf eine eigene Unit nicht dort liegen, wo
        // systemd nicht sucht: Sonst meldete der Lauf Erfolg für eine Unit,
        // die nie geladen wird (HUM-217). Gefragt wird nur nach den
        // Suchpfaden; systemd liest nichts neu.
        (true, Some(systemctl)) if own_unit => {
            if let Err(elsewhere) = manager::check_searched(ctx, systemctl, written.path).await {
                let undone = unit_taken_back(ctx, None, written).await;
                let finding = manager::not_loaded(written.path, &elsewhere, &undone);
                return Err(Failure::new(finding));
            }
            Ok(unaided(Activation::Skipped))
        }
        (true, _) => Ok(unaided(Activation::Skipped)),
        (false, None) => Ok(unaided(Activation::NoSystemctl)),
        (false, Some(systemctl)) => {
            let manager_before = manager::ManagerEnablement::read(ctx, systemctl, names).await;
            activate(ctx, systemctl, names, written, names, &manager_before).await?;
            Ok(Started {
                activation: Activation::Enabled,
                manager_before,
            })
        }
    }
}

/// Was [`start`] hinterlässt: wie weit es kam, und was systemd vor `enable`
/// über die Aktivierung sagte, für die Rücknahme nach einem gescheiterten
/// Neustart ([`restart_service`], HUM-217).
struct Started {
    /// Was aus der Aktivierung wurde.
    activation: Activation,
    /// Was `is-enabled` vor `enable` sagte; leer ohne Aktivierung.
    manager_before: manager::ManagerEnablement,
}

/// Der Stand der Aktivierung vor diesem Lauf, aus beiden Quellen: den
/// Verweisen im eigenen Unit-Verzeichnis und dem, was systemd sagte.
struct Before<'a> {
    /// Die Verweise im Unit-Verzeichnis dieser Kommandozeile.
    files: &'a unit::Enablement,
    /// Was systemd vor `enable` sagte (HUM-217).
    manager: &'a manager::ManagerEnablement,
}

/// `DAEMON_010`, wenn systemd gleich gebraucht wird und es keine
/// Nutzersitzung gibt.
///
/// Das steht vor dem ersten Schreibzugriff fest: `--print` und `--no-start`
/// brauchen die Sitzung nicht, alles andere schon.
fn require_user_session(ctx: &Context, args: &InstallArgs) -> Result<(), Failure> {
    if !args.print && !args.no_start && ctx.env.non_empty("XDG_RUNTIME_DIR").is_none() {
        return Err(Failure::new(no_user_session(
            "XDG_RUNTIME_DIR is not set, so systemctl --user has no user session to hand the \
             unit to; nothing was written",
        )));
    }
    Ok(())
}

/// Was in `ExecStart` steht.
///
/// Es steht fest, bevor irgendetwas geschieht, und zwar für `--print`, die
/// Ankündigung und die Unit gleich: Aus einem `AppImage` heraus ist es der
/// Verweis `current` unter `~/.local/lib/humanitl/`, nie der Einhängepunkt
/// `/tmp/.mount_*`, den es nach dem Prozess nicht mehr gibt. Kopiert wird erst,
/// wenn alle Prüfungen durch sind ([`stage`]); hier wird nur geprüft, dass es
/// etwas zu kopieren gibt.
fn exec_start(
    ctx: &Context,
    args: &InstallArgs,
    current: &Path,
    source: &Path,
    appimage: bool,
) -> Result<PathBuf, Failure> {
    if appimage {
        image::check(source)?;
        let exec = image::daemon_in(&lib_base(ctx).join(CURRENT_LINK));
        unit::exec_start_word(&exec).map_err(Failure::new)?;
        return Ok(exec);
    }
    match args.bin_dir.as_deref() {
        Some(dir) => unit::daemon_binary_in(dir).map_err(Failure::new),
        None => unit::daemon_binary(current).map_err(Failure::new),
    }
}

/// Die Aufrufe, die nach dem Schreiben folgen, als Text für die Ausgabe.
fn planned_commands(no_start: bool, systemctl: Option<&SystemTool>, names: &[&str]) -> Vec<String> {
    match (no_start, systemctl) {
        (false, Some(systemctl)) => vec![
            format!("{} --user daemon-reload", systemctl.path().display()),
            format!(
                "{} --user enable --now {}",
                systemctl.path().display(),
                names.join(" ")
            ),
        ],
        _ => Vec::new(),
    }
}

/// Die Unit, die ein Lauf geschrieben hat, und wie sie zurückgeht.
///
/// Für das Paket steht hier dessen Unit mit [`unit::Written::Unchanged`]:
/// Geschrieben wurde nichts, also gibt es nichts zurückzunehmen außer den
/// Verweisen der Aktivierung.
struct UnitOnDisk<'a> {
    /// Der Pfad der Unit.
    path: &'a Path,
    /// Was dieser Lauf mit ihr gemacht hat.
    plan: &'a unit::Written,
}

/// `~/.local/lib/humanitl`, wo die Binaries eines `AppImage`s liegen.
fn lib_base(ctx: &Context) -> PathBuf {
    ctx.paths.home().join(LIB_DIR)
}

/// Was aus einem `AppImage` herauskopiert wurde, und wie es zurückgeht.
#[derive(Debug)]
struct Staged {
    /// Das Verzeichnis mit den Kopien, `~/.local/lib/humanitl/<version>.<stempel>`.
    dir: PathBuf,
    /// Der Verweis `current`.
    link: PathBuf,
    /// Wohin `current` vorher zeigte; `None`, wenn es ihn nicht gab.
    previous: Option<PathBuf>,
    /// Das Konto, dem das Heimatverzeichnis gehört; nur dessen Kopien gehen.
    owner: u32,
    /// Die Sperre auf `~/.local/lib/humanitl` ([`lock_lib`]), gehalten von
    /// der Kopie bis zum Aufräumen; `None` nur in Tests.
    _lock: Option<std::fs::File>,
}

impl Staged {
    /// Wohin `current` in diesem Augenblick zeigt, als absoluter Pfad.
    ///
    /// Das Aufräumen fragt das jedes Mal neu und lässt dieses Verzeichnis
    /// stehen, was auch immer es über die eigene Kopie und die vorige weiß:
    /// Ein Verweis ins Leere startete beim nächsten Anmelden nichts (HUM-077,
    /// Review).
    fn current_target(&self) -> Option<PathBuf> {
        let target = std::fs::read_link(&self.link).ok()?;
        Some(if target.is_absolute() {
            target
        } else {
            self.link.parent()?.join(target)
        })
    }

    /// Nimmt die Kopie zurück: `current` zeigt wieder dorthin, wohin es vorher
    /// zeigte, und das neue Verzeichnis geht. Es hat es vorher nicht gegeben —
    /// jede Kopie bekommt ein eigenes —, also bleibt nichts liegen, was dieser
    /// Lauf angelegt hat.
    ///
    /// Die neue Kopie geht nur, wenn `current` nicht mehr auf sie zeigt:
    /// Misslingt das Zurückhängen, bleibt sie liegen, und `current` zeigt
    /// weiter auf vollständige Binaries statt ins Leere. Sie bleibt auch, wenn
    /// schon ein Prozess aus ihr laufen kann (HUM-210, `main` aus
    /// [`main_pid`]): Läuft `systemctl` in seine Frist, kann systemd den
    /// Daemon aus ihr trotzdem gestartet haben. Ein späterer Lauf räumt sie
    /// dann weg ([`Staged::retire_strays`]).
    ///
    /// # Errors
    ///
    /// Der Satz, warum `current` nicht zurückging (HUM-077). Wer danach einen
    /// Dienst startet, startet sonst die neue Kopie und nicht die alte; der
    /// Aufrufer darf das nur nach einem `Ok`. Ein Verzeichnis, das nach
    /// gelungenem Zurückhängen nicht weggeht, ist kein Fehler: `current` zeigt
    /// dann schon auf die vorige Fassung.
    fn restore(&self, main: running::MainPid) -> Result<(), String> {
        let released = match self.previous.as_ref() {
            Some(previous) => repoint(&self.link, previous).map_err(|diagnostic| diagnostic.why),
            None => std::fs::remove_file(&self.link)
                .map_err(|error| format!("{} cannot be removed: {error}", self.link.display())),
        };
        let busy = running::runs_from(&self.dir, self.owner, main);
        if released.is_ok() && !busy {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
        released
    }

    /// Nach dem Erfolg: Die Fassung, auf die `current` vorher zeigte, geht —
    /// aber nur, wenn sie ein eigenes Verzeichnis unter
    /// `~/.local/lib/humanitl` ist, nicht dieselbe wie die neue und kein
    /// Prozess mehr aus ihr laufen kann (HUM-210, `main` aus
    /// [`main_pid`]). Ein Verweis, der woandershin zeigte, wird nicht
    /// verfolgt.
    fn retire_previous(&self, main: running::MainPid) {
        let Some(previous) = self.previous.as_ref() else {
            return;
        };
        let Some(base) = self.link.parent() else {
            return;
        };
        let previous = if previous.is_absolute() {
            previous.clone()
        } else {
            base.join(previous)
        };
        let inside = previous.parent() == Some(base);
        let real_dir = std::fs::symlink_metadata(&previous).is_ok_and(|meta| {
            use std::os::unix::fs::MetadataExt as _;
            meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == self.owner
        });
        if inside
            && real_dir
            && previous != self.dir
            && Some(&previous) != self.current_target().as_ref()
            && !running::runs_from(&previous, self.owner, main)
        {
            let _ = std::fs::remove_dir_all(&previous);
        }
    }

    /// Räumt ältere Kopien auf, auf die `current` nicht mehr zeigt: jedes
    /// eigene Verzeichnis unter `~/.local/lib/humanitl`, dessen Name die Form
    /// hat, die [`stage`] vergibt, außer der neuen Kopie (HUM-077).
    ///
    /// Solche Reste entstehen, wenn ein früherer Lauf seine vorige Kopie
    /// liegen lassen musste, weil der Dienst nicht neu gestartet wurde oder
    /// noch etwas aus ihr lief. Was einen anderen Namen trägt, ein Verweis ist,
    /// einem anderen Konto gehört oder woraus ein Prozess läuft, bleibt liegen
    /// (HUM-210).
    fn retire_strays(&self, main: running::MainPid) {
        let Some(base) = self.link.parent() else {
            return;
        };
        let live = self.current_target();
        for stray in own_copies(base, self.owner) {
            let busy = || running::runs_from(&stray, self.owner, main);
            if stray != self.dir && Some(&stray) != live.as_ref() && !busy() {
                let _ = std::fs::remove_dir_all(&stray);
            }
        }
    }
}

/// Die Kopien unter `base`, die `daemon install` angelegt hat: echte
/// Verzeichnisse dieses Kontos mit einem Namen `<version>.<nanos>-<pid>`.
fn own_copies(base: &Path, owner: u32) -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;

    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().and_then(copy_version).is_some())
        .map(|entry| entry.path())
        .filter(|path| {
            std::fs::symlink_metadata(path).is_ok_and(|meta| {
                meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == owner
            })
        })
        .collect()
}

/// Kopiert Daemon, Shim, Katalog und Profil aus dem `AppImage` nach
/// `~/.local/lib/humanitl/`, im Aufbau des Bildes ([`image`]).
///
/// Ein `AppImage` liegt zur Laufzeit unter `/tmp/.mount_*`, und dieser Pfad
/// verschwindet mit dem Prozess. Ein `ExecStart` darauf zeigte beim nächsten
/// Anmelden ins Leere; deshalb bekommt jede Kopie ihr eigenes Verzeichnis, und
/// der Verweis `current` zeigt auf die zuletzt installierte. `ExecStart` nennt
/// den Verweis: Ein Update legt eine neue Kopie daneben und hängt den Verweis
/// um, ohne die Unit anzufassen.
///
/// Drei Regeln:
///
/// - **Nur in eigene Verzeichnisse.** Ist `~/.local/lib/humanitl` ein Verweis
///   oder gehört es einem anderen Konto, wird nichts kopiert: Die Binaries
///   landeten sonst dort, wohin der Verweis zeigt, und die Unit startete, was
///   jemand anderes dort hinlegt.
/// - **Nie ein Verzeichnis, auf das `current` gerade zeigt.** Jede Kopie
///   bekommt ein neues Verzeichnis `<version>.<stempel>`; das alte bleibt
///   unberührt, bis `current` auf das neue zeigt. Wer dieselbe Fassung ein
///   zweites Mal installiert und mittendrin abbricht, hat trotzdem ein
///   `current`, das auf vollständige Binaries zeigt.
/// - **`current` wird umgehängt, nicht gelöscht.** Ein neuer Verweis entsteht
///   unter einem anderen Namen und ersetzt den alten mit `rename`; einen
///   Augenblick ohne `current` gibt es nicht.
fn stage(ctx: &Context, source: &Path) -> Result<Staged, Diagnostic> {
    let base = lib_base(ctx);
    std::fs::create_dir_all(&base)
        .map_err(|error| not_staged(&base, &format!("cannot be created: {error}")))?;
    let owner = owner_of(&ctx.paths.home())?;
    own_directory(&base, owner)?;
    let lock = lock_lib(&base)?;

    let dir = base.join(format!("{}.{}", env!("CARGO_PKG_VERSION"), stamp()));
    std::fs::create_dir(&dir)
        .map_err(|error| not_staged(&dir, &format!("cannot be created: {error}")))?;
    if let Err(diagnostic) = image::copy_into(source, &dir) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(diagnostic);
    }

    let link = base.join(CURRENT_LINK);
    let previous = match std::fs::symlink_metadata(&link) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::read_link(&link).ok(),
        Ok(_) => {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(not_staged(
                &link,
                "is not a symbolic link, so it is not one this command made; nothing was changed",
            ));
        }
        Err(_) => None,
    };
    if let Err(diagnostic) = repoint(&link, &dir) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(diagnostic);
    }
    Ok(Staged {
        dir,
        link,
        previous,
        owner,
        _lock: Some(lock),
    })
}

/// Sperrt `~/.local/lib/humanitl` gegen einen zweiten `daemon install` oder
/// `daemon uninstall --purge-binaries` (HUM-077, Review).
///
/// Zwei Läufe nebeneinander hielten sonst die frische Kopie des anderen für
/// einen Rest und räumten sie weg, womöglich genau die, auf die `current` dann
/// zeigt. Gesperrt wird das Verzeichnis selbst mit `flock`, wie
/// `humanitl_config::edit` das Verzeichnis der Konfiguration sperrt; es
/// entsteht keine Sperrdatei, die jemand wegräumen müsste. Die Sperre gilt,
/// solange die Datei offen ist.
///
/// # Errors
///
/// `DAEMON_011`, wenn sich das Verzeichnis nicht öffnen oder sperren lässt.
pub(super) fn lock_lib(base: &Path) -> Result<std::fs::File, Diagnostic> {
    use rustix::fs::{FlockOperation, flock};

    let handle = std::fs::File::open(base)
        .map_err(|error| not_staged(base, &format!("cannot be opened for locking: {error}")))?;
    flock(&handle, FlockOperation::LockExclusive).map_err(|error| {
        not_staged(
            base,
            &format!("cannot be locked against a second install: {error}"),
        )
    })?;
    Ok(handle)
}

/// Ein Stempel, den kein anderer Lauf trägt: Nanosekunden seit 1970 und die
/// Prozessnummer.
fn stamp() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!("{nanos}-{}", std::process::id())
}

/// Hängt den Verweis `link` auf `target` um, ohne einen Augenblick ohne ihn.
fn repoint(link: &Path, target: &Path) -> Result<(), Diagnostic> {
    let tmp = link.with_extension(format!("tmp-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp)
        .and_then(|()| std::fs::rename(&tmp, link))
        .map_err(|error| {
            let _ = std::fs::remove_file(&tmp);
            not_staged(
                link,
                &format!("cannot point at {}: {error}", target.display()),
            )
        })
}

/// Das Konto, dem ein Pfad gehört.
fn owner_of(path: &Path) -> Result<u32, Diagnostic> {
    use std::os::unix::fs::MetadataExt as _;

    std::fs::metadata(path)
        .map(|meta| meta.uid())
        .map_err(|error| not_staged(path, &format!("cannot be inspected: {error}")))
}

/// Prüft, dass `dir` ein echtes Verzeichnis dieses Kontos ist und kein Verweis.
fn own_directory(dir: &Path, owner: u32) -> Result<(), Diagnostic> {
    use std::os::unix::fs::MetadataExt as _;

    let meta = std::fs::symlink_metadata(dir)
        .map_err(|error| not_staged(dir, &format!("cannot be inspected: {error}")))?;
    if meta.file_type().is_symlink() {
        return Err(not_staged(
            dir,
            "is a symbolic link; the binaries would land wherever it points, so nothing is copied",
        ));
    }
    if !meta.is_dir() {
        return Err(not_staged(dir, "is not a directory"));
    }
    if meta.uid() != owner {
        return Err(not_staged(
            dir,
            &format!(
                "belongs to uid {}, not to the owner of the home directory (uid {owner})",
                meta.uid()
            ),
        ));
    }
    Ok(())
}

/// `DAEMON_011`: Die Kopie aus dem `AppImage` ging nicht.
fn not_staged(path: &Path, what: &str) -> Diagnostic {
    Diagnostic::builder(codes::DAEMON_011, Severity::Blocking)
        .why(format!(
            "{} {what}; the binaries of an AppImage have to leave it, because its \
             mount point disappears with the process",
            path.display()
        ))
        .fix(FixAction::CopyCommand(format!(
            "ls -ln {}",
            crate::render::shell_path(path.parent().unwrap_or(path))
        )))
        .build()
}

/// Wartet, bis der Daemon antwortet; die Fassung, die er nennt, oder ein Satz.
///
/// Kein Fehlschlag: Die Unit liegt, systemd hat sie genommen, und dass der
/// Dienst in fünf Sekunden noch nicht redet, ist eine Beobachtung und kein
/// Grund, die Installation zurückzunehmen.
///
/// Die Frist gilt für den ganzen Versuch samt Weckruf (HUM-164): Ein
/// `connect`, der hinter `humanitld.socket` auf das Token wartet, bekommt nur
/// die Zeit, die bis zur Frist noch bleibt, sonst würden aus fünf Sekunden
/// fünfzehn.
async fn wait_for_daemon(ctx: &Context) -> String {
    let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
    loop {
        let attempt = async {
            let mut client = ctx.connect().await.ok()?;
            client.get_info(()).await.ok()
        };
        if let Ok(Some(info)) = tokio::time::timeout_at(deadline, attempt).await {
            return info.into_inner().daemon_version;
        }
        if tokio::time::Instant::now() >= deadline {
            return format!("no answer within {} ms", READY_TIMEOUT.as_millis());
        }
        tokio::time::sleep(READY_PAUSE).await;
    }
}

/// `daemon logs`: die Journal-Zeilen des Dienstes, ohne einen zweiten Leser.
///
/// `journalctl` bekommt das Terminal dieses Prozesses. Ein eigener Leser für
/// Journal-Einträge wäre eine zweite Quelle für dieselbe Wahrheit, mit eigenen
/// Formaten und eigenen Fehlern.
///
/// Sein Exit-Code wird nicht durchgereicht, sondern übersetzt: 0 bleibt 0,
/// alles andere wird 1. Eine 2 oder 4 von `journalctl` hieße hier sonst
/// „Daemon nicht erreichbar" oder „Sicherheitsverletzung"
/// (`backlog/CONVENTIONS.md` 3.8), und beides wäre gelogen.
fn logs(ctx: &Context, args: &LogsArgs) -> Result<u8, Failure> {
    if ctx.env.non_empty("XDG_RUNTIME_DIR").is_none() {
        return Err(Failure::new(no_user_session(
            "XDG_RUNTIME_DIR is not set, so there is no systemd user session \
             to read a journal from",
        )));
    }
    let journalctl = find_in_path(ctx, "journalctl").map_err(|none| {
        let mut finding = no_journalctl(&format!(
            "journalctl is not in PATH{}, and the journal of a user service is \
             only readable through it",
            none.note()
        ));
        if none.because_of_root() {
            finding.fix = None;
        }
        Failure::new(finding)
    })?;

    // Kein Pager: Den startete `journalctl` über seinen Namen.
    let mut command = journalctl.command();
    super::hand_on(&mut command, &ctx.env, JOURNAL_ENV);
    command.args(["--no-pager", "--user", "-u", unit::UNIT_NAME]);
    if let Some(lines) = args.lines {
        command.arg("-n").arg(lines.to_string());
    }
    if args.follow {
        command.arg("-f");
    }
    let status = command.status().map_err(|error| {
        Failure::new(no_journalctl(&format!("journalctl did not start: {error}")))
    })?;
    Ok(if status.success() {
        EXIT_OK
    } else {
        crate::cmd::EXIT_USER
    })
}

/// `daemon restart` unter Linux: `systemctl --user restart humanitld`
/// (HUM-324; unter macOS `launchd::run`).
async fn restart(ctx: &Context) -> Result<u8, Failure> {
    let systemctl = find_in_path(ctx, "systemctl").map_err(|none| {
        Failure::new(no_user_session(&format!(
            "systemctl is not in PATH{}, so there is no systemd user service to restart",
            none.note()
        )))
    })?;
    systemctl_run(ctx, &systemctl, &["--user", "restart", unit::UNIT_NAME])
        .await
        .map_err(|why| {
            Failure::new(
                Diagnostic::builder(codes::DAEMON_008, Severity::Blocking)
                    .why(why)
                    .fix(FixAction::CopyCommand(
                        "systemctl --user status humanitld".to_owned(),
                    ))
                    .build(),
            )
        })?;
    ctx.render.line(&format!("restarted {}", unit::UNIT_NAME));
    Ok(EXIT_OK)
}

/// Als root gibt es keinen Hintergrunddienst des Menschen: Jedes
/// Unterkommando außer `install --print`, das nur zeigt, endet vor dem ersten
/// Schritt mit einem `DAEMON_010`, dessen einziger Ausweg das eigene Konto ist.
/// Sonst stünde vorher eine Notiz über `systemctl`, danach ein Vorschlag wie
/// `loginctl enable-linger`, der als root einen Dienst von root anlegte.
fn refuse_root(cmd: &DaemonCmd, as_root: bool) -> Result<(), Failure> {
    let shows_only = matches!(cmd, DaemonCmd::Install(args) if args.print);
    if !as_root || shows_only {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::DAEMON_010, Severity::Blocking)
            .why(format!(
                "{}: the background service belongs to the session of your own user, and root \
                 has none",
                humanitl_config::system_tool::AS_ROOT
            ))
            .build(),
    ))
}

/// `DAEMON_010`: Es gibt keine Nutzersitzung, in der ein Nutzerdienst lebt.
fn no_user_session(why: &str) -> Diagnostic {
    Diagnostic::builder(codes::DAEMON_010, Severity::Blocking)
        .why(why.to_owned())
        .fix(FixAction::CopyCommand(
            "loginctl enable-linger $USER".to_owned(),
        ))
        .build()
}

/// `DAEMON_012`: `journalctl` fehlt. Ein fehlendes Programm, keine fehlende
/// Sitzung; der Vorschlag ist das Paket.
fn no_journalctl(why: &str) -> Diagnostic {
    Diagnostic::builder(codes::DAEMON_012, Severity::Error)
        .why(why.to_owned())
        .fix(FixAction::CopyCommand(
            "sudo apt-get install systemd".to_owned(),
        ))
        .build()
}

/// Ob `systemctl` den Bus der Nutzersitzung nicht gefunden hat.
///
/// So antwortet `systemctl --user` über SSH ohne Linger, auch wenn
/// `XDG_RUNTIME_DIR` gesetzt ist; gemessen an „Failed to connect to bus: No
/// medium found" und „Failed to connect to user scope bus".
fn no_bus(why: &str) -> bool {
    why.contains("Failed to connect to bus") || why.contains("user scope bus")
}

/// Sagt systemd Bescheid, und nimmt zurück, was dieser Aufruf angerichtet hat,
/// wenn es nicht klappt.
///
/// Zurückgenommen wird beides, was ein Lauf hinterlassen kann: die Unit und
/// ihre Aktivierung. `systemctl --user enable --now` ist ein Aufruf mit zwei
/// Schritten — es legt die Verweise unter `<ziel>.wants/` an und startet dann
/// den Dienst —, und misslingt der Start, bleiben die Verweise stehen. Ohne
/// ihre Rücknahme wäre `daemon install` nicht das eine Geschäft, als das es in
/// `docs/cli.md` steht: Der Dienst startete beim nächsten Anmelden, obwohl der
/// Befehl mit `DAEMON_008` abgebrochen ist.
///
/// [`unit::Enablement`] nimmt den Zustand vor dem ersten Aufruf auf, damit
/// wirklich nur zurückgenommen wird, was dieser Lauf angelegt hat: Wer den
/// Dienst schon vorher aktiviert hatte, behält ihn.
///
/// `names` sind die Units, die `enable --now` bekommt: der Dienst, beim Paket
/// nur der Socket (HUM-164). Die Verweise der Aktivierung legt
/// `systemctl --user enable` im Unit-Verzeichnis des Verwalters an, auch für
/// eine Unit des Pakets, und das ist nicht immer [`unit::unit_dir`] dieser
/// Kommandozeile. Deshalb nimmt zuerst systemd selbst zurück
/// ([`manager::ManagerEnablement`]), danach die Suche im eigenen Verzeichnis
/// (HUM-217). `manager_before` fragt der Aufrufer vor diesem Aufruf, damit er
/// denselben Stand für die Rücknahme nach einem gescheiterten Neustart behält.
///
/// Eine eigene Unit unter [`unit::unit_dir`] muss systemd nach
/// `daemon-reload` genau aus dieser Datei laden ([`manager::check_loaded_from`]);
/// sonst geht sie zurück, bevor `enable` einen Verweis anlegt (HUM-217).
///
/// `stop` sind die Units, die nach einem gescheiterten `enable --now`
/// angehalten werden. Im Regelfall dieselben wie `names`; auf dem Weg des
/// Pakets bleibt ein Dienst, der schon vor dem Lauf lief, unberührt (HUM-211,
/// Review).
async fn activate(
    ctx: &Context,
    systemctl: &SystemTool,
    names: &[&str],
    written: &UnitOnDisk<'_>,
    stop: &[&str],
    manager_before: &manager::ManagerEnablement,
) -> Result<(), Failure> {
    let UnitOnDisk { path, plan } = *written;
    let dir = unit::unit_dir(&ctx.paths);
    let before = unit::Enablement::read_for(&dir, names);
    let mut enable = vec!["--user", "enable", "--now"];
    enable.extend_from_slice(names);
    for step in [vec!["--user", "daemon-reload"], enable] {
        let enabling = step.contains(&"enable");
        if let Err(why) = systemctl_run(ctx, systemctl, &step).await {
            // Zuerst den Dienst anhalten, aber nur, wenn dieser Lauf ihn
            // gestartet haben kann.
            //
            // `enable --now` startet die Unit. Scheitert sie dabei -- der
            // Daemon bricht ab, die Unit steht auf `failed` --, dann bleibt sie
            // in systemds Gedächtnis stehen, und `Restart=on-failure` versucht
            // es weiter. Eine Rücknahme, die nur die Datei wegnimmt, lässt
            // einen Neustartversuch auf eine Unit los, die es nicht mehr gibt.
            //
            // **Nur bei diesem Schritt.** Scheitert schon `daemon-reload`, hat
            // dieser Lauf nichts gestartet, und ein `stop` träfe den Daemon,
            // den der Mensch vorher selbst laufen hatte. Etwas anzuhalten, das
            // man nicht gestartet hat, ist schlimmer als ein Rest im
            // Gedächtnis von systemd.
            //
            // Beide Aufrufe ohne Prüfung des Ergebnisses: Sie räumen auf, und
            // ein Fehler dabei ändert nichts an dem Befund, der gleich
            // zurückgeht.
            if enabling && !stop.is_empty() {
                for verb in ["stop", "reset-failed"] {
                    let mut call = vec!["--user", verb];
                    call.extend_from_slice(stop);
                    let _ = systemctl_run(ctx, systemctl, &call).await;
                }
            }
            // Reihenfolge: erst die Verweise, dann die Unit. Andersherum stünde
            // zwischendurch ein Verweis auf eine Datei, die es nicht mehr gibt.
            // Zuerst über systemd, das seine Verweise dort wegnimmt, wo der
            // Verwalter sie angelegt hat; danach, was diese Kommandozeile
            // selbst findet (HUM-217).
            let mut left: Vec<String> = Vec::new();
            if enabling && let Err(why) = manager_before.undo(ctx, systemctl).await {
                left.push(why);
            }
            if let Err(diagnostic) = before.rollback(&dir, path) {
                left.push(diagnostic.why);
            }
            let taken_back = unit::rollback(path, plan);
            // Der zweite `daemon-reload` gehört zur Rücknahme: Nach dem ersten
            // kennt systemd die Unit, und eine, die es kennt und die nicht
            // mehr auf der Platte liegt, ist ein halber Zustand.
            let _ = systemctl_run(ctx, systemctl, &["--user", "daemon-reload"]).await;
            return Err(Failure::new(not_taken(
                path,
                &step,
                &why,
                plan,
                &taken_back,
                &left,
            )));
        }
        // Nur eine eigene Unit unter dem Unit-Verzeichnis dieser Kommandozeile
        // muss genau aus dieser Datei geladen werden; die Unit des Pakets lädt
        // systemd aus seinen eigenen Verzeichnissen (HUM-211). Geprüft wird
        // vor `enable`, damit kein Verweis entsteht, der auf eine Unit zeigt,
        // die systemd nicht lädt (HUM-217).
        if !enabling
            && path.starts_with(&dir)
            && let Err(elsewhere) = manager::check_loaded_from(ctx, systemctl, path).await
        {
            let undone = unit_taken_back(ctx, Some(systemctl), written).await;
            return Err(Failure::new(manager::not_loaded(path, &elsewhere, &undone)));
        }
        // Ohne den Stand von `is-enabled` ließe sich nach einem gescheiterten
        // Start nicht über systemd zurücknehmen, was `enable` anlegt; unter
        // dem Verzeichnis des Verwalters bliebe womöglich ein Verweis liegen.
        // Dann wird nicht aktiviert (HUM-217, Review). Erst nach
        // `daemon-reload` geprüft: Ohne Bus scheitert schon das, und der
        // Befund sagt es genauer (`DAEMON_010`).
        let unanswered = manager_before.unanswered();
        if !enabling && !unanswered.is_empty() {
            let undone = unit_taken_back(ctx, Some(systemctl), written).await;
            return Err(Failure::new(manager::not_asked(&unanswered, &undone)));
        }
    }
    Ok(())
}

/// Nimmt die Unit zurück, bevor `enable` etwas angelegt hat: wenn systemd sie
/// nicht aus dem Verzeichnis dieser Kommandozeile lädt
/// ([`manager::not_loaded`]) oder nicht sagt, wie sie aktiviert ist
/// ([`manager::not_asked`]). Liefert den Satz, was zurückging.
///
/// Aktiviert ist an dieser Stelle noch nichts; zurück geht nur die Datei. Hat
/// dieser Lauf systemd neu laden lassen (`reload` mit dem `systemctl`), gleicht
/// ein zweites `daemon-reload` dessen Bild wieder an; unter `--no-start` hat
/// systemd nichts gelesen, und es bleibt dabei.
async fn unit_taken_back(
    ctx: &Context,
    reload: Option<&SystemTool>,
    written: &UnitOnDisk<'_>,
) -> String {
    let UnitOnDisk { path, plan } = *written;
    let undone = match (plan, unit::rollback(path, plan)) {
        (unit::Written::Unchanged, _) => "nothing had been written".to_owned(),
        (_, Ok(())) => format!("{} is back the way it was", path.display()),
        (_, Err(diagnostic)) => format!(
            "taking {} back again failed as well: {}",
            path.display(),
            diagnostic.why
        ),
    };
    if let Some(systemctl) = reload {
        let _ = systemctl_run(ctx, systemctl, &["--user", "daemon-reload"]).await;
    }
    undone
}

/// Ein `systemctl`-Aufruf mit Frist und ohne die Umgebung des Nutzers.
///
/// `Ok(())` bei Exit 0, sonst ein Satz, der sagt, woran es lag.
async fn systemctl_run(ctx: &Context, systemctl: &SystemTool, args: &[&str]) -> Result<(), String> {
    systemctl_capture(ctx, systemctl, args).await.map(drop)
}

/// Ruft `systemctl` mit Frist und ohne die Umgebung des Nutzers; die ganze
/// Ausgabe, oder ein Satz, warum es keine gibt.
async fn systemctl_output(
    ctx: &Context,
    systemctl: &SystemTool,
    args: &[&str],
) -> Result<std::process::Output, String> {
    let mut command = tokio::process::Command::new(systemctl.path());
    command.args(args).env_clear().kill_on_drop(true);
    for key in SESSION_ENV_KEYS {
        if let Some(value) = ctx.env.non_empty(key) {
            command.env(key, value);
        }
    }
    let child = command.stdin(std::process::Stdio::null()).output();
    match tokio::time::timeout(SYSTEMCTL_TIMEOUT, child).await {
        Err(_elapsed) => Err(format!(
            "no answer within {} ms",
            SYSTEMCTL_TIMEOUT.as_millis()
        )),
        Ok(Err(error)) => Err(error.to_string()),
        Ok(Ok(output)) => Ok(output),
    }
}

/// `stdout` eines `systemctl`-Aufrufs, gleich mit welchem Exit; leer, wenn er
/// nicht lief. Für `is-enabled`, das einen nicht aktivierten Stand mit Exit 1
/// und dem Wort auf `stdout` meldet (HUM-217).
async fn systemctl_stdout(ctx: &Context, systemctl: &SystemTool, args: &[&str]) -> String {
    systemctl_output(ctx, systemctl, args)
        .await
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

/// Wie [`systemctl_run`], liefert bei Exit 0 aber `stdout` als Text, für
/// `systemctl --user show` (HUM-211).
async fn systemctl_capture(
    ctx: &Context,
    systemctl: &SystemTool,
    args: &[&str],
) -> Result<String, String> {
    match systemctl_output(ctx, systemctl, args).await {
        Err(why) => Err(why),
        Ok(output) if output.status.success() => {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        }
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stderr);
            let first = text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("-");
            Err(format!(
                "{}: {first}",
                output.status.code().map_or_else(
                    || "killed by a signal".to_owned(),
                    |code| format!("exit {code}")
                )
            ))
        }
    }
}

/// `DAEMON_008`: systemd hat die Unit nicht angenommen.
fn not_taken(
    path: &Path,
    step: &[&str],
    why: &str,
    plan: &unit::Written,
    taken_back: &Result<(), Diagnostic>,
    left: &[String],
) -> Diagnostic {
    let undone = match (plan, taken_back) {
        (unit::Written::Unchanged, _) => "nothing had been written".to_owned(),
        (_, Ok(())) => format!("{} is back the way it was", path.display()),
        (_, Err(diagnostic)) => format!(
            "and taking {} back again failed as well: {}",
            path.display(),
            diagnostic.why
        ),
    };
    // Eine gelungene Rücknahme der Aktivierung steht nicht im Text: Sie ist der
    // Normalfall und sagt einem Menschen nichts, was er tun müsste. Eine
    // misslungene steht darin, weil dann etwas liegen bleibt; über systemd
    // und über die Dateien je ein Satz (HUM-217).
    let enablement: String = left.iter().flat_map(|why| ["; ", why.as_str()]).collect();
    if no_bus(why) {
        return no_user_session(&format!(
            "systemctl {} found no user session bus ({why}); {undone}{enablement}",
            step.join(" ")
        ));
    }
    Diagnostic::builder(codes::DAEMON_008, Severity::Blocking)
        .why(format!(
            "systemctl {} did not go through ({why}); {undone}{enablement}",
            step.join(" ")
        ))
        .fix(unit_fix(&[
            "systemctl",
            "--user",
            "status",
            unit::UNIT_NAME,
        ]))
        .build()
}

/// Sagt, was gleich geschieht — vor dem ersten Schreibzugriff.
///
/// **Geht mit Absicht nicht durch [`crate::render::Renderer`].** Dessen `note`
/// schweigt unter `--json` und unter `-q`, und ein Ausgabeschalter darf nicht
/// bestimmen, ob ein Mensch sieht, welche Datei sein Rechner gleich bekommt.
/// Dieselbe Regel wie bei der Ankündigung des Doctors (`cmd/doctor.rs`).
/// `stdout` bleibt unberührt, ein einziger JSON-Wert also weiterhin ein
/// einziger.
fn announce(
    headline: &str,
    contents: &str,
    args: &InstallArgs,
    systemctl: Option<&SystemTool>,
    names: &[&str],
) {
    eprintln!("{headline}");
    eprintln!();
    for line in contents.lines() {
        eprintln!("  {line}");
    }
    eprintln!();
    match (args.print, args.no_start, systemctl) {
        (true, _, _) => eprintln!("--print: nothing is written and nothing is started"),
        (false, true, _) => eprintln!("--no-start: systemd is not told about the unit"),
        (false, false, None) => {
            eprintln!("no systemctl in PATH: nothing is started");
        }
        (false, false, Some(systemctl)) => {
            let shown = systemctl.path().display();
            eprintln!("then: {shown} --user daemon-reload");
            eprintln!(
                "then: {shown} --user enable --now {} (never with sudo)",
                names.join(" ")
            );
        }
    }
}

/// Die erste Zeile der Ankündigung: was mit dieser Datei geschieht.
///
/// `None` heißt `--print`. Sonst steht hier der Plan aus [`unit::prepare`], und
/// er steht so, wie er ausgeht: Eine Datei, die schon genau diesen Text trägt,
/// wird nicht geschrieben, und der Satz sagt das, statt es zu behaupten.
fn headline(path: &Path, plan: Option<&unit::Written>) -> String {
    let shown = path.display();
    match plan {
        None => format!("humanitl daemon install would write {shown}:"),
        Some(unit::Written::Created) => format!("humanitl daemon install writes {shown}:"),
        Some(unit::Written::Replaced { .. }) => {
            format!("humanitl daemon install replaces its own older {shown} with:")
        }
        Some(unit::Written::Unchanged) => {
            format!("humanitl daemon install writes nothing: {shown} already carries exactly this:")
        }
    }
}

/// Was `daemon install` am Ende ausgibt.
#[derive(Debug)]
struct InstallReport<'a> {
    /// Der Pfad der Unit.
    unit: &'a Path,
    /// Was in `ExecStart` steht.
    exec_start: &'a Path,
    /// Der ganze Text der Unit.
    unit_text: Option<&'a str>,
    /// Die `systemctl`-Aufrufe, die folgen.
    commands: &'a [String],
    /// Die Units, die `enable --now` bekommt.
    enable: &'a [&'a str],
    /// `created`, `replaced`, `unchanged`, `packaged` oder `print`.
    action: &'a str,
    /// Was aus der Aktivierung wurde.
    activation: Activation,
    /// Das Verzeichnis mit den Kopien aus einem `AppImage`.
    binaries: Option<&'a Path>,
    /// Ob dieser Lauf den Dienst neu gestartet hat, weil sich geändert hat,
    /// was er startet (HUM-077).
    restarted: bool,
    /// Die Fassung, die der Daemon nennt, oder warum er nicht antwortete.
    ready: Option<&'a str>,
    /// Wohin eine eigene ältere Unit gelegt wurde, die die Unit des Pakets
    /// verdeckte (HUM-211).
    set_aside: Option<&'a Path>,
    /// Eine eigene ältere Unit, die die Unit des Pakets verdeckt und in diesem
    /// Lauf liegen blieb: unter `--print`, `--no-start` oder ohne `systemctl`
    /// (HUM-211).
    shadowed_by: Option<&'a Path>,
}

/// Das Ergebnis: JSON oder Tabelle.
///
/// Unter `--json` trägt das Objekt auch den Text der Unit und die
/// `systemctl`-Aufrufe: Die Ankündigung auf `stderr` entfällt dort, und was
/// sie sagte, darf dadurch nicht verloren gehen.
fn report(ctx: &Context, result: &InstallReport<'_>) {
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "unit": result.unit.display().to_string(),
            "exec_start": result.exec_start.display().to_string(),
            "unit_text": result.unit_text,
            "commands": result.commands,
            "units": result.enable,
            "action": result.action,
            "activation": result.activation.as_str(),
            "binaries": result.binaries.map(|dir| dir.display().to_string()),
            "restarted": result.restarted,
            "daemon": result.ready,
            "set_aside": result.set_aside.map(|path| path.display().to_string()),
            "shadowed_by": result.shadowed_by.map(|path| path.display().to_string()),
        }));
        return;
    }
    let mut rows = vec![
        vec!["unit".to_owned(), result.unit.display().to_string()],
        vec![
            "exec_start".to_owned(),
            result.exec_start.display().to_string(),
        ],
        vec!["action".to_owned(), result.action.to_owned()],
        vec![
            "activation".to_owned(),
            result.activation.as_str().to_owned(),
        ],
    ];
    if let Some(dir) = result.binaries {
        rows.push(vec![
            "binaries".to_owned(),
            format!("{} {}", tick(true), dir.display()),
        ]);
    }
    if let Some(aside) = result.set_aside {
        rows.push(vec!["set_aside".to_owned(), aside.display().to_string()]);
    }
    if let Some(shadow) = result.shadowed_by {
        rows.push(vec!["shadowed_by".to_owned(), shadow.display().to_string()]);
    }
    if result.restarted {
        rows.push(vec!["restarted".to_owned(), tick(true).to_owned()]);
    }
    if let Some(ready) = result.ready {
        let answered = !ready.starts_with("no answer");
        rows.push(vec![
            "background service".to_owned(),
            format!("{} {ready}", tick(answered)),
        ]);
    }
    print!("{}", table(&["FIELD", "VALUE"], &rows));
    // Nur, wenn die Datei wirklich liegt und niemand sie gestartet hat. Unter
    // `--print` steht nichts da, und ein Hinweis, der das Gegenteil behauptet,
    // wäre die Sorte Satz, gegen die dieses Produkt gebaut ist.
    if result.action != PRINT_ACTION
        && (result.activation == Activation::NoSystemctl
            || result.activation == Activation::Skipped)
    {
        ctx.render.note(&format!(
            "the unit is in place; systemctl --user daemon-reload and systemctl --user enable \
             --now {} start it",
            result.enable.join(" ")
        ));
    }
}

/// Sucht ein Werkzeug des Systems im `PATH` der übergebenen Umgebung, nie in
/// der des Prozesses, nach der Regel von [`humanitl_config::system_tool`]:
/// Diese Befehle nennt kein Mensch.
fn find_in_path(ctx: &Context, program: &str) -> Result<SystemTool, NoTool> {
    find_tool(ctx.env.non_empty("PATH").unwrap_or_default(), program)
}

/// `systemctl`, oder ein Hinweis, welches überging, weil dieses Konto es
/// ändern kann.
fn systemctl_or_note(ctx: &Context) -> Option<SystemTool> {
    find_in_path(ctx, "systemctl")
        .map_err(|none| {
            if none.passed_over.is_some() {
                ctx.render.note(&none.to_string());
            }
        })
        .ok()
}

/// Ein Vorschlag, der beweisbar dieselben Wörter bleibt.
fn unit_fix(words: &[&str]) -> FixAction {
    humanitl_sandbox::doctor::command_fix(words)
}

/// `daemon status`.
async fn status(ctx: &Context) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let info = client
        .get_info(())
        .await
        .map_err(|status| Failure::new(status_diagnostic(&status, "GetInfo")))?
        .into_inner();

    check_proto(&info)?;

    let socket = ctx.paths.daemon_socket().display().to_string();
    let unit_state = is_active(ctx).await;
    let agent = agent_session::ask(&mut client).await;
    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "socket": socket,
            "unit": unit_state,
            "daemon_version": info.daemon_version,
            "proto_major": info.proto_major,
            "proto_minor": info.proto_minor,
            "capabilities": info.capabilities,
            "session_id": info.session_id,
            "agent_session": agent.name(),
        }));
        return Ok(EXIT_OK);
    }

    let session = if info.session_id.is_empty() {
        "-".to_owned()
    } else {
        info.session_id.clone()
    };
    let rows = vec![
        vec!["socket".to_owned(), socket],
        vec![
            "unit".to_owned(),
            unit_state.unwrap_or_else(|| "-".to_owned()),
        ],
        vec!["background service".to_owned(), info.daemon_version.clone()],
        vec![
            "proto".to_owned(),
            format!("{}.{}", info.proto_major, info.proto_minor),
        ],
        vec!["session".to_owned(), session],
        vec!["agent session".to_owned(), agent.name().to_owned()],
        vec![
            "capabilities".to_owned(),
            if info.capabilities.is_empty() {
                "-".to_owned()
            } else {
                info.capabilities.join(", ")
            },
        ],
    ];
    print!("{}", table(&["FIELD", "VALUE"], &rows));
    Ok(EXIT_OK)
}

/// Was `systemctl --user is-active humanitld.service` sagt.
///
/// `None`, wenn es kein `systemctl` gibt: Ein Daemon, der von Hand gestartet
/// wurde, ist kein Fehler, und ein erfundenes `inactive` wäre eine falsche
/// Auskunft über eine Unit, die niemand installiert hat.
async fn is_active(ctx: &Context) -> Option<String> {
    if cfg!(target_os = "macos") {
        return launchd::is_active().await;
    }
    let systemctl = find_in_path(ctx, "systemctl").ok()?;
    let mut command = tokio::process::Command::new(systemctl.path());
    command
        .args(["--user", "is-active", unit::UNIT_NAME])
        .env_clear()
        .kill_on_drop(true);
    for key in SESSION_ENV_KEYS {
        if let Some(value) = ctx.env.non_empty(key) {
            command.env(key, value);
        }
    }
    let output = tokio::time::timeout(SYSTEMCTL_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(first.to_owned())
}

/// Prüft, ob Client und Daemon dieselbe Major-Version sprechen.
///
/// Eine andere Major heißt: Nachrichten, die der eine schickt, versteht der
/// andere nicht mehr. Eine kleinere Minor beim Daemon ist dagegen kein
/// Fehler, nur eine Notiz: additive Änderungen bleiben lesbar.
pub fn check_proto(info: &v1::Info) -> Result<(), Failure> {
    if info.proto_major == PROTO_MAJOR {
        return Ok(());
    }
    Err(Failure::new(
        Diagnostic::builder(codes::DAEMON_002, Severity::Blocking)
            .why(format!(
                "the background service speaks contract {}.{}, this humanitl speaks {PROTO_MAJOR}.{PROTO_MINOR}",
                info.proto_major, info.proto_minor
            ))
            .fix(FixAction::CopyCommand(
                humanitl_core::diagnostics::RESTART_DAEMON_COMMAND.to_owned(),
            ))
            .build(),
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    fn daemon_cmd(args: &[&str]) -> crate::cli::DaemonCmd {
        use clap::Parser as _;
        let cli =
            crate::cli::Cli::try_parse_from(["humanitl", "daemon"].iter().chain(args)).unwrap();
        match cli.cmd {
            crate::cli::Cmd::Daemon { cmd } => cmd,
            _ => panic!("not a daemon command"),
        }
    }

    /// Als root endet jedes Unterkommando, das den Dienst anfasst, vor dem
    /// ersten Schritt, und der einzige Ausweg ist das eigene Konto; nur
    /// `install --print` zeigt weiter, was es täte.
    #[test]
    fn as_root_the_only_way_out_is_the_own_account() {
        for args in [
            &["status"][..],
            &["install"],
            &["install", "--no-start"],
            &["logs"],
            &["restart"],
            &["uninstall"],
            &["retire-if-idle"],
        ] {
            let refused = super::refuse_root(&daemon_cmd(args), true).unwrap_err();
            let finding = refused.diagnostic;
            assert_eq!(finding.code, super::codes::DAEMON_010, "{args:?}");
            assert!(
                finding
                    .why
                    .starts_with(humanitl_config::system_tool::AS_ROOT),
                "{args:?}: {}",
                finding.why
            );
            assert_eq!(finding.fix, None, "{args:?}");
            assert!(
                super::refuse_root(&daemon_cmd(args), false).is_ok(),
                "{args:?}"
            );
        }
        assert!(super::refuse_root(&daemon_cmd(&["install", "--print"]), true).is_ok());
    }

    #[test]
    fn the_appimage_path_is_recorded_for_the_daemon_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data/humanitl");
        let image = dir.path().join("Apps/Humanitl.AppImage");
        super::record_appimage(&data, &image).unwrap();
        let record = data.join(humanitl_ipc::update::APPIMAGE_RECORD);
        assert_eq!(
            std::fs::metadata(&record).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(humanitl_ipc::update::appimage_trusted(
            &image,
            &record,
            &data.join("ledger.json")
        ));
        assert!(!humanitl_ipc::update::appimage_trusted(
            &dir.path().join("Victim.AppImage"),
            &record,
            &data.join("ledger.json")
        ));
        assert!(super::record_appimage(&data, std::path::Path::new("rel.AppImage")).is_err());
    }

    #[test]
    fn refresh_waits_for_a_session_and_for_an_unreadable_answer() {
        use super::{RefreshSkip, refresh_gate, retire::Outcome};
        for idle in [false, true] {
            assert_eq!(
                refresh_gate(Outcome::Busy, idle),
                Some(RefreshSkip::SessionHolds)
            );
            assert_eq!(
                refresh_gate(Outcome::Unknown, idle),
                Some(RefreshSkip::SessionHolds)
            );
            assert_eq!(refresh_gate(Outcome::Retired, idle), None);
            assert_eq!(refresh_gate(Outcome::NoDaemon, idle), None);
        }
        // Ein Daemon vor 1.19: nur wenn `Sandbox(Status)` keine Sitzung zeigt.
        assert_eq!(
            refresh_gate(Outcome::Unsupported, false),
            Some(RefreshSkip::SessionHolds)
        );
        assert_eq!(refresh_gate(Outcome::Unsupported, true), None);
    }

    use std::os::unix::fs::MetadataExt as _;

    use super::Staged;

    /// Eine Kopie mit einem `current`, das auf sie zeigt, und einer älteren
    /// daneben.
    fn two_copies() -> (tempfile::TempDir, Staged) {
        let base = tempfile::tempdir().expect("a base");
        let old = base.path().join("0.0.0.old");
        let new = base.path().join("0.0.0.new");
        std::fs::create_dir(&old).expect("the old copy");
        std::fs::create_dir(&new).expect("the new copy");
        let link = base.path().join("current");
        std::os::unix::fs::symlink(&new, &link).expect("current");
        let owner = std::fs::metadata(base.path()).expect("the base").uid();
        let staged = Staged {
            dir: new,
            link,
            previous: Some(old),
            owner,
            _lock: None,
        };
        (base, staged)
    }

    /// Lässt sich `current` nicht zurückhängen, bleibt die neue Kopie liegen:
    /// `current` zeigt weiter auf vollständige Binaries statt ins Leere.
    #[test]
    fn a_failed_restore_keeps_the_copy_current_points_at() {
        let (base, staged) = two_copies();
        // Ein Verzeichnis unter dem Namen, den das Umhängen für seinen
        // Zwischenverweis braucht: Das Umhängen scheitert, das Löschen der
        // Kopie ginge.
        std::fs::create_dir(
            base.path()
                .join(format!("current.tmp-{}", std::process::id())),
        )
        .expect("the blocking directory");
        assert!(
            staged.restore(super::running::MainPid::Absent).is_err(),
            "a failed repoint is reported"
        );

        assert!(staged.dir.is_dir(), "the copy current points at stays");
        assert_eq!(
            std::fs::read_link(&staged.link).expect("current"),
            staged.dir
        );
    }

    /// Worauf `current` gerade zeigt, bleibt beim Aufräumen stehen, auch wenn
    /// es weder die eigene Kopie ist noch die, auf die `current` vorher zeigte:
    /// So sieht es aus, wenn ein zweiter Lauf daneben `current` umgehängt hat
    /// (HUM-077, Review).
    #[test]
    fn retiring_never_removes_what_current_points_at_now() {
        let (base, staged) = two_copies();
        let other = base.path().join("0.0.0.1000-2");
        std::fs::create_dir(&other).expect("the copy of another run");
        let tmp = base.path().join("current.swap");
        std::os::unix::fs::symlink(&other, &tmp).expect("a link");
        std::fs::rename(&tmp, &staged.link).expect("current points at the other copy");

        staged.retire_strays(super::running::MainPid::Absent);
        assert!(other.is_dir(), "the copy current points at went");

        let previous = staged.previous.clone().expect("a previous copy");
        std::fs::rename(
            base.path().join("0.0.0.old"),
            base.path().join("0.0.0.2000-3"),
        )
        .expect("the previous copy gets a copy name");
        let previous_now = base.path().join("0.0.0.2000-3");
        let staged = super::Staged {
            previous: Some(previous_now.clone()),
            ..staged
        };
        let tmp = base.path().join("current.swap");
        std::os::unix::fs::symlink(&previous_now, &tmp).expect("a link");
        std::fs::rename(&tmp, &staged.link).expect("current points at the previous copy");
        staged.retire_previous(super::running::MainPid::Absent);
        assert!(
            previous_now.is_dir(),
            "the previous copy current points at went"
        );
        assert!(!previous.exists());
    }

    /// Eine ältere Kopie eines anderen Kontos wird nicht entfernt. Fragt das
    /// echte `/proc`, das es nur unter Linux gibt (HUM-312).
    #[cfg(target_os = "linux")]
    #[test]
    fn retire_previous_leaves_a_copy_of_another_owner() {
        let (_base, mut staged) = two_copies();
        let previous = staged.previous.clone().expect("a previous copy");
        staged.owner += 1;
        staged.retire_previous(super::running::MainPid::Absent);
        assert!(previous.is_dir(), "another owner's copy stays");

        staged.owner -= 1;
        staged.retire_previous(super::running::MainPid::Absent);
        assert!(!previous.exists(), "our own older copy goes");
    }

    use humanitl_ipc::{PROTO_MAJOR, PROTO_MINOR, v1};

    use super::check_proto;
    use crate::cmd::EXIT_DAEMON;

    fn info(major: u32) -> v1::Info {
        v1::Info {
            daemon_version: "0.0.0".to_owned(),
            proto_major: major,
            proto_minor: PROTO_MINOR,
            capabilities: vec!["hold".to_owned()],
            session_id: String::new(),
            intercept: None,
        }
    }

    /// Nur ein Name in der Form, die `stage` vergibt, ist eine Kopie; nur
    /// solche räumen `install` und `uninstall --purge-binaries` weg.
    #[test]
    fn only_names_stage_gives_are_copies() {
        use super::copy_version;

        assert_eq!(copy_version("0.0.12.1726000000123-4242"), Some("0.0.12"));
        assert_eq!(copy_version("0.1.0-rc.1.17-2"), Some("0.1.0-rc.1"));
        for name in [
            "current",
            "current.tmp-12",
            "0.0.0.old",
            "0.0.0.12",
            "0.0.0.12-",
            "0.0.0.-12",
            ".12-34",
            "0.0.0.1x-2",
            "notes.txt",
        ] {
            assert_eq!(copy_version(name), None, "{name} is taken for a copy");
        }
    }

    #[test]
    fn the_same_major_is_accepted() {
        assert!(check_proto(&info(PROTO_MAJOR)).is_ok());
    }

    #[test]
    fn another_major_is_daemon_002_with_exit_two() {
        let failure = check_proto(&info(PROTO_MAJOR + 1)).expect_err("a newer daemon is refused");
        assert_eq!(failure.diagnostic.code.as_str(), "DAEMON_002");
        assert_eq!(failure.exit, EXIT_DAEMON);
    }
}
