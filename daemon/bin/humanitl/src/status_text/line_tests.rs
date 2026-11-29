//! Die Statuszeile: Goldtexte je Breite, Reihenfolge des Weglassens, die
//! verstrichene Frist, die Uhr des Hintergrunddiensts und die Farbe
//! (GitHub #146).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::{Duration, SystemTime};

use humanitl_config::StatusField;
use humanitl_ipc::v1;

use super::{Field, MIN_COLUMNS, Snapshot, Style, fields, fit, layout};

/// Die Uhr des Hintergrunddiensts zum Schnappschuss.
const T: i64 = 1_800_000_000;

const UTF8: Style = Style {
    utf8: true,
    colour: false,
};
const ASCII: Style = Style {
    utf8: false,
    colour: false,
};

#[allow(clippy::unnecessary_wraps)] // the fields are options
fn at(seconds: i64) -> Option<prost_types::Timestamp> {
    Some(prost_types::Timestamp { seconds, nanos: 0 })
}

fn local(seconds: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).unwrap_or_default())
}

/// Ein Schnappschuss, in dem jedes Feld gesetzt ist; empfangen, als die
/// eigene Uhr `T` zeigte.
fn full() -> v1::SessionStatus {
    v1::SessionStatus {
        session_id: "s1".to_owned(),
        project_dir: "/home/me/shop".to_owned(),
        server_time: at(T),
        holds: Some(v1::Holds {
            count: 2,
            nearest_deadline: at(T + 42),
            ..v1::Holds::default()
        }),
        last_block: Some(v1::LastBlock {
            host: "registry.npmjs.org".to_owned(),
            at: at(T - 60),
            outcome: v1::WhyOutcome::BlockedByRule as i32,
            ..v1::LastBlock::default()
        }),
        isolation: Some(v1::IsolationStatus {
            level: v1::IsolationLevel::Namespaces as i32,
            backend: "bubblewrap".to_owned(),
            floor_met: true,
            ..v1::IsolationStatus::default()
        }),
        folder: Some(v1::FolderStatus {
            mode: v1::FolderMode::WorkingCopy as i32,
            ..v1::FolderStatus::default()
        }),
        network: Some(v1::NetworkStatus {
            mode: v1::NetworkMode::Ask as i32,
            ask_where: "terminal".to_owned(),
            ..v1::NetworkStatus::default()
        }),
        model_server: Some(v1::ModelServerStatus {
            name: "llama-lan".to_owned(),
            level: v1::SettingLevel::ThisProject as i32,
            reach: v1::Reach::Lan as i32,
            ..v1::ModelServerStatus::default()
        }),
        agent: Some(v1::AgentStatus {
            id: "claude".to_owned(),
            version: "2.1.3".to_owned(),
            source: v1::AgentSource::Depot as i32,
            ..v1::AgentStatus::default()
        }),
        changes: vec![v1::PendingChanges {
            count: 14,
            since: at(T - 7200),
            ..v1::PendingChanges::default()
        }],
        ..v1::SessionStatus::default()
    }
}

/// Der Hintergrunddienst mit einem Problem und fünf wartenden Anfragen
/// insgesamt, drei davon in anderen Sitzungen.
fn troubled() -> v1::DaemonStatus {
    v1::DaemonStatus {
        version: "0.8.0".to_owned(),
        state: v1::ServiceState::Degraded as i32,
        problems: vec![v1::Diagnostic {
            code: "LIMIT_006".to_owned(),
            ..v1::Diagnostic::default()
        }],
        holds: 5,
        ..v1::DaemonStatus::default()
    }
}

fn healthy() -> v1::DaemonStatus {
    v1::DaemonStatus {
        version: "0.8.0".to_owned(),
        state: v1::ServiceState::Running as i32,
        ..v1::DaemonStatus::default()
    }
}

fn received(status: v1::SessionStatus, at: i64) -> Snapshot {
    Snapshot {
        status,
        received_at: local(at),
    }
}

fn all_fields(status: v1::SessionStatus, daemon: &v1::DaemonStatus) -> Vec<Field> {
    fields(&received(status, T), Some(daemon), &StatusField::ALL)
}

fn names(fields: &[Field]) -> Vec<StatusField> {
    fields.iter().map(|field| field.name).collect()
}

