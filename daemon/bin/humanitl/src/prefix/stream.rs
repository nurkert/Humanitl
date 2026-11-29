//! Was die Ausgabe des Agenten über das Terminal sagt: kitty-Tastaturprotokoll
//! und Alternativschirm (GitHub #10).
//!
//! Der Daemon hat die Bytes schon gefiltert (`humanitl_core::TerminalFilter`,
//! Politik `FullScreen`); dieser Leser filtert nichts und ändert kein Byte.
//! Er sieht nur zu, was an das eigene Terminal geht, und merkt sich zwei
//! Dinge:
//!
//! - **Das kitty-Tastaturprotokoll.** `CSI > Flags u` legt Flags auf einen
//!   Stapel, `CSI < n u` nimmt `n` herunter (ohne `n` eines), `CSI = Flags ;
//!   Modus u` ändert die obersten. Haupt- und Alternativschirm haben je einen
//!   eigenen Stapel, wie im Protokoll beschrieben. Eingeschaltet heißt: Die
//!   obersten Flags verlangen eindeutige Folgen für Tasten mit
//!   Modifikatoren (Flag 1 oder 8). Nur dann schickt das Terminal
//!   `Ctrl+,` als `CSI 44;5u`. `CSI > … u` passiert den Filter
//!   `FullScreen` heute, also kommt der Zustand an.
//! - **Den Alternativschirm** (`CSI ? 1049 h`, `1047`, `47`). Eine Ansicht
//!   über einem Agenten auf dem gewöhnlichen Schirm zieht auf den
//!   Alternativschirm um und lässt dessen Bild beim Zurückkehren
//!   unberührt; über einem Vollbild-Agenten zeichnet sie darüber und lässt
//!   ihn danach neu zeichnen ([`super::view`]).
//!
//! - **Was die Statuszeile trifft** (GitHub #147): ein eigener Rollbereich
//!   (`CSI Oben ; Unten r`), das Zurücksetzen des Terminals (`ESC c`), der
//!   Wechsel des Schirms und jedes Löschen bis zum Ende des Schirms
//!   (`CSI J`). Danach stellt [`super::status_row`] den Rollbereich wieder
//!   her und zeichnet die Zeile neu ([`StreamState::take_disturbance`]).
//!
//! Der Zustand gilt für die Bytes, die schon auf dem Terminal stehen, nicht
//! für zurückgehaltene: Das Terminal schickt `CSI`-Folgen erst, nachdem es
//! das Einschalten gesehen hat.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// `ESC`.
const ESC: u8 = 0x1b;

/// `BEL`, das Ende einer OSC-Folge.
const BEL: u8 = 0x07;

/// Wie viele Parameterbytes eine Folge hier höchstens hat; eine längere ist
/// für diesen Leser keine.
const MAX_PARAMS: usize = 64;

/// Wie tief ein Stapel des Protokolls höchstens wird. Darüber fällt der
/// älteste Eintrag weg, wie das Protokoll es den Terminals vorschreibt.
const MAX_STACK: usize = 32;

/// Die Flags, unter denen das Terminal Tasten mit Modifikatoren eindeutig
/// schickt: „disambiguate" (1) und „report all keys" (8).
const DISAMBIGUATING: u32 = 1 | 8;

/// Wo der Leser in einer Folge steht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parse {
    /// Gewöhnlicher Text.
    Ground,
    /// Nach `ESC`.
    Escape,
    /// In einer CSI-Folge.
    Csi,
    /// In einer CSI-Folge mit mehr als [`MAX_PARAMS`] Parameterbytes: Sie
    /// wird bis zu ihrem Endbyte verschluckt; nur `r`, `J`, `H`, `f` und `d`
    /// zählen am Ende für die Statuszeile (GitHub #147).
    CsiIgnore,
    /// Nach `ESC #`.
    EscHash,
    /// In einer Zeichenkettenfolge (OSC und Verwandte), bis `BEL` oder `ST`.
    Text,
    /// Nach `ESC` in einer Zeichenkettenfolge.
    TextEscape,
}

