//! Ein Bild der drehenden Faust, als Zeilen für ein Terminal (HUM-496).
//!
//! Reine Funktionen ohne Ein- und Ausgabe, damit jedes Bild prüfbar ist. Was
//! zu sehen ist, rechnet [`super::fist`] aus `assets/brand/ascii_fist.json`;
//! hier wird daraus Text.
//!
//! Ein Terminal-Zeichen trägt zwei Bildpunkte übereinander: oben die
//! Vordergrundfarbe von `▀`, unten die Hintergrundfarbe. Weil eine Zelle etwa
//! doppelt so hoch wie breit ist, sind die Bildpunkte damit ungefähr
//! quadratisch. Ohne Farbe (`NO_COLOR`) steht je Zelle ein Zeichen der
//! Helligkeitsleiter aus derselben Datei und keine einzige Steuerfolge; so
//! zeichnet auch die Anwendung ihre Faust.

use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;

use super::fist::{Model, Rgb};

/// Wie ein Bild gezeichnet wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palette {
    /// 24-Bit-Farbe mit Halbblöcken.
    TrueColor,
    /// Ohne Farbe und ohne Steuerfolgen: eine Helligkeitsleiter aus ASCII.
    Mono,
}

/// Ein Bild der Faust nach `turn` Umdrehungen, genau `rows` Zeilen mit je
/// genau `cols` sichtbaren Zeichen.
///
/// Mit [`Palette::TrueColor`] endet jede Zeile mit `ESC[0m`, damit keine
/// Farbe in die nächste Zeile oder in die Ausgabe danach läuft.
///
/// `None`, sobald `cancel` gesetzt ist ([`Model::frame`]).
#[must_use]
pub fn frame(
    model: &Model,
    turn: f64,
    cols: usize,
    rows: usize,
    palette: Palette,
    cancel: &AtomicBool,
) -> Option<Vec<String>> {
    if cols == 0 || rows == 0 {
        return Some(vec![String::new(); rows]);
    }
    let frame = model.frame(turn, cols, rows, cancel)?;
    let colour = |col: usize, row: usize| {
        let level = frame.pixel(col, row);
        (level >= 0.0).then(|| model.colour(level))
    };
    Some(
        (0..rows)
            .map(|row| match palette {
                Palette::TrueColor => colour_line(
                    (0..cols).map(|col| (colour(col, 2 * row), colour(col, 2 * row + 1))),
                ),
                Palette::Mono => (0..cols)
                    .map(|col| model.glyph(frame.cell(col, row)))
                    .collect(),
            })
            .collect(),
    )
}

/// Eine Zeile aus Halbblöcken in 24-Bit-Farbe.
fn colour_line(cells: impl Iterator<Item = (Option<Rgb>, Option<Rgb>)>) -> String {
    let mut line = String::new();
    let mut fg: Option<Rgb> = None;
    // `None` ist der Hintergrund des Terminals.
    let mut bg: Option<Rgb> = None;
    let set_fg = |line: &mut String, fg: &mut Option<Rgb>, c: Rgb| {
        if *fg != Some(c) {
            let _ = write!(line, "\x1b[38;2;{};{};{}m", c.0, c.1, c.2);
            *fg = Some(c);
        }
    };
    let set_bg = |line: &mut String, bg: &mut Option<Rgb>, c: Option<Rgb>| {
        if *bg != c {
            match c {
                Some(c) => {
                    let _ = write!(line, "\x1b[48;2;{};{};{}m", c.0, c.1, c.2);
                }
                None => line.push_str("\x1b[49m"),
            }
            *bg = c;
        }
    };
    for (top, bottom) in cells {
        match (top, bottom) {
            (None, None) => {
                set_bg(&mut line, &mut bg, None);
                line.push(' ');
            }
            (Some(top), None) => {
                set_bg(&mut line, &mut bg, None);
                set_fg(&mut line, &mut fg, top);
                line.push('▀');
            }
            (None, Some(bottom)) => {
                set_bg(&mut line, &mut bg, None);
                set_fg(&mut line, &mut fg, bottom);
                line.push('▄');
            }
            (Some(top), Some(bottom)) => {
                set_bg(&mut line, &mut bg, Some(bottom));
                set_fg(&mut line, &mut fg, top);
                line.push('▀');
            }
        }
    }
    line.push_str("\x1b[0m");
    line
}

