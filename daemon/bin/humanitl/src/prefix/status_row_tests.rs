#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use humanitl_config::{DetachKeys, StatusField, StatusLine};
use humanitl_ipc::v1;

use super::{Board, Chosen, Kind, LEAVE, StatusRow, TOO_SMALL, fits, kind, region, session_size};
use crate::prefix::stream::StreamState;
use crate::prefix::view::AgentView;
use crate::status_text::Style;
use crate::tui::Theme;

/// Ein Terminal, das jedes `write_all` als eigenes Stück behält: So sieht
/// ein Test, ob die Zeile je zwischen zwei Bytes eines Stücks stand.
#[derive(Default)]
struct Parts(Vec<Vec<u8>>);

impl Write for Parts {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.push(bytes.to_vec());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn view() -> AgentView<Parts> {
    AgentView::new(
        Parts::default(),
        StreamState::new(Arc::new(AtomicBool::new(false))),
        DetachKeys::Prefix(0x02),
        Theme::from_no_color(Some(std::ffi::OsStr::new("1"))),
    )
}

/// Alles, was das Terminal bekam, als Text.
fn all(view: &AgentView<Parts>) -> String {
    String::from_utf8_lossy(&view.out().0.concat()).into_owned()
}

/// Was das Terminal ab dem Stück `from` bekam.
fn since(view: &AgentView<Parts>, from: usize) -> String {
    String::from_utf8_lossy(&view.out().0[from..].concat()).into_owned()
}

const PLAIN: Style = Style {
    utf8: true,
    colour: false,
};

#[allow(clippy::unnecessary_wraps)] // the fields are options
fn at(seconds: i64) -> Option<prost_types::Timestamp> {
    Some(prost_types::Timestamp { seconds, nanos: 0 })
}

fn epoch(seconds: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
}

/// Ein Schnappschuss der Sitzung `s1` zur Zeit 1000 des Diensts.
fn status(revision: u64) -> v1::SessionStatus {
    v1::SessionStatus {
        session_id: "s1".to_owned(),
        sandbox_id: "box".to_owned(),
        revision,
        server_time: at(1000),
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
        ..v1::SessionStatus::default()
    }
}

fn snapshot(status: v1::SessionStatus) -> v1::sessions_event::Event {
    v1::sessions_event::Event::Snapshot(status)
}

fn daemon() -> v1::sessions_event::Event {
    v1::sessions_event::Event::Daemon(v1::DaemonStatus::default())
}

/// Eine Zeile für 80×24 mit Stand.
fn row() -> StatusRow {
    row_of(&StatusField::ALL)
}

/// Wie [`row`], nur mit diesen Feldern.
fn row_of(fields: &[StatusField]) -> StatusRow {
    let mut board = Board::new("", Chosen::new(fields));
    board.apply(snapshot(status(1)), epoch(1000));
    board.apply(daemon(), epoch(1000));
    StatusRow::new(true, (80, 24), board, PLAIN)
}

#[test]
fn the_kind_follows_the_setting_and_a_reader_never_reserves() {
    assert_eq!(kind(StatusLine::Row, false, true), Kind::Row);
    assert_eq!(kind(StatusLine::Row, true, true), Kind::Plain);
    assert_eq!(kind(StatusLine::Plain, false, true), Kind::Plain);
    assert_eq!(kind(StatusLine::Off, false, true), Kind::Off);
    assert_eq!(
        kind(StatusLine::Row, false, false),
        Kind::Off,
        "a recording"
    );
}

#[test]
fn chosen_fields_keep_the_order_of_the_line() {
    let chosen = Chosen::new(&[StatusField::Agent, StatusField::Holds]);
    assert_eq!(chosen.fields(), [StatusField::Holds, StatusField::Agent]);
    assert_eq!(
        Chosen::new(&StatusField::ALL).fields(),
        StatusField::ALL.to_vec()
    );
}

/// Unter 20 Spalten oder 5 Zeilen keine freie Zeile; die Sitzung behält
/// dann die ganze Größe. Mit Zeile eine weniger.
#[test]
fn small_terminals_get_no_row_and_the_session_one_row_less_otherwise() {
    assert!(fits((20, 5)));
    assert!(!fits((19, 24)));
    assert!(!fits((80, 4)));
    assert!(!fits((0, 0)), "an unknown size");
    assert_eq!(session_size(true, (80, 24)), (80, 23));
    assert_eq!(session_size(true, (19, 24)), (19, 24));
    assert_eq!(session_size(false, (80, 24)), (80, 24));
    assert_eq!(session_size(false, (0, 0)), crate::tty::FALLBACK_SIZE);
    assert!(TOO_SMALL.contains("humanitl sessions watch"));
}

/// Beim Anschluss: Platz schaffen, Rollbereich über 23 Zeilen, die Zeile in
/// Zeile 24, alles mit gesichertem Cursor.
#[test]
fn the_row_stands_in_the_last_row_below_a_scrolling_region() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    let out = all(&view);
    assert!(out.starts_with("\n\x1b[A\x1b7\x1b[1;23r\x1b8"), "{out:?}");
    assert!(
        out.contains("\x1b7\x1b[?6l\x1b(B\x0f\x1b[24;1H\x1b[0m\x1b[2KNamespaces"),
        "{out:?}"
    );
    assert!(out.ends_with("\x1b8"), "{out:?}");
    // Ohne Änderung kein zweites Zeichnen.
    let parts = view.out().0.len();
    row.settle(&mut view, epoch(1000)).unwrap();
    assert_eq!(view.out().0.len(), parts, "{:?}", all(&view));
}