#[test]
fn golden_lines_at_120_80_40_and_20_columns() {
    let fields = all_fields(full(), &troubled());
    let now = local(T);
    let golden = [
        (
            120,
            "2 · 0:42 · service ! · blocked: rule · namespaces · copy · ask · llama-lan LAN · \
             claude · 14 changes",
            "2 - 0:42 | service ! | blocked: rule | namespaces | copy | ask | llama-lan LAN | \
             claude | 14 changes",
        ),
        (
            80,
            "2 · 0:42 · service ! · blocked: rule · namespaces · copy · ask · llama-lan LAN",
            "2 - 0:42 | service ! | blocked: rule | namespaces | copy | ask | llama-lan LAN",
        ),
        (
            40,
            "2 · 0:42 · service ! · blocked: rule",
            "2 - 0:42 | service ! | blocked: rule",
        ),
        (20, "2 · 0:42 · service !", "2 - 0:42 | service !"),
    ];
    for (columns, utf8, ascii) in golden {
        let line = fit(&fields, columns, now, UTF8);
        assert_eq!(line, utf8, "UTF-8 at {columns}");
        assert!(line.chars().count() <= columns, "{line:?}");
        let line = fit(&fields, columns, now, ASCII);
        assert_eq!(line, ascii, "ASCII at {columns}");
        assert!(line.is_ascii(), "{line:?}");
        assert!(line.len() <= columns, "{line:?}");
    }
    assert_eq!(fit(&fields, 19, now, UTF8), "");
    assert_eq!(fit(&fields, 19, now, ASCII), "");
}

/// Wo alle Felder lang passen, stehen sie lang, mit „+N in other sessions"
/// und dem Wort für den Ort des Modellservers.
#[test]
fn a_wide_terminal_gets_every_long_form() {
    let fields = all_fields(full(), &troubled());
    let line = fit(&fields, 400, local(T), UTF8);
    assert_eq!(
        line,
        "2 wait for a decision · 0:42 · +3 in other sessions · Background service: 1 problem · \
         Blocked: registry.npmjs.org · blocked by a rule · Namespaces (shared kernel) · \
         bubblewrap · minimum met · Working copy · Ask · llama-lan · This project · LAN · \
         claude 2.1.3 · installed in isolation · 14 changes · 2 h"
    );
}

/// Eine Spalte nach der anderen schmaler: Felder gehen nur in der
/// Reihenfolge von ADR-0026 Punkt 2, `holds` und `service` bleiben bei
/// jeder Breite ab 20. Die Reihenfolge steht hier wörtlich und nicht als
/// `DROP_ORDER`: Mutationsbeweis, wer `model` und `folder` in `DROP_ORDER`
/// tauscht, färbt diesen Test rot.
#[test]
fn fields_drop_one_column_at_a_time_only_in_the_fixed_order() {
    let expected_order = [
        StatusField::Agent,
        StatusField::Changes,
        StatusField::Model,
        StatusField::Folder,
        StatusField::Network,
        StatusField::Isolation,
        StatusField::LastBlock,
    ];
    for style in [UTF8, ASCII] {
        let fields = all_fields(full(), &troubled());
        let now = local(T);
        let mut dropped = 0;
        for columns in (MIN_COLUMNS..=400).rev() {
            let shown = layout(&fields, columns, now, style.utf8).expect("at least 20");
            assert!(
                super::plain_width(&shown, now, style) <= columns,
                "the short forms of holds and service fit at {columns}"
            );
            let shown = shown
                .iter()
                .map(|(field, _)| field.name)
                .collect::<Vec<_>>();
            let gone: Vec<StatusField> = StatusField::ALL
                .into_iter()
                .filter(|name| !shown.contains(name))
                .collect();
            assert!(gone.len() >= dropped, "a field came back at {columns}");
            dropped = gone.len();
            let mut expected = expected_order[..dropped].to_vec();
            expected.sort_by_key(|name| StatusField::ALL.iter().position(|n| n == name));
            assert_eq!(gone, expected, "at {columns} columns");
            assert!(shown.contains(&StatusField::Holds), "holds at {columns}");
            assert!(
                shown.contains(&StatusField::Service),
                "service at {columns}"
            );
            let line = fit(&fields, columns, now, style);
            assert!(line.chars().count() <= columns, "{columns}: {line:?}");
        }
        assert_eq!(
            dropped,
            expected_order.len(),
            "at 20 only holds and service"
        );
    }
}