/// Was ein Stück der Ausgabe an der freien untersten Zeile geändert haben
/// kann (GitHub #147).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Disturbance {
    /// Der Rollbereich kann nicht mehr der der Statuszeile sein: Der Agent
    /// hat einen eigenen gesetzt, das Terminal zurückgesetzt oder den Schirm
    /// gewechselt.
    pub region: bool,
    /// Die unterste Zeile kann gelöscht oder überschrieben sein.
    pub row: bool,
}

/// Was die Statuszeile von der Ausgabe des Agenten wissen muss (GitHub
/// #147).
#[derive(Debug)]
struct RowWatch {
    /// Der Rollbereich, den der Agent zuletzt gesetzt hat: oben und unten,
    /// 1-basiert; unten 0 heißt „bis zum Ende des Schirms" (GitHub #147).
    region: (u32, u32),
    /// Was seit dem letzten Abholen die Statuszeile getroffen haben kann.
    disturbance: Disturbance,
    /// Ob der Agent einen Cursor gesichert hat (`ESC 7`, `CSI s`), den er
    /// noch nicht zurückgeholt hat. Solange zeichnet die Statuszeile nicht:
    /// Ihr eigenes `ESC 7` überschriebe den einzigen Platz dafür (GitHub
    /// #147, Review).
    saved: bool,
    /// Wie viele Zeilen der Agent hat; 0 unbekannt. Eine Position darunter
    /// trifft die Statuszeile.
    rows: u32,
}

/// Der Zustand des Terminals, wie die Ausgabe ihn gesetzt hat.
#[derive(Debug)]
pub struct StreamState {
    /// Wo der Leser steht.
    parse: Parse,
    /// Die Parameter der laufenden CSI-Folge.
    params: Vec<u8>,
    /// Ob der Alternativschirm gilt.
    alt: bool,
    /// Die Stapel des Protokolls: gewöhnlicher Schirm, Alternativschirm.
    stacks: [Vec<u32>; 2],
    /// Die Flags unter dem leeren Stapel je Schirm: Nur `CSI = … u` ohne
    /// vorheriges `CSI > … u` setzt sie. Sie sind kein Eintrag des Stapels,
    /// damit das Verlassen nie mehr herunternimmt, als der Agent auflegte
    /// (Review zu GitHub #10).
    base: [u32; 2],
    /// Ob das Protokoll eingeschaltet ist; geteilt mit dem Leser der Tastatur.
    kitty: Arc<AtomicBool>,
    /// Ob der Agent eingefügten Text geklammert haben will (`CSI ? 2004 h`).
    paste: bool,
    /// Ob der Agent den Cursor versteckt hat (`CSI ? 25 l`).
    cursor_hidden: bool,
    /// Wie viele Folgebytes des laufenden UTF-8-Zeichens noch fehlen: Ein
    /// `BEL` dazwischen zerrisse das Zeichen (GitHub #12, Review).
    utf8_left: u8,
    /// Was die Statuszeile von der Ausgabe wissen muss (GitHub #147).
    row: RowWatch,
}

impl StreamState {
    /// Ein Terminal ohne Protokoll auf dem gewöhnlichen Schirm. `kitty` ist
    /// der Schalter, den der Leser der Tastatur liest.
    pub fn new(kitty: Arc<AtomicBool>) -> Self {
        kitty.store(false, Ordering::SeqCst);
        Self {
            parse: Parse::Ground,
            params: Vec::new(),
            alt: false,
            stacks: [Vec::new(), Vec::new()],
            base: [0, 0],
            kitty,
            paste: false,
            cursor_hidden: false,
            utf8_left: 0,
            row: RowWatch {
                region: (1, 0),
                disturbance: Disturbance::default(),
                saved: false,
                rows: 0,
            },
        }
    }