/// Ein Stück mit `CSI r` (und jede andere Folge, die Rollbereich oder
/// Schirm zurücksetzt) wird gefolgt von dem wiederhergestellten Bereich und
/// der neu gezeichneten Zeile. Mutationsbeweis: das Wiederherstellen
/// auslassen (`region` in `settle` nicht setzen) macht ihn rot.
#[test]
fn a_reset_in_a_chunk_is_followed_by_the_region_and_the_row() {
    for chunk in [
        &b"\x1b[r"[..],
        b"\x1b[?1049h",
        b"\x1b[?1049l",
        b"\x1bc",
        b"\x1b[;r",
        b"\x1b[!p",
    ] {
        let mut view = view();
        let mut row = row();
        row.settle(&mut view, epoch(1000)).unwrap();
        let from = view.out().0.len();
        view.agent(chunk).unwrap();
        row.settle(&mut view, epoch(1000)).unwrap();
        let after = since(&view, from);
        let chunk_text = String::from_utf8_lossy(chunk);
        let at = after.find(chunk_text.as_ref()).unwrap();
        let rest = &after[at + chunk.len()..];
        assert!(
            rest.starts_with("\x1b7\x1b[1;23r\x1b8\x1b7\x1b[?6l\x1b(B\x0f\x1b[24;1H"),
            "{chunk_text:?}: {after:?}"
        );
    }
}

/// Ein Löschen des Schirms trifft die Zeile, nicht den Rollbereich: nur
/// die Zeile neu.
#[test]
fn a_clear_redraws_the_row_only() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    let from = view.out().0.len();
    view.agent(b"\x1b[H\x1b[2J").unwrap();
    row.settle(&mut view, epoch(1000)).unwrap();
    let after = since(&view, from);
    assert!(after.ends_with("\x1b8"), "{after:?}");
    assert!(after.contains("\x1b[24;1H"), "{after:?}");
    assert!(!after.contains("23r"), "{after:?}");
}

/// Ein Rollbereich des Agenten innerhalb seiner Zeilen bleibt, wie er ist;
/// einer bis zum Ende des Schirms endet vor der freien Zeile.
#[test]
fn an_agent_region_inside_its_rows_is_kept() {
    assert_eq!(region((5, 20), 23), b"\x1b7\x1b[5;20r\x1b8");
    assert_eq!(region((3, 0), 23), b"\x1b7\x1b[3;23r\x1b8");
    assert_eq!(region((1, 24), 23), b"\x1b7\x1b[1;23r\x1b8");
    assert_eq!(region((30, 0), 23), b"\x1b7\x1b[1;23r\x1b8");

    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    let from = view.out().0.len();
    view.agent(b"\x1b[5;20r").unwrap();
    row.settle(&mut view, epoch(1000)).unwrap();
    let after = since(&view, from);
    assert!(after.contains("\x1b7\x1b[5;20r\x1b8"), "{after:?}");
}