/// Ein Schnappschuss mit einer verstrichenen Frist bei `a.io`, ohne
/// wartende Anfrage und ohne Problem.
fn passed_deadline() -> Vec<Field> {
    let mut status = full();
    status.holds = None;
    status.last_block = Some(v1::LastBlock {
        host: "a.io".to_owned(),
        at: at(T),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        ..v1::LastBlock::default()
    });
    all_fields(status, &healthy())
}

/// ADR-0026 Punkt 4.2: Zehn Sekunden lang steht die verstrichene Frist lang
/// und geht nicht, auch bei 40 Spalten; danach gelten die gewöhnlichen
/// Regeln. Die Uhr ist eingesetzt, nicht die des Systems.
#[test]
fn a_passed_deadline_stays_long_for_ten_seconds_then_follows_the_rules() {
    let fields = passed_deadline();
    for seconds in [0, 5, 9] {
        assert_eq!(
            fit(&fields, 40, local(T + seconds), UTF8),
            "Blocked: a.io · deadline passed",
            "{seconds} s after"
        );
    }
    // Wo sie auch mit gekürztem Host nicht passt, steht sie kurz, aber ganz.
    assert_eq!(fit(&fields, 20, local(T + 9), UTF8), "blocked: deadline");
    for seconds in [10, 60] {
        assert_eq!(
            fit(&fields, 40, local(T + seconds), UTF8),
            "blocked: deadline · namespaces · ask",
            "{seconds} s after"
        );
    }
    // Danach steht sie kurz, wie jede andere Sperre.
    assert_eq!(fit(&fields, 20, local(T + 10), UTF8), "blocked: deadline");
}

/// Die Restzeit kommt aus `nearest_deadline` und `server_time`, nicht aus
/// der eigenen Uhr: Ein Hintergrunddienst, dessen Uhr 30 s vorgeht, zeigt
/// dieselbe Restzeit wie einer ohne Abstand. Mutationsbeweis: Wer die Frist
/// ohne Korrektur auf die eigene Uhr legt, sieht 1:10 statt 0:40.
#[test]
fn the_countdown_follows_the_clock_of_the_background_service() {
    let in_step = received(full(), T);
    let mut ahead = full();
    ahead.server_time = at(T + 30);
    ahead.holds = Some(v1::Holds {
        count: 2,
        nearest_deadline: at(T + 72),
        ..v1::Holds::default()
    });
    let ahead = received(ahead, T);
    let daemon = troubled();
    let now = local(T + 2);
    let in_step = fit(
        &fields(&in_step, Some(&daemon), &StatusField::ALL),
        80,
        now,
        UTF8,
    );
    let ahead = fit(
        &fields(&ahead, Some(&daemon), &StatusField::ALL),
        80,
        now,
        UTF8,
    );
    assert_eq!(in_step, ahead);
    assert!(in_step.starts_with("2 · 0:40 · "), "{in_step:?}");
    // Eine verstrichene Frist zeigt 0:00, nie eine negative Zeit.
    let late = fit(&all_fields(full(), &troubled()), 20, local(T + 100), UTF8);
    assert_eq!(late, "2 · 0:00 · service !");
}

/// `ui.status_fields = ["agent"]` zeigt `holds` und `service` trotzdem, und
/// die Einstellung ordnet nie um.
#[test]
fn the_chosen_fields_never_lose_holds_and_service_nor_reorder() {
    let snapshot = received(full(), T);
    let daemon = troubled();
    let only_agent = fields(&snapshot, Some(&daemon), &[StatusField::Agent]);
    assert_eq!(
        names(&only_agent),
        [StatusField::Holds, StatusField::Service, StatusField::Agent]
    );
    let reversed: Vec<StatusField> = StatusField::ALL.into_iter().rev().collect();
    assert_eq!(
        names(&fields(&snapshot, Some(&daemon), &reversed)),
        StatusField::ALL
    );
    assert_eq!(super::ORDER, StatusField::ALL);
    assert_eq!(
        humanitl_config::UiConfig::default().status_fields,
        super::ORDER.to_vec()
    );
}

