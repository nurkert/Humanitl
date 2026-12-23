//! Die Antwort, die ein geblockter Client bekommt.
//!
//! Der Wortlaut ist verbindlich (`backlog/CONVENTIONS.md` 3.5) und Teil der
//! Absprache mit dem Agenten in der Sandbox: `Blocked by Humanitl.` heißt
//! endgültig, nicht wiederholen (`docs/ARCHITECTURE.md` 8). Die Notiz des
//! Nutzers geht in denselben Body und in den Header [`NOTE_HEADER`]; deshalb
//! wird sie hier gesäubert und nicht dort, wo jemand es vergessen könnte.
//!
//! Zwei Formen der Notiz (HUM-072): der Body trägt den gesäuberten Text samt
//! Nicht-ASCII, der Header nur die sichtbaren ASCII-Zeichen daraus
//! ([`BlockResponse::header_note`]), weil ein Feldwert nach RFC 9110 nichts
//! anderes tragen darf.

use crate::flow::{BlockReason, UpstreamError};
use crate::host::HostName;
use crate::ids::FlowId;

/// So viele Zeichen einer Notiz gehen höchstens hinaus.
pub const NOTE_MAX_CHARS: usize = 500;

/// So viele Zeichen trägt der Grund eines Befunds höchstens
/// ([`sanitize_reason`]). Mehr als eine Notiz, weil ein Grund mehrere Orte
/// und ihre Folgen nennen kann, in der Reihenfolge, in der sie zu ändern sind
/// (GitHub #321); ein Satz, der mitten darin endet, hilft niemandem.
pub const REASON_MAX_CHARS: usize = 1000;

/// Header, in dem die Notiz zusätzlich steht.
pub const NOTE_HEADER: &str = "x-humanitl-note";

/// `Content-Type` der Block-Antwort.
pub const CONTENT_TYPE: &str = "text/plain; charset=utf-8";

/// Erste Zeile jeder Block-Antwort.
pub const BANNER: &str = "Blocked by Humanitl.";

/// Erste Zeile der `502`, wenn der Weg über den Entscheidungs-Proxy ohne
/// Antwort endete ([`UpstreamError::ProxyClosed`], HUM-555).
///
/// Nicht [`BANNER`]: Humanitl hat nicht entschieden, und der Agent soll es
/// ihm nicht zuschreiben. Die Zeile nennt beide, die geschlossen haben
/// können, weil Humanitl sie nicht immer unterscheidet: Ein abfangender
/// Proxy (Burp Suite, mitmproxy) schließt selbst, durch einen Tunnel ohne
/// Abfangen schließt womöglich das Ziel. Die Zeilen darunter haben dieselbe
/// Form wie in jeder anderen Antwort.
pub const PROXY_CLOSED_BANNER: &str =
    "Closed without an answer by the decision proxy or the target behind it.";

/// Was der Proxy dem Client schickt, wenn die Anfrage nicht hinausgeht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockResponse {
    /// Der HTTP-Status.
    pub status: u16,
    /// Der Body, `text/plain`.
    pub body: String,
    /// Die gesäuberte Notiz, so wie sie in der `note:`-Zeile des Bodys steht,
    /// falls eine übrig blieb. Für den Header siehe
    /// [`BlockResponse::header_note`].
    pub note: Option<String>,
}

impl BlockResponse {
    /// Der Wert für [`NOTE_HEADER`]: die Notiz auf sichtbare ASCII-Zeichen
    /// beschränkt, siehe [`note_header_value`]. `None`, wenn davon nichts
    /// übrig bleibt; der Body trägt die Notiz dann trotzdem.
    #[must_use]
    pub fn header_note(&self) -> Option<String> {
        self.note
            .as_deref()
            .map(note_header_value)
            .filter(|value| !value.is_empty())
    }
}