/// Die Zeile steht nie zwischen zwei Bytes eines Stücks: Jedes Stück geht
/// als ein Ganzes hinaus, jede Ausgabe der Zeile ist ein eigenes Stück
/// dahinter, und wo ein Stück mitten in einem Zeichen oder einer Folge
/// endet, wartet die Zeile auf das Stück, das es vollendet. Mutationsbeweis:
/// `row_free` ohne die Frage nach der Ruhe der Ausgabe macht ihn rot.
#[test]
fn the_row_never_stands_inside_a_chunk() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    let chunks: [&[u8]; 6] = [
        b"plain text ",
        b"\x1b[31mred\x1b[0m",
        b"half \xc3",
        b"\xa4 done",
        b"\x1b[3",
        b"1mcolour",
    ];
    for (revision, chunk) in (2_u64..).zip(chunks) {
        view.agent(chunk).unwrap();
        // Jedes Mal ein neuer Stand: Die Zeile will gezeichnet werden.
        let mut changed = status(revision);
        changed.holds = Some(v1::Holds {
            count: u32::try_from(revision).unwrap(),
            ..v1::Holds::default()
        });
        row.apply(snapshot(changed), epoch(1000));
        row.settle(&mut view, epoch(1000)).unwrap();
    }
    let parts = &view.out().0;
    let mut agent = Vec::new();
    let mut inside = false;
    for part in parts {
        let is_row = part.starts_with(b"\x1b7") || part.starts_with(b"\n\x1b[A");
        if is_row {
            assert!(!inside, "a row write inside a chunk: {parts:?}");
        } else {
            agent.extend_from_slice(part);
            // Ein Stück ist ganz, wenn es kein Zeichen und keine Folge offen
            // lässt; nur „half \xc3" und „\x1b[3" tun das.
            inside = part.ends_with(b"\xc3") || part.ends_with(b"\x1b[3");
        }
    }
    assert_eq!(
        agent,
        chunks.concat(),
        "the chunks arrive whole and in order"
    );
    assert!(all(&view).contains("\x1b[2K7 · "), "the last state");
}

/// Eine gehaltene Anfrage erscheint mit dem Schnappschuss, ohne Warten.
#[test]
fn a_hold_appears_with_its_snapshot() {
    let mut view = view();
    let mut row = row_of(&[StatusField::Holds]);
    row.settle(&mut view, epoch(1000)).unwrap();
    let mut held = status(2);
    held.holds = Some(v1::Holds {
        count: 1,
        nearest_deadline: at(1042),
        ..v1::Holds::default()
    });
    let from = view.out().0.len();
    row.apply(snapshot(held), epoch(1000));
    row.settle(&mut view, epoch(1000)).unwrap();
    assert!(
        since(&view, from).contains("1 waits for a decision · 0:42"),
        "{:?}",
        since(&view, from)
    );
    // Der Takt zeichnet die Restzeit neu, sobald sie sich ändert.
    let from = view.out().0.len();
    row.settle(&mut view, epoch(1001)).unwrap();
    assert!(
        since(&view, from).contains("0:41"),
        "{:?}",
        since(&view, from)
    );
}

/// Eine verstrichene Frist steht zehn Sekunden lang als „Blocked: HOST ·
/// deadline passed", auch wo andere Felder kurz stehen; danach zeichnet der
/// Takt die Zeile neu und die Frist steht kurz.
#[test]
fn a_passed_deadline_stands_for_ten_seconds() {
    let mut view = view();
    let mut row = row();
    let mut passed = status(2);
    passed.last_block = Some(v1::LastBlock {
        flow_id: "f1".to_owned(),
        host: "registry.npmjs.org".to_owned(),
        at: at(1000),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        code: String::new(),
    });
    row.apply(snapshot(passed), epoch(1000));
    row.settle(&mut view, epoch(1000)).unwrap();
    let long = "Blocked: registry.npmjs.org · deadline passed";
    assert!(all(&view).contains(long), "{:?}", all(&view));
    let from = view.out().0.len();
    row.settle(&mut view, epoch(1009)).unwrap();
    assert!(!since(&view, from).contains("blocked: deadline"));
    row.settle(&mut view, epoch(1011)).unwrap();
    let after = since(&view, from);
    assert!(after.contains("blocked: deadline"), "{after:?}");
    assert!(!after.contains(long), "{after:?}");
}