    /// Sieht die Bytes, die gerade an das Terminal gegangen sind.
    pub fn observe(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.byte(byte);
        }
    }

    /// Ob der Agent das kitty-Tastaturprotokoll eingeschaltet hat. Im
    /// Anschluss liest der Leser der Tastatur denselben Schalter direkt.
    #[cfg(test)]
    pub fn kitty(&self) -> bool {
        self.kitty.load(Ordering::SeqCst)
    }

    /// Ob der Agent auf dem Alternativschirm zeichnet.
    pub const fn alt_screen(&self) -> bool {
        self.alt
    }

    /// Ob der Agent eingefügten Text geklammert haben will
    /// (`CSI ? 2004 h`). Die Einstellungen im Terminal der Sitzung schalten
    /// das Klammern für sich ein und stellen danach diesen Stand wieder her
    /// (GitHub #11).
    pub const fn bracketed_paste(&self) -> bool {
        self.paste
    }

    /// Ob der Agent den Cursor versteckt hat (`CSI ? 25 l`).
    pub const fn cursor_hidden(&self) -> bool {
        self.cursor_hidden
    }

    /// Was beim Verlassen vor dem gewöhnlichen Schirm geschrieben wird: die
    /// Flags des Protokolls, die der Agent auf dem Alternativschirm stehen
    /// ließ, herunternehmen. Danach folgt der Wechsel auf den gewöhnlichen
    /// Schirm und [`StreamState::leave_after`].
    ///
    /// Sonst bliebe die Shell des Menschen nach dem Abhängen in einem
    /// Terminal, das jede Taste mit `Ctrl` als Folge schickt. Eingeschaltet
    /// wird hier nichts.
    pub fn leave_before(&self) -> Vec<u8> {
        if self.alt {
            self.take_back(1)
        } else {
            Vec::new()
        }
    }

    /// Was nach dem Wechsel auf den gewöhnlichen Schirm geschrieben wird:
    /// dessen Flags herunternehmen.
    pub fn leave_after(&self) -> Vec<u8> {
        self.take_back(0)
    }

    /// Die Flags eines Schirms zurücknehmen: so viele Einträge herunter, wie
    /// der Agent auflegte, und Flags unter dem leeren Stapel auf null.
    fn take_back(&self, screen: usize) -> Vec<u8> {
        let mut bytes = pops(self.stacks[screen].len());
        if self.base[screen] != 0 {
            bytes.extend_from_slice(b"\x1b[=0;1u");
        }
        bytes
    }

    /// Ob die Ausgabe gerade an einer Grenze zwischen zwei UTF-8-Zeichen
    /// steht, also kein Zeichen halb geschrieben ist. Ein Byte, das keine
    /// gültige Folge fortsetzt, beendet das Zeichen; so hängt die Grenze
    /// nie länger als drei Bytes.
    pub const fn on_char_boundary(&self) -> bool {
        self.utf8_left == 0
    }

    /// Ob die Ausgabe gerade ruht: kein UTF-8-Zeichen halb geschrieben und
    /// keine Folge offen. Nur dann darf etwas Eigenes dazwischen, die
    /// Statuszeile etwa (GitHub #147).
    pub fn at_rest(&self) -> bool {
        self.on_char_boundary() && self.parse == Parse::Ground
    }

    /// Der Rollbereich, den der Agent zuletzt gesetzt hat (oben, unten; unten
    /// 0 bis zum Ende des Schirms).
    pub const fn region(&self) -> (u32, u32) {
        self.row.region
    }

    /// Vergisst den Rollbereich des Agenten: nach einer Größenänderung, die
    /// ihn im Terminal ohnehin zurücksetzt.
    pub const fn forget_region(&mut self) {
        self.row.region = (1, 0);
    }

    /// Ob der Agent einen gesicherten Cursor offen hat.
    pub const fn cursor_saved(&self) -> bool {
        self.row.saved
    }

    /// Wie viele Zeilen der Agent hat (0: unbekannt).
    pub const fn set_rows(&mut self, rows: u32) {
        self.row.rows = rows;
    }

    /// Was seit dem letzten Abholen die Statuszeile getroffen haben kann;
    /// danach nichts, bis wieder etwas kommt.
    pub const fn take_disturbance(&mut self) -> Disturbance {
        let taken = self.row.disturbance;
        self.row.disturbance = Disturbance {
            region: false,
            row: false,
        };
        taken
    }

    /// Zählt die fehlenden Folgebytes des laufenden UTF-8-Zeichens.
    const fn utf8(&mut self, byte: u8) {
        self.utf8_left = match byte {
            0x80..=0xbf => self.utf8_left.saturating_sub(1),
            0xc0..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf7 => 3,
            _ => 0,
        };
    }

    /// Ein Byte.
    fn byte(&mut self, byte: u8) {
        self.utf8(byte);
        self.parse = match (self.parse, byte) {
            // `BEL` oder `ST` (`ESC \`) beenden die Zeichenkette.
            (Parse::Text, BEL) | (Parse::TextEscape, b'\\') => Parse::Ground,
            (Parse::Text | Parse::TextEscape, ESC) => Parse::TextEscape,
            (Parse::Text | Parse::TextEscape, _) => Parse::Text,
            (_, ESC) => Parse::Escape,
            (Parse::Escape, b'[') => {
                self.params.clear();
                Parse::Csi
            }
            (Parse::Escape, b']' | b'P' | b'X' | b'^' | b'_') => Parse::Text,
            // `ESC c`: Das Terminal setzt alles zurück, auch den Rollbereich,
            // löscht den Schirm und steht danach auf dem gewöhnlichen.
            (Parse::Escape, b'c') => {
                self.alt = false;
                self.row.region = (1, 0);
                self.row.saved = false;
                self.disturb(true);
                Parse::Ground
            }
            // `ESC 7` sichert den Cursor, `ESC 8` holt ihn zurück.
            (Parse::Escape, b'7') => {
                self.row.saved = true;
                Parse::Ground
            }
            (Parse::Escape, b'8') => {
                self.row.saved = false;
                Parse::Ground
            }
            (Parse::Escape, b'#') => Parse::EscHash,
            // `ESC # 8` füllt den ganzen Schirm mit `E`.
            (Parse::EscHash, b'8') => {
                self.disturb(false);
                Parse::Ground
            }
            (Parse::Csi, 0x20..=0x3f) => {
                self.params.push(byte);
                if self.params.len() > MAX_PARAMS {
                    self.params.clear();
                    Parse::CsiIgnore
                } else {
                    Parse::Csi
                }
            }
            (Parse::CsiIgnore, 0x20..=0x3f) => Parse::CsiIgnore,
            // Nicht auszuwerten, aber ein Rollbereich bleibt ein Rollbereich:
            // im Zweifel einer bis zum Ende des Schirms.
            (Parse::CsiIgnore, 0x40..=0x7e) => {
                match byte {
                    b'r' => {
                        self.row.region = (1, 0);
                        self.disturb(true);
                    }
                    b'J' | b'H' | b'f' | b'd' => self.disturb(false),
                    _ => {}
                }
                Parse::Ground
            }
            (Parse::Csi, 0x40..=0x7e) => {
                let params = std::mem::take(&mut self.params);
                self.csi(&params, byte);
                Parse::Ground
            }
            _ => Parse::Ground,
        };
    }

    /// Merkt sich, was die Statuszeile getroffen haben kann.
    const fn disturb(&mut self, region: bool) {
        self.row.disturbance.row = true;
        if region {
            self.row.disturbance.region = true;
        }
    }

    /// Eine Folge, die die Statuszeile treffen kann: ein Rollbereich
    /// (`CSI Oben ; Unten r`, ohne Zahlen der ganze Schirm) oder ein Löschen
    /// des Schirms (`CSI J` in jeder Form). `CSI ? … r` ist eine andere Folge
    /// (Modi wiederherstellen) und zählt nicht.
    fn screen_csi(&mut self, params: &[u8], last: u8) {
        let private = params
            .first()
            .is_some_and(|first| matches!(first, b'?' | b'<' | b'=' | b'>'));
        match last {
            b'r' if !private => {
                let mut fields = params.split(|byte| *byte == b';');
                let top = fields.next().and_then(number).unwrap_or(1).max(1);
                let bottom = fields.next().and_then(number).unwrap_or(0);
                self.row.region = (top, bottom);
                self.disturb(true);
            }
            b'J' => self.disturb(false),
            // DECSTR (`CSI ! p`): weicher Neustart, Rollbereich zurück.
            b'p' if params == b"!" => {
                self.row.region = (1, 0);
                self.disturb(true);
            }
            // SCOSC und SCORC ohne Parameter: Cursor sichern und zurück.
            b's' if params.is_empty() => self.row.saved = true,
            b'u' if params.is_empty() => self.row.saved = false,
            // Eine Position unter der letzten Zeile des Agenten: Dort liegt
            // die Statuszeile. Seine eigene letzte Zeile zählt nicht.
            b'H' | b'f' | b'd' if !private => {
                let row = params
                    .split(|byte| *byte == b';')
                    .next()
                    .and_then(number)
                    .unwrap_or(1);
                if self.row.rows > 0 && row > self.row.rows {
                    self.disturb(false);
                }
            }
            _ => {}
        }
    }

    /// Eine vollständige CSI-Folge.
    fn csi(&mut self, params: &[u8], last: u8) {
        self.screen_csi(params, last);
        match (params.first(), last) {
            (Some(b'>'), b'u') => {
                let flags = number(&params[1..]).unwrap_or(0);
                let stack = self.stack();
                if stack.len() >= MAX_STACK {
                    stack.remove(0);
                }
                stack.push(flags);
            }
            (Some(b'<'), b'u') => {
                let count = number(&params[1..]).unwrap_or(1).max(1);
                let stack = self.stack();
                let keep = stack
                    .len()
                    .saturating_sub(usize::try_from(count).unwrap_or(usize::MAX));
                stack.truncate(keep);
            }
            (Some(b'='), b'u') => {
                let mut fields = params[1..].split(|byte| *byte == b';');
                let flags = fields.next().and_then(number).unwrap_or(0);
                let mode = fields.next().and_then(number).unwrap_or(1);
                let screen = usize::from(self.alt);
                let top = match self.stacks[screen].last_mut() {
                    Some(top) => top,
                    None => &mut self.base[screen],
                };
                *top = match mode {
                    2 => *top | flags,
                    3 => *top & !flags,
                    _ => flags,
                };
            }
            (Some(b'?'), b'h' | b'l') => {
                let on = last == b'h';
                for mode in params[1..].split(|byte| *byte == b';').filter_map(number) {
                    match mode {
                        47 | 1047 | 1049 => {
                            self.alt = on;
                            if mode == 1049 {
                                self.row.saved = false;
                            }
                            self.disturb(true);
                        }
                        2004 => self.paste = on,
                        25 => self.cursor_hidden = !on,
                        _ => {}
                    }
                }
            }
            _ => return,
        }
        let screen = usize::from(self.alt);
        let flags = self.stacks[screen]
            .last()
            .copied()
            .unwrap_or(self.base[screen]);
        let on = flags & DISAMBIGUATING != 0;
        self.kitty.store(on, Ordering::SeqCst);
    }

    /// Der Stapel des Schirms, der gerade gilt.
    fn stack(&mut self) -> &mut Vec<u32> {
        &mut self.stacks[usize::from(self.alt)]
    }
}