/// Wie viele Zeichen einer Zeile ein Terminal zeigt: ohne die Steuerfolgen
/// `ESC[ … m`.
#[cfg(test)]
#[must_use]
pub fn visible_width(line: &str) -> usize {
    let mut count = 0;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::super::fist::Model;
    use super::{Palette, frame, visible_width};

    /// Ein Zeichen, das nie gesetzt wird.
    fn go() -> std::sync::atomic::AtomicBool {
        std::sync::atomic::AtomicBool::new(false)
    }

    /// Das Bild bei Winkel 0 ist nicht leer und passt genau in die Größe.
    #[test]
    fn a_frame_at_angle_zero_shows_the_fist_and_fits_the_size() {
        let model = Model::fist().expect("the embedded model");
        for (cols, rows) in [(60, 30), (40, 20), (17, 9)] {
            let lines = frame(&model, 0.0, cols, rows, Palette::TrueColor, &go()).unwrap();
            assert_eq!(lines.len(), rows, "{cols}x{rows}");
            for line in &lines {
                assert_eq!(visible_width(line), cols, "{cols}x{rows}: {line:?}");
                assert!(line.ends_with("\x1b[0m"), "the colour is reset per line");
            }
            let drawn: usize = lines
                .iter()
                .map(|line| line.matches(['▀', '▄']).count())
                .sum();
            // Die Faust füllt einen guten Teil der Fläche, nicht nur ein paar
            // Punkte.
            assert!(drawn * 6 > cols * rows, "{cols}x{rows}: only {drawn} cells");
        }
    }

    /// Die Faust dreht sich: Bilder bei verschiedenen Winkeln unterscheiden
    /// sich, und von der Seite ist sie deutlich schmaler als von vorn.
    #[test]
    fn the_fist_turns() {
        let model = Model::fist().expect("the embedded model");
        let filled = |turn: f64| -> usize {
            frame(&model, turn, 60, 30, Palette::Mono, &go())
                .unwrap()
                .iter()
                .map(|line| line.chars().filter(|c| *c != ' ').count())
                .sum()
        };
        let front = filled(0.0);
        let side = filled(0.25);
        assert!(side * 5 < front * 4, "front {front}, side {side}");
        assert_ne!(
            frame(&model, 0.0, 60, 30, Palette::Mono, &go()).unwrap(),
            frame(&model, 0.07, 60, 30, Palette::Mono, &go()).unwrap()
        );
    }

    /// Ohne Farbe steht keine einzige Steuerfolge im Bild, und jede Zeile hat
    /// genau die Breite.
    #[test]
    fn a_mono_frame_has_no_escape_codes() {
        let model = Model::fist().expect("the embedded model");
        let lines = frame(&model, 0.11, 60, 30, Palette::Mono, &go()).unwrap();
        assert_eq!(lines.len(), 30);
        for line in &lines {
            assert!(!line.contains('\x1b'), "{line:?}");
            assert_eq!(line.chars().count(), 60, "{line:?}");
        }
        assert!(lines.iter().any(|line| line.trim().len() > 10));
    }

    /// Eine Größe ohne Fläche liefert leere Zeilen und keine Panik.
    #[test]
    fn a_frame_without_area_is_empty() {
        let model = Model::fist().expect("the embedded model");
        assert!(
            frame(&model, 0.0, 0, 3, Palette::TrueColor, &go())
                .unwrap()
                .iter()
                .all(String::is_empty)
        );
        assert!(
            frame(&model, 0.0, 10, 0, Palette::Mono, &go())
                .unwrap()
                .is_empty()
        );
    }
}