/// Die Bedingungen „Shown when" aus ADR-0026 Punkt 2.
#[test]
fn each_field_shows_only_when_its_condition_holds() {
    let mut quiet = full();
    quiet.holds = Some(v1::Holds::default());
    quiet.last_block = None;
    quiet.model_server = Some(v1::ModelServerStatus::default());
    quiet.changes = vec![v1::PendingChanges::default()];
    let shown = names(&fields(
        &received(quiet, T),
        Some(&healthy()),
        &StatusField::ALL,
    ));
    assert_eq!(
        shown,
        [
            StatusField::Isolation,
            StatusField::Folder,
            StatusField::Network,
            StatusField::Agent,
        ]
    );
    // Ohne Hintergrunddienst steht `service` da.
    let unreachable = fields(&received(full(), T), None, &StatusField::ALL);
    let line = fit(&unreachable, 400, local(T), UTF8);
    assert!(
        line.contains("Background service: not reachable"),
        "{line:?}"
    );
}

/// Jeder Ort eines Modellservers ist ein Wort; einer, der noch nicht geprüft
/// ist, heißt nie „local".
#[test]
fn the_model_field_always_names_where_the_server_is() {
    for (reach, word) in [
        (v1::Reach::Local, "local"),
        (v1::Reach::Lan, "LAN"),
        (v1::Reach::Cloud, "CLOUD"),
        (v1::Reach::Unknown, "not checked yet"),
        (v1::Reach::Unspecified, "not checked yet"),
    ] {
        let mut status = full();
        status.model_server = Some(v1::ModelServerStatus {
            name: "m".to_owned(),
            reach: reach as i32,
            ..v1::ModelServerStatus::default()
        });
        let fields = fields(
            &received(status, T),
            Some(&healthy()),
            &[StatusField::Model],
        );
        assert_eq!(
            fit(&fields, 400, local(T), UTF8),
            format!("2 wait for a decision · 0:42 · m · {word}")
        );
        assert_eq!(
            fit(&fields, 30, local(T), UTF8),
            format!("2 · 0:42 · m {word}")
        );
    }
}

/// Farbe wiederholt nur Wörter, und `NO_COLOR` oder `TERM=dumb` nehmen jede
/// Steuerfolge aus der Zeile.
#[test]
fn no_color_removes_every_escape_sequence() {
    let mut status = full();
    status.model_server = Some(v1::ModelServerStatus {
        name: "api".to_owned(),
        reach: v1::Reach::Cloud as i32,
        ..v1::ModelServerStatus::default()
    });
    let fields = all_fields(status, &troubled());
    let now = local(T + 20);
    for (no_color, term, terminal) in [
        (Some("1"), Some("xterm-256color"), true),
        (None, Some("dumb"), true),
        (None, Some("xterm-256color"), false),
    ] {
        let colour = crate::render::colour_allowed(no_color, term, terminal);
        assert!(!colour, "{no_color:?} {term:?} {terminal}");
        for columns in [400, 80, 20] {
            let line = fit(&fields, columns, now, Style { utf8: true, colour });
            assert!(!line.contains('\u{1b}'), "{line:?}");
        }
    }
    // Die Gegenprobe: Mit Farbe färben das Problem, die Cloud und die Frist
    // unter 30 s, und die Wörter stehen trotzdem da.
    assert!(crate::render::colour_allowed(Some(""), Some("xterm"), true));
    let line = fit(
        &fields,
        400,
        now,
        Style {
            utf8: true,
            colour: true,
        },
    );
    assert!(
        line.contains("\u{1b}[31mBackground service: 1 problem\u{1b}[0m"),
        "{line:?}"
    );
    assert!(line.contains("CLOUD\u{1b}[0m"), "{line:?}");
    assert!(
        line.contains("\u{1b}[38;5;208m2 wait for a decision · 0:22"),
        "{line:?}"
    );
}

/// Ein Host mit Steuerzeichen erreicht das Terminal ohne sie; ohne UTF-8
/// steht nur ASCII da.
#[test]
fn a_hostile_host_reaches_the_line_without_control_characters() {
    let mut status = full();
    status.last_block = Some(v1::LastBlock {
        host: "evil\u{1b}]0;owned\u{7}\tbücher.example".to_owned(),
        outcome: v1::WhyOutcome::BlockedByPerson as i32,
        ..v1::LastBlock::default()
    });
    let fields = all_fields(status, &troubled());
    for style in [UTF8, ASCII] {
        let line = fit(&fields, 400, local(T), style);
        assert!(!line.chars().any(char::is_control), "{line:?}");
        if !style.utf8 {
            assert!(line.is_ascii(), "{line:?}");
            assert!(line.contains("b?cher.example"), "{line:?}");
            // Der Mittelpunkt der langen Formen wird ein Strich, kein `?`.
            assert!(line.contains("llama-lan - This project - LAN"), "{line:?}");
        }
    }
}