/// Säubert eine Notiz für Body und Header.
///
/// Nach HUM-072: `CR` und `LF` (und die Unicode-Zeilentrenner) werden zu
/// Leerzeichen, andere Steuerzeichen fallen weg, Tab bleibt. Mehrfache
/// Leerzeichen fallen zusammen, Ränder werden abgeschnitten, und es bleiben
/// höchstens [`NOTE_MAX_CHARS`] Zeichen übrig. Damit kann eine Notiz weder
/// eine zweite Header-Zeile öffnen noch die Struktur des Bodys nachahmen.
///
/// Zusätzlich fallen unsichtbare Zeichen weg: Zero-Width-Zeichen und die
/// Bidi-Steuerzeichen. Sie sind keine Steuerzeichen im Sinne von
/// `char::is_control`, könnten aber im Terminal des Agenten einen anderen Text
/// vortäuschen als den, den der Nutzer geschrieben hat.
///
/// Und es bleiben höchstens [`MAX_COMBINING_MARKS`] kombinierende Zeichen je
/// Basiszeichen stehen. Sechzig gestapelte Akzente auf einem Buchstaben sind
/// keine Schrift mehr, sondern ein Strich, der über alles läuft, was daneben
/// steht — im Terminal des Agenten wie in der Karte, mit der ein Mensch über
/// eine Bitte entscheidet (HUM-073). Zwei genügen jeder Rechtschreibung, die
/// diese Blöcke benutzt.
///
/// Nicht-ASCII bleibt erhalten; für den Header kürzt [`note_header_value`]
/// weiter.
#[must_use]
pub fn sanitize_note(note: &str) -> String {
    let cleaned = sanitize_text(note);
    let capped: String = cleaned.chars().take(NOTE_MAX_CHARS).collect();
    capped.trim_end().to_owned()
}

/// Säubert den Grund eines Befunds wie eine Notiz ([`sanitize_note`]), mit
/// höchstens [`REASON_MAX_CHARS`] Zeichen.
#[must_use]
pub fn sanitize_reason(why: &str) -> String {
    let capped: String = sanitize_text(why).chars().take(REASON_MAX_CHARS).collect();
    capped.trim_end().to_owned()
}

/// Säubert einen Text wie [`sanitize_note`], aber ohne ihn zu kürzen.
///
/// Für Aufrufer, die selbst kürzen und dabei das Ende behalten wollen, etwa
/// das Ende der Ausgabe eines Laufs (GitHub #188): Wer erst kürzt und dann
/// säubert, schneidet womöglich mitten durch etwas, das erst die Säuberung
/// wieder zusammenfügt. Die Länge begrenzt der Aufrufer.
#[must_use]
pub fn sanitize_text(note: &str) -> String {
    let mut out = String::new();
    let mut last_was_space = false;
    let mut marks = 0_usize;
    for raw in note.chars() {
        let ch = match raw {
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => ' ',
            '\t' => '\t',
            ch if ch.is_control() || is_invisible(ch) => continue,
            ch if ch.is_whitespace() => ' ',
            ch => ch,
        };
        if is_combining(ch) {
            marks += 1;
            if marks > MAX_COMBINING_MARKS {
                continue;
            }
        } else {
            marks = 0;
        }
        if ch == ' ' {
            if last_was_space {
                continue;
            }
            last_was_space = true;
        } else {
            last_was_space = false;
        }
        out.push(ch);
    }
    out.trim().to_owned()
}

/// Beschränkt eine gesäuberte Notiz auf das, was ein Header-Wert tragen darf.
///
/// RFC 9110 §5.5 erlaubt in einem Feldwert sichtbare ASCII-Zeichen sowie
/// Leerzeichen und Tab dazwischen; alles andere fällt weg, Nicht-ASCII bleibt
/// nur im Body (HUM-072). Ränder werden abgeschnitten, weil ein Feldwert
/// weder mit Leerraum beginnt noch endet.
///
/// Erwartet die Ausgabe von [`sanitize_note`]; auf rohem Text lässt die
/// Funktion Steuerzeichen unter `0x20` zwar ebenfalls weg, kürzt aber nicht.
#[must_use]
pub fn note_header_value(note: &str) -> String {
    let ascii: String = note
        .chars()
        .filter(|ch| matches!(ch, ' ' | '\t' | '!'..='~'))
        .collect();
    ascii.trim().to_owned()
}

/// So viele kombinierende Zeichen dürfen auf einem Basiszeichen stehen.
///
/// Zwei, weil jede Rechtschreibung, die die reinen Kombinationsblöcke benutzt,
/// mit zweien auskommt (ein Vietnamesisches `ế` ist in NFD ein `e` plus zwei
/// Marken). Alles darüber ist keine Schrift, sondern ein Stapel.
pub const MAX_COMBINING_MARKS: usize = 2;