/// Solange eine Ansicht steht, zeichnet nichts; danach Rollbereich und
/// Zeile zusammen.
#[test]
fn a_view_holds_the_row_and_its_end_restores_it() {
    let mut view = view();
    let mut row = row_of(&[StatusField::Holds]);
    row.settle(&mut view, epoch(1000)).unwrap();
    view.open_help((80, 24)).unwrap();
    let from = view.out().0.len();
    let mut held = status(2);
    held.holds = Some(v1::Holds {
        count: 3,
        ..v1::Holds::default()
    });
    row.apply(snapshot(held), epoch(1000));
    row.settle(&mut view, epoch(1000)).unwrap();
    assert_eq!(view.out().0.len(), from, "nothing while the view stands");
    view.close().unwrap();
    row.invalidate();
    row.settle(&mut view, epoch(1000)).unwrap();
    let after = since(&view, from);
    assert!(
        after.contains("\x1b7\x1b[1;23r\x1b8\x1b7\x1b[?6l\x1b(B\x0f\x1b[24;1H"),
        "{after:?}"
    );
    assert!(after.contains("3 wait for a decision"), "{after:?}");
}

/// Ein Terminal, das zu klein wird, bekommt den ganzen Schirm zurück, einmal;
/// wird es wieder groß genug, steht die Zeile wieder.
#[test]
fn a_terminal_that_shrinks_below_the_minimum_gets_everything_back() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    row.resize((19, 24));
    assert_eq!(row.session_size(), (19, 24));
    let from = view.out().0.len();
    row.settle(&mut view, epoch(1000)).unwrap();
    row.settle(&mut view, epoch(1001)).unwrap();
    assert_eq!(since(&view, from), String::from_utf8_lossy(LEAVE));
    row.resize((100, 30));
    assert_eq!(row.session_size(), (100, 29));
    row.settle(&mut view, epoch(1001)).unwrap();
    assert!(since(&view, from).contains("\x1b[1;29r"));
    assert!(since(&view, from).contains("\x1b[30;1H"));
}

/// Ohne freie Zeile (`off`, `plain`, ein älterer Dienst) schreibt die Zeile
/// nichts, auch nicht nach einem Zurücksetzen des Agenten.
#[test]
fn without_a_reserved_row_nothing_is_written() {
    let mut view = view();
    let mut board = Board::new("", Chosen::new(&StatusField::ALL));
    board.apply(snapshot(status(1)), epoch(1000));
    board.apply(daemon(), epoch(1000));
    let mut row = StatusRow::new(false, (80, 24), board, PLAIN);
    row.settle(&mut view, epoch(1000)).unwrap();
    view.agent(b"\x1b[r").unwrap();
    row.settle(&mut view, epoch(1000)).unwrap();
    row.leave(&mut view);
    assert_eq!(all(&view), "\x1b[r");
}

/// Hinaus: Rollbereich zurück, unterste Zeile leer, Cursor zurück; nur
/// wenn die Zeile stand.
#[test]
fn leaving_resets_the_region_and_empties_the_last_row() {
    assert_eq!(
        LEAVE,
        b"\x1b7\x1b[?6l\x1b(B\x0f\x1b[r\x1b[999;1H\x1b[0m\x1b[2K\x1b8"
    );
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    row.leave(&mut view);
    row.leave(&mut view);
    let out = all(&view);
    assert!(out.ends_with(std::str::from_utf8(LEAVE).unwrap()));
    assert_eq!(out.matches("\x1b[r").count(), 1, "once: {out:?}");
}

/// Eine Panik im Anschluss gibt die Zeile über den Hook des Wächters
/// zurück. Mutationsbeweis: `take_row` in `leave_now` auslassen macht ihn
/// rot.
#[test]
fn a_panic_gives_the_row_back_through_the_guard() {
    use std::io::Read as _;

    let (mut read, write) = std::os::unix::net::UnixStream::pair().unwrap();
    let guard =
        crate::tui::guard::RowGuard::arm_on(std::os::fd::AsFd::as_fd(&write), LEAVE.to_vec())
            .unwrap();
    let panicked = std::panic::catch_unwind(|| panic!("the session loop fell over"));
    assert!(panicked.is_err());
    drop(guard);
    drop(write);
    let mut got = Vec::new();
    read.read_to_end(&mut got).unwrap();
    assert_eq!(got, LEAVE);
}