/// Eine verstrichene Frist bei `registry.npmjs.org`, fünf Sekunden alt, mit
/// `holds` Wartenden.
fn npm_passed(holds: u32) -> Vec<Field> {
    let mut status = full();
    status.holds = (holds > 0).then(|| v1::Holds {
        count: holds,
        nearest_deadline: at(T + 42),
        ..v1::Holds::default()
    });
    status.last_block = Some(v1::LastBlock {
        host: "registry.npmjs.org".to_owned(),
        at: at(T),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        ..v1::LastBlock::default()
    });
    all_fields(status, &healthy())
}

/// Ein Pflichtfeld wird nie abgeschnitten (Review #146): Erst wird der Host
/// der verstrichenen Frist in der Mitte gekürzt, „deadline passed" bleibt;
/// erst wenn auch das nicht passt, steht „blocked: deadline".
#[test]
fn a_passed_deadline_shortens_its_host_before_it_shortens_its_words() {
    let now = local(T + 5);
    let alone = npm_passed(0);
    assert_eq!(
        fit(&alone, 40, now, UTF8),
        "Blocked: regist…js.org · deadline passed"
    );
    assert_eq!(
        fit(&alone, 40, now, ASCII),
        "Blocked: regis...s.org - deadline passed"
    );
    let waiting = npm_passed(2);
    assert_eq!(
        fit(&waiting, 50, now, UTF8),
        "2 · 0:37 · Blocked: regist…s.org · deadline passed"
    );
    assert_eq!(fit(&waiting, 40, now, UTF8), "2 · 0:37 · blocked: deadline");
    assert_eq!(
        fit(&waiting, 40, now, ASCII),
        "2 - 0:37 | blocked: deadline"
    );
    for fields in [&alone, &waiting] {
        for columns in MIN_COLUMNS..=120 {
            let line = fit(fields, columns, now, UTF8);
            assert!(super::width(&line) <= columns, "{columns}: {line:?}");
            assert!(
                line.contains("deadline passed") || line.contains("blocked: deadline"),
                "{columns}: {line:?}"
            );
            assert!(
                !line.contains('…') || line.contains("deadline passed"),
                "{columns}: {line:?}"
            );
        }
    }
}

fn many(count: u32, pinned: bool) -> Vec<Field> {
    let mut status = full();
    status.holds = Some(v1::Holds {
        count,
        nearest_deadline: at(T + 42),
        ..v1::Holds::default()
    });
    if pinned {
        status.last_block = Some(v1::LastBlock {
            host: "registry.npmjs.org".to_owned(),
            at: at(T + 15),
            outcome: v1::WhyOutcome::DeadlinePassed as i32,
            ..v1::LastBlock::default()
        });
    }
    let mut daemon = troubled();
    daemon.holds = count;
    all_fields(status, &daemon)
}

/// 1000 Wartende und ein Problem des Hintergrunddiensts bei 20 Spalten:
/// beide ganz, notfalls ohne Restzeit. Mutationsbeweis: Ohne die engste
/// Form von `holds` schnitte das Ende „service !" ab.
#[test]
fn a_thousand_holds_and_a_service_problem_stay_whole_at_20_columns() {
    let now = local(T);
    assert_eq!(fit(&many(1000, false), 20, now, UTF8), "1000 · service !");
    assert_eq!(fit(&many(1000, false), 20, now, ASCII), "1000 | service !");
    assert_eq!(
        fit(&many(1000, false), 21, now, UTF8),
        "1000 0:42 · service !"
    );
    assert_eq!(
        fit(&many(u32::MAX, false), 20, now, UTF8),
        "9999+ · service !"
    );
    // Mit einer verstrichenen Frist dazu reicht der Platz nicht für alle
    // drei; gekürzt wird hinten, `holds` und `service` bleiben ganz.
    let line = fit(&many(1000, true), 20, local(T + 20), UTF8);
    assert!(line.starts_with("1000 · service !"), "{line:?}");
    assert!(super::width(&line) <= 20, "{line:?}");
}

/// Wird hinten gekürzt, behalten die Felder davor ihre Farbe, auch die
/// Frist unter 30 Sekunden.
#[test]
fn a_cut_line_keeps_the_colour_of_the_deadline() {
    let colour = Style {
        utf8: true,
        colour: true,
    };
    let line = fit(&many(1000, true), 20, local(T + 20), colour);
    assert_eq!(
        line,
        "\u{1b}[38;5;208m1000\u{1b}[0m · \u{1b}[31mservice !\u{1b}[0m"
    );
}

