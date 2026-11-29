//! `sessions watch`: Art der Ausgabe, Neuzeichnen an Ort und Stelle und die
//! Zeilen mehrerer Sitzungen (GitHub #146).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use humanitl_config::{StatusField, StatusLine};
use humanitl_ipc::v1;

use super::{Board, Mode, Painter, changed, mode, stream_ended, utf8_locale};
use crate::status_text::Style;

const UTF8: Style = Style {
    utf8: true,
    colour: false,
};

#[test]
fn plain_comes_from_the_flag_the_setting_or_a_pipe() {
    assert_eq!(mode(false, StatusLine::Row, true), Mode::InPlace);
    assert_eq!(mode(false, StatusLine::Off, true), Mode::InPlace);
    assert_eq!(mode(true, StatusLine::Row, true), Mode::Plain);
    assert_eq!(mode(false, StatusLine::Plain, true), Mode::Plain);
    assert_eq!(mode(false, StatusLine::Row, false), Mode::Plain);
}

#[test]
fn the_first_locale_variable_that_is_set_decides_utf8() {
    assert!(utf8_locale(None, None, Some("de_DE.UTF-8")));
    assert!(utf8_locale(Some("en_US.utf8"), None, Some("C")));
    assert!(!utf8_locale(Some("C"), None, Some("de_DE.UTF-8")));
    assert!(utf8_locale(Some(""), Some("C.UTF-8"), None));
    assert!(!utf8_locale(None, None, None));
}

/// Eine Zeile: `\r`, Zeile löschen, Text, kein Zeilenumbruch. Zwei Zeilen
/// nach zweien: erst eine Zeile hoch. Eine nach zweien: die zweite wird
/// gelöscht, und der Cursor steht wieder in der ersten.
#[test]
fn the_painter_rewrites_its_own_rows_and_nothing_else() {
    let mut painter = Painter::default();
    assert_eq!(painter.frame(&["a".to_owned()]), "\r\x1b[2Ka");
    assert_eq!(painter.frame(&["b".to_owned()]), "\r\x1b[2Kb");
    assert_eq!(
        painter.frame(&["c".to_owned(), "d".to_owned()]),
        "\r\x1b[2Kc\n\r\x1b[2Kd"
    );
    assert_eq!(
        painter.frame(&["e".to_owned(), "f".to_owned()]),
        "\x1b[1A\r\x1b[2Ke\n\r\x1b[2Kf"
    );
    assert_eq!(
        painter.frame(&["g".to_owned()]),
        "\x1b[1A\r\x1b[2Kg\n\r\x1b[2K\x1b[1A"
    );
    assert_eq!(painter.frame(&["h".to_owned()]), "\r\x1b[2Kh");
}

fn snapshot(id: &str, dir: &str, revision: u64, holds: u32) -> v1::sessions_event::Event {
    v1::sessions_event::Event::Snapshot(v1::SessionStatus {
        session_id: id.to_owned(),
        project_dir: dir.to_owned(),
        revision,
        holds: Some(v1::Holds {
            count: holds,
            ..v1::Holds::default()
        }),
        folder: Some(v1::FolderStatus {
            mode: v1::FolderMode::Direct as i32,
            ..v1::FolderStatus::default()
        }),
        ..v1::SessionStatus::default()
    })
}

fn daemon(holds: u32) -> v1::sessions_event::Event {
    v1::sessions_event::Event::Daemon(v1::DaemonStatus {
        holds,
        ..v1::DaemonStatus::default()
    })
}