/// Eine Zahl aus Ziffern; `None` für leer oder anderes.
fn number(digits: &[u8]) -> Option<u32> {
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// `CSI < n u` für `n` Einträge, oder nichts.
fn pops(count: usize) -> Vec<u8> {
    if count == 0 {
        Vec::new()
    } else {
        format!("\x1b[<{count}u").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use super::StreamState;

    fn state() -> StreamState {
        StreamState::new(Arc::new(AtomicBool::new(true)))
    }

    /// Einschalten, abschalten, über eine Lesegrenze, und Flags ohne
    /// eindeutige Tasten zählen nicht.
    #[test]
    fn the_kitty_protocol_follows_push_and_pop() {
        let mut stream = state();
        assert!(!stream.kitty(), "off at the start");
        stream.observe(b"text\x1b[>1u");
        assert!(stream.kitty());
        stream.observe(b"\x1b[<u");
        assert!(!stream.kitty());
        stream.observe(b"\x1b[>");
        stream.observe(b"3u");
        assert!(stream.kitty(), "split across two messages");
        stream.observe(b"\x1b[>2u");
        assert!(!stream.kitty(), "flag 2 alone does not disambiguate");
        stream.observe(b"\x1b[<1u");
        assert!(stream.kitty(), "the pushed 3 is on top again");
        stream.observe(b"\x1b[=0;1u");
        assert!(!stream.kitty(), "set to nothing");
        stream.observe(b"\x1b[=8;2u");
        assert!(stream.kitty(), "set by bits");
    }

    /// Eine Folge in einer OSC-Zeichenkette zählt nicht, und der Alternativ-
    /// schirm hat seinen eigenen Stapel.
    #[test]
    fn strings_and_screens_are_kept_apart() {
        let mut stream = state();
        stream.observe(b"\x1b]11;rgb:00/00/00\x07");
        assert!(!stream.kitty());
        stream.observe(b"\x1b[>1u");
        stream.observe(b"\x1b[?1049h");
        assert!(stream.alt_screen());
        assert!(!stream.kitty(), "the alternate screen has its own stack");
        stream.observe(b"\x1b[>1u\x1b[>1u");
        assert_eq!(stream.leave_before(), b"\x1b[<2u");
        stream.observe(b"\x1b[?1049l");
        assert!(!stream.alt_screen());
        assert!(stream.kitty(), "back on the main screen");
        assert!(stream.leave_before().is_empty());
        assert_eq!(stream.leave_after(), b"\x1b[<1u");
    }

    /// Klammern für eingefügten Text und der versteckte Cursor folgen der
    /// Ausgabe, auch mehrere Modi in einer Folge (GitHub #11).
    #[test]
    fn paste_brackets_and_the_cursor_follow_the_output() {
        let mut stream = state();
        assert!(!stream.bracketed_paste() && !stream.cursor_hidden());
        stream.observe(b"\x1b[?2004;25l\x1b[?2004h");
        assert!(stream.bracketed_paste());
        assert!(stream.cursor_hidden());
        stream.observe(b"\x1b[?25h\x1b[?2004l");
        assert!(!stream.bracketed_paste() && !stream.cursor_hidden());
    }

    /// Was die Statuszeile trifft (GitHub #147): ein Rollbereich, `ESC c`,
    /// der Wechsel des Schirms und jedes Löschen des Schirms; `CSI ? … r`
    /// und gewöhnlicher Text nicht. Die Ruhe der Ausgabe kennt halbe Zeichen
    /// und offene Folgen.
    #[test]
    fn screen_resets_disturb_the_row_and_plain_text_does_not() {
        use super::Disturbance;

        let region = Disturbance {
            region: true,
            row: true,
        };
        let row = Disturbance {
            region: false,
            row: true,
        };
        let mut stream = state();
        for (bytes, expected) in [
            (&b"\x1b[r"[..], region),
            (b"\x1b[3;20r", region),
            (b"\x1b[?1049h", region),
            (b"\x1b[?1049l", region),
            (b"\x1bc", region),
            (b"\x1b[2J", row),
            (b"\x1b[J", row),
            (b"hello \x1b[31mred\x1b[0m", Disturbance::default()),
            (b"\x1b[?1001r", Disturbance::default()),
            (b"\x1b]0;r\x07", Disturbance::default()),
            (b"\x1b[!p", region),
            (b"\x1b#8", row),
        ] {
            stream.observe(bytes);
            assert_eq!(
                stream.take_disturbance(),
                expected,
                "{:?}",
                String::from_utf8_lossy(bytes)
            );
        }
        stream.observe(b"\x1b[3;20r");
        assert_eq!(stream.region(), (3, 20));
        stream.observe(b"\x1bc");
        assert_eq!(stream.region(), (1, 0));
        assert!(stream.at_rest());
        stream.observe(b"\xc3");
        assert!(!stream.at_rest(), "half a character");
        stream.observe(b"\xa4\x1b[3");
        assert!(!stream.at_rest(), "an open sequence");
        stream.observe(b"1m");
        assert!(stream.at_rest());

        // Eine CSI-Folge über 64 Parameterbytes wird bis zum Ende verschluckt;
        // endet sie auf `r`, gilt sie als Rollbereich bis zum Ende.
        stream.observe(b"\x1b[3;20r");
        let _ = stream.take_disturbance();
        let mut long = b"\x1b[".to_vec();
        long.extend(std::iter::repeat_n(b'1', 80));
        stream.observe(&long);
        assert!(!stream.at_rest(), "still inside the long sequence");
        stream.observe(b"r");
        assert!(stream.at_rest());
        assert_eq!(stream.take_disturbance(), region);
        assert_eq!(stream.region(), (1, 0));
        stream.observe(&long);
        stream.observe(b"mtext");
        assert_eq!(stream.take_disturbance(), Disturbance::default());
    }

    /// Ein gesicherter Cursor ist offen bis zu `ESC 8`, `CSI u`, einem
    /// Wechsel über `1049` oder `ESC c`; `CSI s` mit Parametern sichert
    /// nichts, `CSI < u` (kitty) holt nichts zurück.
    #[test]
    fn an_open_cursor_save_is_tracked() {
        let mut stream = state();
        assert!(!stream.cursor_saved());
        for (open, close) in [
            (&b"\x1b7"[..], &b"\x1b8"[..]),
            (b"\x1b[s", b"\x1b[u"),
            (b"\x1b7", b"\x1b[?1049h"),
            (b"\x1b7", b"\x1bc"),
        ] {
            stream.observe(open);
            assert!(stream.cursor_saved(), "{:?}", String::from_utf8_lossy(open));
            stream.observe(b"\x1b[<u");
            assert!(stream.cursor_saved(), "a kitty pop restores nothing");
            stream.observe(close);
            assert!(
                !stream.cursor_saved(),
                "{:?}",
                String::from_utf8_lossy(close)
            );
        }
        stream.observe(b"\x1b[?1049l\x1b[1;20s");
        assert!(!stream.cursor_saved(), "margins, not a save");
    }

    /// `CSI = … u` auf einem leeren Stapel legt keinen Eintrag an: Das
    /// Verlassen nimmt nichts herunter, setzt die Flags aber auf null.
    /// Mutationsbeweis: ein künstlicher Eintrag macht ihn rot.
    #[test]
    fn setting_flags_on_an_empty_stack_pushes_nothing() {
        let mut stream = state();
        stream.observe(b"\x1b[=1;1u");
        assert!(stream.kitty());
        assert_eq!(stream.leave_after(), b"\x1b[=0;1u");
        stream.observe(b"\x1b[>1u");
        assert_eq!(stream.leave_after(), b"\x1b[<1u\x1b[=0;1u");
    }
}