/// Breite in Zellen, nicht in Zeichen: CJK und Emoji belegen zwei.
/// Mutationsbeweis: Wer Zeichen zählt, lässt die Zeile über den Rand laufen.
#[test]
fn wide_characters_count_two_cells() {
    let mut status = full();
    status.model_server = Some(v1::ModelServerStatus {
        name: "東京サーバー".to_owned(),
        reach: v1::Reach::Lan as i32,
        ..v1::ModelServerStatus::default()
    });
    status.agent = Some(v1::AgentStatus {
        id: "🤖🤖🤖".to_owned(),
        ..v1::AgentStatus::default()
    });
    status.last_block = Some(v1::LastBlock {
        host: "例え.日本".to_owned(),
        at: at(T),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        ..v1::LastBlock::default()
    });
    let fields = all_fields(status, &troubled());
    for seconds in [0, 20] {
        for columns in MIN_COLUMNS..=200 {
            let line = fit(&fields, columns, local(T + seconds), UTF8);
            assert!(
                super::width(&line) <= columns,
                "{columns}: {} cells in {line:?}",
                super::width(&line)
            );
            // Ohne verstrichene Frist wird nur weggelassen und nie gekürzt:
            // Wer Zeichen statt Zellen zählt, glaubt eine Zeile passe, und
            // das Ende wird abgeschnitten.
            if seconds == 20 {
                assert!(!line.contains('…'), "{columns}: {line:?}");
            }
        }
    }
    assert_eq!(
        fit(&fields, 90, local(T + 20), UTF8),
        "2 · 0:22 · service ! · blocked: deadline · namespaces · copy · ask · 東京サーバー LAN"
    );
}

/// „blocked:" nur, wo Humanitl die Anfrage nicht hinausließ; „failed:", wo
/// sie unterwegs scheiterte.
#[test]
fn blocked_only_where_humanitl_refused() {
    for (outcome, short, long) in [
        (
            v1::WhyOutcome::BlockedByRule,
            "blocked: rule",
            "Blocked: h · blocked by a rule",
        ),
        (
            v1::WhyOutcome::DnsFailed,
            "failed: name not resolved",
            "Failed: h · name not resolved",
        ),
        (
            v1::WhyOutcome::ConnectFailed,
            "failed: connection refused",
            "Failed: h · connection refused",
        ),
        (
            v1::WhyOutcome::DecisionProxyClosed,
            "failed: decision proxy closed",
            "Failed: h · the decision proxy closed without an answer",
        ),
        (
            v1::WhyOutcome::AuthorityMismatch,
            "blocked: host and TLS name differ",
            "Blocked: h · host and TLS name differ",
        ),
    ] {
        let mut status = full();
        status.holds = None;
        status.last_block = Some(v1::LastBlock {
            host: "h".to_owned(),
            outcome: outcome as i32,
            ..v1::LastBlock::default()
        });
        let fields = fields(
            &received(status, T),
            Some(&healthy()),
            &[StatusField::LastBlock],
        );
        assert_eq!(fit(&fields, 400, local(T), UTF8), long);
        let narrower = super::width(long) - 1;
        assert_eq!(fit(&fields, narrower, local(T), UTF8), short);
    }
}

/// Die Pause hält das Fragen an: „decisions paused"; unter Block heißt sie
/// nichts.
#[test]
fn a_pause_speaks_of_decisions_and_never_of_block() {
    for (mode, long, short) in [
        (
            v1::NetworkMode::Ask,
            " · Ask · paused · ",
            " · decisions paused",
        ),
        (v1::NetworkMode::Block, " · Block · ", " · block"),
    ] {
        let mut status = full();
        status.holds = None;
        status.network = Some(v1::NetworkStatus {
            mode: mode as i32,
            ask_where: "ui".to_owned(),
            paused: true,
            ..v1::NetworkStatus::default()
        });
        let fields = all_fields(status, &healthy());
        let wide = fit(&fields, 400, local(T), UTF8);
        assert!(wide.contains(long), "{wide:?}");
        assert!(
            !(mode == v1::NetworkMode::Block && wide.contains("paused")),
            "{wide:?}"
        );
        let narrow = fit(&fields, 50, local(T), UTF8);
        assert!(narrow.ends_with(short), "{narrow:?}");
    }
}