/// Mehrere Sitzungen ohne `SESSION`: eine Zeile je Sitzung mit dem Namen
/// des Projektordners davor. Ein älterer Schnappschuss ersetzt keinen
/// neueren; eine beendete Sitzung verschwindet.
#[test]
fn several_sessions_get_one_line_each_with_the_folder_name() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
    let mut board = Board::new(StatusField::ALL.to_vec(), false);
    board.apply(snapshot("s1", "/home/me/shop", 2, 1), now);
    board.apply(snapshot("s2", "/home/me/blog", 1, 0), now);
    assert!(
        !board.ready(),
        "the background service comes after the snapshots"
    );
    board.apply(daemon(3), now);
    assert_eq!(
        texts(&board.lines(None, None, UTF8)),
        [
            "shop: 1 waits for a decision · +2 in other sessions · Direct",
            "blog: Direct",
        ]
    );
    board.apply(snapshot("s1", "/home/me/shop", 1, 0), now);
    assert!(texts(&board.lines(None, None, UTF8))[0].contains("1 waits"));
    assert_eq!(
        board.apply(
            v1::sessions_event::Event::EndedSessionId("s1".to_owned()),
            now
        ),
        Some("s1".to_owned())
    );
    // Eine Sitzung allein braucht keinen Namen davor.
    assert_eq!(texts(&board.lines(None, None, UTF8)), ["Direct"]);

    // Nach einer Sitzung gefragt: kein Name davor, auch wenn zwei kämen.
    let mut one = Board::new(StatusField::ALL.to_vec(), true);
    one.apply(snapshot("s1", "/home/me/shop", 1, 0), now);
    one.apply(snapshot("s2", "/home/me/blog", 1, 0), now);
    one.apply(daemon(0), now);
    assert_eq!(
        texts(&one.lines(Some(80), Some(now), UTF8)),
        ["Direct", "Direct"]
    );
}

fn texts(lines: &[(String, String)]) -> Vec<String> {
    lines.iter().map(|(_, line)| line.clone()).collect()
}

fn pair(id: &str, line: &str) -> (String, String) {
    (id.to_owned(), line.to_owned())
}

/// `--plain` merkt sich je Sitzung die zuletzt geschriebene Zeile: Zwei
/// Sitzungen mit gleicher Zeile schreiben beide, eine Sitzung ohne Änderung
/// schreibt nichts. Mutationsbeweis: Eine Liste über alle Sitzungen ließe
/// die zweite gleiche Zeile aus.
#[test]
fn plain_prints_only_the_lines_that_changed_per_session() {
    let mut printed = HashMap::new();
    assert_eq!(
        changed(
            &mut printed,
            vec![pair("s1", "Direct"), pair("s2", "Direct")]
        ),
        ["Direct", "Direct"]
    );
    assert!(
        changed(
            &mut printed,
            vec![pair("s1", "Direct"), pair("s2", "Direct")]
        )
        .is_empty()
    );
    assert_eq!(
        changed(&mut printed, vec![pair("s1", "Ask"), pair("s2", "Direct")]),
        ["Ask"]
    );
    // Zurück zum Wort einer anderen Sitzung ist trotzdem eine Änderung.
    assert_eq!(
        changed(
            &mut printed,
            vec![pair("s1", "Direct"), pair("s2", "Direct")]
        ),
        ["Direct"]
    );
}

/// Der Name des Projektordners wird gekürzt, nicht die Zeile: Bei 30 Zellen
/// bleiben der Zeile 20, der Name bekommt den Rest. Zellen, nicht Zeichen:
/// ein Name aus CJK-Zeichen belegt zwei je Zeichen.
#[test]
fn a_long_folder_name_is_cut_to_its_budget() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
    let mut board = Board::new(StatusField::ALL.to_vec(), false);
    board.apply(snapshot("s1", "/home/me/一二三四五六七八九十", 1, 0), now);
    board.apply(
        snapshot("s2", "/home/me/a-very-long-project-folder-name", 1, 0),
        now,
    );
    board.apply(daemon(0), now);
    for (_, line) in board.lines(Some(30), Some(now), UTF8) {
        assert!(crate::status_text::width(&line) <= 30, "{line:?}");
        assert!(line.ends_with(": Direct"), "{line:?}");
    }
    assert_eq!(
        texts(&board.lines(Some(30), Some(now), UTF8))[1],
        "a-ve…ame: Direct"
    );
}

/// Reißt der Strom ohne Befund des Hintergrunddiensts ab, ist er gegangen:
/// `DAEMON_001`. Ein Fehler des Aufrufs bleibt, was er ist.
#[test]
fn a_broken_stream_means_the_background_service_went_away() {
    for status in [
        tonic::Status::unknown("h2 protocol error: connection reset"),
        tonic::Status::unavailable("transport error"),
        tonic::Status::cancelled("the connection closed"),
    ] {
        assert_eq!(
            stream_ended(&status).code.as_str(),
            "DAEMON_001",
            "{status:?}"
        );
    }
    assert_eq!(
        stream_ended(&tonic::Status::invalid_argument("no such session"))
            .code
            .as_str(),
        "CLI_001"
    );
}