/// Text des Diensts kommt bereinigt in die Zeile: kein `ESC` außer den
/// eigenen Folgen.
#[test]
fn a_hostile_host_reaches_the_row_without_control_characters() {
    let mut view = view();
    let mut row = row();
    let mut hostile = status(2);
    hostile.last_block = Some(v1::LastBlock {
        flow_id: "f1".to_owned(),
        host: "evil\u{1b}]0;owned\u{7}.example\u{1b}[2J".to_owned(),
        outcome: v1::WhyOutcome::BlockedByRule as i32,
        ..v1::LastBlock::default()
    });
    row.apply(snapshot(hostile), epoch(1000));
    row.settle(&mut view, epoch(1000)).unwrap();
    let out = all(&view);
    assert!(!out.contains("\x1b]"), "{out:?}");
    assert!(!out.contains('\u{7}'), "{out:?}");
    assert!(!out.contains("\x1b[2J"), "{out:?}");
}

/// `plain`: ohne Farbe und ohne Folge, und eine Frist, die während des
/// Anschlusses verstrich, einmal; eine, die schon vorher stand, nicht.
#[test]
fn plain_lines_have_no_sequences_and_name_a_missed_deadline_once() {
    let mut board = Board::new("", Chosen::new(&[StatusField::Holds]));
    let mut before = status(1);
    before.last_block = Some(v1::LastBlock {
        flow_id: "old".to_owned(),
        host: "old.example".to_owned(),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        ..v1::LastBlock::default()
    });
    before.holds = Some(v1::Holds {
        count: 1,
        ..v1::Holds::default()
    });
    board.apply(snapshot(before), epoch(1000));
    board.apply(daemon(), epoch(1000));
    let first = board.plain_lines(80, epoch(1000), true);
    assert_eq!(
        first,
        ["1 waits for a decision"],
        "the old deadline is not missed"
    );
    assert!(first.iter().all(|line| !line.contains('\u{1b}')));

    let mut later = status(2);
    later.last_block = Some(v1::LastBlock {
        flow_id: "new".to_owned(),
        host: "new.example".to_owned(),
        outcome: v1::WhyOutcome::DeadlinePassed as i32,
        ..v1::LastBlock::default()
    });
    board.apply(snapshot(later), epoch(1000));
    // `ui.status_fields` ohne `last_block`: Die Frist steht nicht im Stand,
    // also kommt sie als eigene Zeile.
    let after = board.plain_lines(80, epoch(1100), true);
    assert_eq!(
        after.last().map(String::as_str),
        Some("Blocked: new.example · deadline passed"),
        "{after:?}"
    );
    let again = board.plain_lines(80, epoch(1100), true);
    assert!(again.len() <= 1, "the missed deadline only once: {again:?}");
}

/// Der Stand einer anderen Sandbox und ein älterer Schnappschuss ersetzen
/// den eigenen nicht; endet die eigene Sitzung, ist die Zeile leer.
#[test]
fn the_board_keeps_its_own_session() {
    let mut board = Board::new("box", Chosen::new(&StatusField::ALL));
    let mut other = status(5);
    other.session_id = "s2".to_owned();
    other.sandbox_id = "other".to_owned();
    board.apply(snapshot(other), epoch(1000));
    board.apply(daemon(), epoch(1000));
    assert!(!board.ready(), "not ours");
    board.apply(snapshot(status(3)), epoch(1000));
    assert!(board.ready());
    let mut older = status(2);
    older.folder = Some(v1::FolderStatus {
        mode: v1::FolderMode::ReadOnly as i32,
        ..v1::FolderStatus::default()
    });
    board.apply(snapshot(older), epoch(1000));
    assert!(board.line(200, epoch(1000), PLAIN).contains("Working copy"));
    board.apply(
        v1::sessions_event::Event::EndedSessionId("s1".to_owned()),
        epoch(1000),
    );
    assert_eq!(board.line(200, epoch(1000), PLAIN), "");
}