/// Wahr für ein Zeichen aus den reinen Kombinationsblöcken.
///
/// **Das ist keine vollständige Prüfung der Unicode-Eigenschaft `Mn`.** Sie
/// wäre eine Tabelle über Hunderte von Bereichen, und die von Hand zu pflegen
/// ist gefährlicher, als sie wegzulassen; eine Bibliothek dafür brauchte einen
/// neuen Eintrag in `daemon/Cargo.toml`. Abgedeckt sind die Blöcke, die nur
/// aus Kombinationszeichen bestehen und die jeder Stapel-Generator benutzt:
/// die vier `Combining Diacritical Marks`-Blöcke, die kombinierenden
/// kyrillischen Zeichen und die `Combining Half Marks`.
///
/// Weil die Prüfung unvollständig ist, verlässt sich die Oberfläche nicht auf
/// sie: Die Karte in `app/lib/features/intercept/widgets/agent_ask_card.dart`
/// begrenzt die Zeilen und beschneidet ihren Rahmen, und das gilt für jedes
/// Zeichen, gleich aus welchem Block.
fn is_combining(ch: char) -> bool {
    matches!(ch,
        '\u{0300}'..='\u{036f}'
            | '\u{0483}'..='\u{0489}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20f0}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

/// Unsichtbare Zeichen, die eine Notiz anders aussehen lassen, als sie ist.
fn is_invisible(ch: char) -> bool {
    matches!(ch,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{061c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// Baut die Antwort auf einen Block.
///
/// `note` ist der rohe Text des Nutzers; er wird mit [`sanitize_note`]
/// gesäubert und weggelassen, wenn davon nichts übrig bleibt.
#[must_use]
pub fn block_response(
    reason: BlockReason,
    flow: FlowId,
    host: &HostName,
    note: Option<&str>,
) -> BlockResponse {
    let note = note.map(sanitize_note).filter(|text| !text.is_empty());
    BlockResponse {
        status: reason.http_status(),
        body: body(reason.as_str(), flow, host, note.as_deref()),
        note,
    }
}

/// Baut die Antwort auf einen gescheiterten Upstream: immer `502`, die
/// `reason:`-Zeile trägt [`UpstreamError::reason`] mit Präfix `upstream_`.
///
/// Die erste Zeile ist [`BANNER`], außer bei
/// [`UpstreamError::ProxyClosed`]: Dort endete der Weg über den
/// Entscheidungs-Proxy ohne Antwort, und die Zeile nennt den Proxy oder das
/// Ziel dahinter statt Humanitl ([`PROXY_CLOSED_BANNER`], HUM-555).
#[must_use]
pub fn failed_response(error: UpstreamError, flow: FlowId, host: &HostName) -> BlockResponse {
    let banner = match error {
        UpstreamError::ProxyClosed => PROXY_CLOSED_BANNER,
        UpstreamError::Dns
        | UpstreamError::Connect
        | UpstreamError::Tls
        | UpstreamError::PrivateAddress(_)
        | UpstreamError::Timeout => BANNER,
    };
    BlockResponse {
        status: error.http_status(),
        body: body_with(banner, error.reason(), flow, host, None),
        note: None,
    }
}

/// Der Body in seiner verbindlichen Form, mit [`BANNER`].
fn body(reason: &str, flow: FlowId, host: &HostName, note: Option<&str>) -> String {
    body_with(BANNER, reason, flow, host, note)
}

/// Der Body mit der ersten Zeile `banner`.
fn body_with(
    banner: &str,
    reason: &str,
    flow: FlowId,
    host: &HostName,
    note: Option<&str>,
) -> String {
    let mut out = format!("{banner}\nreason: {reason}\nflow: {flow}\nhost: {host}\n");
    if let Some(note) = note {
        out.push_str("note: ");
        out.push_str(note);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{
        MAX_COMBINING_MARKS, NOTE_MAX_CHARS, REASON_MAX_CHARS, block_response, failed_response,
        note_header_value, sanitize_note, sanitize_reason, sanitize_text,
    };
    use crate::flow::{BlockReason, UpstreamError};
    use crate::host::HostName;
    use crate::ids::{FlowId, RuleId};

    fn host() -> HostName {
        HostName::Dns("api.github.com".to_owned())
    }

    #[test]
    fn body_has_the_agreed_shape() {
        let flow = FlowId::new();
        let response = block_response(BlockReason::User, flow, &host(), None);
        assert_eq!(response.status, 403);
        assert_eq!(
            response.body,
            format!("Blocked by Humanitl.\nreason: user\nflow: {flow}\nhost: api.github.com\n")
        );
        assert_eq!(response.note, None);
        assert_eq!(response.header_note(), None);
    }

    #[test]
    fn a_failed_upstream_reads_as_upstream_in_the_reason_line() {
        let flow = FlowId::new();
        let response = failed_response(UpstreamError::Dns, flow, &host());
        assert_eq!(response.status, 502);
        assert_eq!(
            response.body,
            format!(
                "Blocked by Humanitl.\nreason: upstream_dns\nflow: {flow}\nhost: api.github.com\n"
            )
        );
        let timed_out = failed_response(UpstreamError::Timeout, flow, &host());
        assert!(timed_out.body.contains("reason: upstream_timeout\n"));
        let policy = block_response(BlockReason::Timeout, flow, &host(), None);
        assert!(policy.body.contains("reason: timeout\n"));
    }

    /// Schloss der Entscheidungs-Proxy dahinter, nennt die erste Zeile ihn
    /// und nicht Humanitl (HUM-555); der Rest hat die gewohnte Form.
    #[test]
    fn a_closed_decision_proxy_is_named_instead_of_humanitl() {
        let flow = FlowId::new();
        let response = failed_response(UpstreamError::ProxyClosed, flow, &host());
        assert_eq!(response.status, 502);
        assert_eq!(
            response.body,
            format!(
                "Closed without an answer by the decision proxy or the target behind it.\nreason: upstream_proxy_closed\n\
                 flow: {flow}\nhost: api.github.com\n"
            )
        );
        assert!(!response.body.contains("Blocked by Humanitl."));
    }

    #[test]
    fn note_is_a_single_extra_line() {
        let flow = FlowId::new();
        let response = block_response(
            BlockReason::Rule(RuleId::new()),
            flow,
            &host(),
            Some("Nutze PyPI statt GitHub"),
        );
        assert_eq!(response.body.lines().count(), 5);
        assert!(response.body.ends_with("note: Nutze PyPI statt GitHub\n"));
        assert_eq!(response.note.as_deref(), Some("Nutze PyPI statt GitHub"));
        assert_eq!(
            response.header_note().as_deref(),
            Some("Nutze PyPI statt GitHub")
        );
    }

    #[test]
    fn a_note_cannot_inject_a_header_or_a_line() {
        let flow = FlowId::new();
        let evil = "ok\r\nX-Evil: 1\nSet-Cookie: a=b\u{2028}reason: allow\u{0000}";
        let response = block_response(BlockReason::User, flow, &host(), Some(evil));
        let note = response.note.clone().unwrap_or_default();
        assert!(!note.contains('\r'));
        assert!(!note.contains('\n'));
        assert!(!note.chars().any(char::is_control));
        assert_eq!(note, "ok X-Evil: 1 Set-Cookie: a=b reason: allow");
        assert_eq!(response.header_note(), Some(note));
        assert_eq!(response.body.lines().count(), 5);
        assert!(!response.body.contains('\r'));
        assert_eq!(
            response
                .body
                .lines()
                .filter(|line| line.starts_with("reason:"))
                .count(),
            1,
            "a note must not open a second reason line"
        );
    }

    #[test]
    fn tab_stays_and_other_control_characters_vanish() {
        assert_eq!(sanitize_note("a\tb\u{0001}c\u{007f}d\u{0085}e"), "a\tbcde");
        assert_eq!(sanitize_note("a\u{000b}b"), "ab", "vertical tab is not tab");
    }

    #[test]
    fn note_is_capped_at_five_hundred_characters() {
        let long = "ä".repeat(2000);
        let sanitized = sanitize_note(&long);
        assert_eq!(sanitized.chars().count(), NOTE_MAX_CHARS);

        let spaced = format!("{} {}", "a".repeat(499), "b".repeat(100));
        let sanitized = sanitize_note(&spaced);
        assert_eq!(
            sanitized.chars().count(),
            499,
            "no trailing blank after the cut"
        );
        assert!(sanitized.ends_with('a'), "{sanitized}");
        assert!(sanitize_note(&"x".repeat(600)).chars().count() <= NOTE_MAX_CHARS);
    }

    /// GitHub #321: der Grund eines Befunds, gesäubert wie eine Notiz und
    /// länger.
    #[test]
    fn a_reason_is_cleaned_like_a_note_and_may_be_longer() {
        let long = format!("a\u{202e}b\u{0007} {}", "x".repeat(2 * REASON_MAX_CHARS));
        let reason = sanitize_reason(&long);
        assert_eq!(reason.chars().count(), REASON_MAX_CHARS);
        assert!(reason.starts_with(&sanitize_note(&long)), "{reason}");
    }

    /// GitHub #188: dieselbe Säuberung ohne die Kürzung, für Aufrufer, die
    /// das Ende behalten.
    #[test]
    fn sanitize_text_cleans_like_a_note_and_cuts_nothing() {
        let long = format!(
            " a\u{200b}b\r\n{}\u{0007}END ",
            "x".repeat(2 * NOTE_MAX_CHARS)
        );
        let cleaned = sanitize_text(&long);
        assert_eq!(cleaned.chars().count(), 3 + 2 * NOTE_MAX_CHARS + 3);
        assert!(cleaned.starts_with("ab x"), "{cleaned}");
        assert!(cleaned.ends_with("xEND"), "{cleaned}");
        assert_eq!(
            sanitize_note(&long),
            cleaned.chars().take(NOTE_MAX_CHARS).collect::<String>()
        );
    }

    #[test]
    fn a_note_cannot_hide_behind_invisible_characters() {
        let sneaky = "\u{202e}exe.gnp\u{200b} bitte\u{feff}";
        assert_eq!(sanitize_note(sneaky), "exe.gnp bitte");
        // Bidi-Marken und Default-Ignorable-Zeichen außerhalb der klassischen Bereiche
        // (ARABIC LETTER MARK, SOFT HYPHEN, COMBINING GRAPHEME JOINER, MONGOLIAN VOWEL
        // SEPARATOR, Sprach-Tags aus Ebene 14) fallen ebenfalls weg.
        let sneaky = "a\u{061c}b\u{00ad}c\u{034f}d\u{180e}e\u{e0041}f";
        assert_eq!(sanitize_note(sneaky), "abcdef");
    }

    #[test]
    fn a_stack_of_combining_marks_is_cut_down() {
        // Sechzig Akzente auf einem `a` laufen im Terminal und in der Karte
        // über alles, was darüber steht. Zwei bleiben, der Rest fällt weg; der
        // Text daneben bleibt unangetastet.
        let zalgo = format!("a{}b", "\u{0301}".repeat(60));
        let sanitized = sanitize_note(&zalgo);
        assert_eq!(sanitized, "a\u{0301}\u{0301}b");

        // Der Zähler beginnt bei jedem Basiszeichen von vorn.
        let two_each = "a\u{0301}\u{0300}b\u{0301}\u{0300}";
        assert_eq!(sanitize_note(two_each), two_each);

        // Eine übliche Schreibweise bleibt, wie sie ist: `ế` in NFD ist ein
        // `e` mit zwei Marken.
        assert_eq!(sanitize_note("e\u{0302}\u{0301}"), "e\u{0302}\u{0301}");

        // Marken ohne Basiszeichen werden genauso begrenzt.
        assert_eq!(
            sanitize_note(&"\u{20d0}".repeat(40)).chars().count(),
            MAX_COMBINING_MARKS
        );
    }

    #[test]
    fn a_note_of_only_control_characters_disappears() {
        let response = block_response(BlockReason::User, FlowId::new(), &host(), Some("\r\n\t "));
        assert_eq!(response.note, None);
        assert_eq!(response.header_note(), None);
        assert_eq!(response.body.lines().count(), 4);
    }

    #[test]
    fn non_ascii_stays_in_the_body_but_leaves_the_header() {
        let response = block_response(
            BlockReason::User,
            FlowId::new(),
            &host(),
            Some("Grüße — nutze PyPI"),
        );
        assert_eq!(response.note.as_deref(), Some("Grüße — nutze PyPI"));
        assert!(response.body.ends_with("note: Grüße — nutze PyPI\n"));

        let header = response.header_note().unwrap_or_default();
        assert!(
            header
                .chars()
                .all(|ch| matches!(ch, ' ' | '\t' | '!'..='~')),
            "{header:?} must be visible ascii"
        );
        assert_eq!(header, "Gre  nutze PyPI");

        let only_umlauts = block_response(BlockReason::User, FlowId::new(), &host(), Some("äöü"));
        assert_eq!(only_umlauts.note.as_deref(), Some("äöü"));
        assert_eq!(only_umlauts.header_note(), None);

        assert_eq!(note_header_value("  a\tb  "), "a\tb");
        assert_eq!(
            note_header_value("\u{0001}x").chars().count(),
            1,
            "raw control bytes fall out too"
        );
    }

    #[test]
    fn every_reason_maps_to_its_status() {
        let cases = [
            (BlockReason::User, 403),
            (BlockReason::Rule(RuleId::nil()), 403),
            (BlockReason::AuthorityMismatch, 403),
            (BlockReason::PrivateAddress, 403),
            (BlockReason::BodyCap, 413),
            (BlockReason::Timeout, 504),
            (BlockReason::HoldMemory, 503),
            (BlockReason::HoldMaxFlows, 503),
            (BlockReason::NoRoute, 502),
            (BlockReason::ClientTimeout, 408),
            (BlockReason::ClientAborted, 408),
        ];
        for (reason, status) in cases {
            let response = block_response(reason, FlowId::new(), &host(), None);
            assert_eq!(response.status, status, "{reason}");
        }
        assert_eq!(
            failed_response(UpstreamError::Dns, FlowId::new(), &host()).status,
            502
        );
    }
}