/// Ein gesicherter Cursor des Agenten (`ESC 7`, `CSI s`) hält die Zeile an,
/// ohne Frist: Ihr eigenes `ESC 7` überschriebe ihn. Erst nach seinem
/// `ESC 8` kommt die Zeile, mit dem neuen Stand. Mutationsbeweis:
/// `row_free` ohne die Frage nach dem gesicherten Cursor macht ihn rot.
#[test]
fn an_open_cursor_save_of_the_agent_holds_the_row() {
    for (save, restore) in [(&b"A\x1b7"[..], &b"\x1b8B"[..]), (b"A\x1b[s", b"\x1b[uB")] {
        let mut view = view();
        let mut row = row_of(&[StatusField::Holds]);
        row.settle(&mut view, epoch(1000)).unwrap();
        view.agent(save).unwrap();
        row.settle(&mut view, epoch(1000)).unwrap();
        let from = view.out().0.len();
        let mut held = status(2);
        held.holds = Some(v1::Holds {
            count: 5,
            ..v1::Holds::default()
        });
        row.apply(snapshot(held), epoch(1000));
        row.settle(&mut view, epoch(1000)).unwrap();
        // Auch eine Störung und der Takt zeichnen nicht.
        view.agent(b"\x1b[r").unwrap();
        row.settle(&mut view, epoch(1060)).unwrap();
        let during = since(&view, from);
        assert!(!during.contains("\x1b7"), "{during:?}");
        assert!(!during.contains("5 wait"), "{during:?}");
        view.agent(restore).unwrap();
        row.settle(&mut view, epoch(1060)).unwrap();
        let after = since(&view, from);
        let back = after
            .find(std::str::from_utf8(restore).unwrap())
            .expect("the restore");
        assert!(after[back..].contains("5 wait for a decision"), "{after:?}");
        assert!(after[back..].contains("\x1b[1;23r"), "{after:?}");
    }
}

/// Eine Position unter der letzten Zeile des Agenten und `ESC # 8` treffen
/// die Zeile; eine in seiner letzten Zeile (die Statuszeile von vim) oder
/// weiter oben nicht.
#[test]
fn a_cursor_below_the_agent_rows_redraws_the_row() {
    for (chunk, redraw) in [
        (&b"\x1b[24;1Hx"[..], true),
        (b"\x1b[23;1Hx", false),
        (b"\x1b[23dx", false),
        (b"\x1b[99;1fx", true),
        (b"\x1b[30dx", true),
        (b"\x1b#8", true),
        (b"\x1b[22;1Hx", false),
        (b"\x1b[Hx", false),
    ] {
        let mut view = view();
        let mut row = row();
        row.settle(&mut view, epoch(1000)).unwrap();
        let from = view.out().0.len();
        view.agent(chunk).unwrap();
        row.settle(&mut view, epoch(1000)).unwrap();
        assert_eq!(
            since(&view, from).contains("\x1b[24;1H"),
            redraw,
            "{:?}",
            String::from_utf8_lossy(chunk)
        );
    }
}

/// Wird das Terminal höher, wird die alte Zeile, die jetzt dem Agenten
/// gehört, geleert, und der Rollbereich des Agenten gilt als vergessen.
#[test]
fn a_taller_terminal_clears_the_old_row_and_forgets_the_agent_region() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    view.agent(b"\x1b[5;20r").unwrap();
    row.settle(&mut view, epoch(1000)).unwrap();
    let from = view.out().0.len();
    row.resize((80, 30));
    row.settle(&mut view, epoch(1000)).unwrap();
    let after = since(&view, from);
    assert!(after.contains("\x1b7\x1b[1;29r\x1b8"), "{after:?}");
    assert!(
        after.contains("\x1b[24;1H\x1b[0m\x1b[2K\x1b8"),
        "the old row is emptied: {after:?}"
    );
    assert!(after.contains("\x1b[30;1H"), "{after:?}");
}

/// Zeile und Rückweg setzen nach dem eigenen `ESC 7` Ursprungsmodus und
/// Zeichensatz neutral; `ESC 8` holt die des Agenten zurück.
#[test]
fn the_row_writes_in_a_neutral_state() {
    let mut view = view();
    let mut row = row();
    row.settle(&mut view, epoch(1000)).unwrap();
    assert!(all(&view).contains("\x1b7\x1b[?6l\x1b(B\x0f\x1b[24;1H"));
    assert!(LEAVE.starts_with(b"\x1b7\x1b[?6l\x1b(B\x0f"));
}
