//! Kopfzeilen, die Zugangsdaten tragen, maskiert nach ihrem Namen
//! (GitHub #312).
//!
//! [`SecretMasks`] kennt die Werte, die der Daemon selbst in den Verkehr gibt.
//! Meldet sich ein Agent mit einem eigenen Konto an, kennt der Daemon den Wert
//! nicht, wohl aber die Kopfzeile, in der er steht. Deshalb gilt hier der
//! Name: Der Wert jeder Kopfzeile aus [`CREDENTIAL_HEADERS`] wird zu
//! [`MASK`], gleich an welchen Host und in welcher Sitzung.
//!
//! [`SecretMasks::header_text`] ist die eine Stelle, durch die jede Kopfzeile
//! geht, die den Weg zum Ziel verlässt: in die Aufzeichnung und über IPC zur
//! Oberfläche und zur Kommandozeile, von dort in Export und Zwischenablage.
//! Was hinausgeht, gehalten und durchsucht wird, bleibt der echte Wert.
//!
//! Die Grenze: Zugangsdaten in einem Rumpf, in einer URL oder in einer
//! Kopfzeile mit einem anderen Namen erkennt der Name nicht. Dort sucht der
//! Scanner der Funde.

use std::borrow::Cow;

use crate::http::HeaderMap;
use crate::secret_mask::{MASK, SecretMasks};

/// Die Kopfzeilen, deren Wert immer maskiert wird, klein geschrieben.
///
/// Die ersten vier definiert HTTP. `x-api-key` schickt Claude Code mit
/// `ANTHROPIC_API_KEY`, `x-goog-api-key` die Antigravity CLI; Codex, pi und
/// `OpenCode` schicken `authorization`. Die übrigen gehören zu Providern und
/// Gateways, die `OpenCode` und pi ansprechen können (`api-key` Azure `OpenAI`,
/// `x-amz-security-token` Amazon Bedrock, `private-token` und `job-token`
/// `GitLab`, `cf-aig-authorization` und `cf-access-*` Cloudflare,
/// `x-vault-token` Vault, `x-registry-auth` Docker,
/// `ocp-apim-subscription-key` und `x-functions-key` Azure), oder sind
/// verbreitete Namen für ein Token. Ein Test in `humanitl-sandbox` hält die
/// Kopfzeile jedes Adapters (`AgentAdapter::key_header`) in dieser Liste; ein
/// neuer Name kommt also hierher.
pub const CREDENTIAL_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "x-goog-api-key",
    "api-key",
    "x-amz-security-token",
    "private-token",
    "job-token",
    "cf-aig-authorization",
    "cf-access-client-secret",
    "cf-access-jwt-assertion",
    "cf-access-token",
    "x-auth-token",
    "x-access-token",
    "x-csrf-token",
    "x-xsrf-token",
    "x-vault-token",
    "x-gitlab-token",
    "x-registry-auth",
    "ocp-apim-subscription-key",
    "x-functions-key",
    "x-forwarded-authorization",
];

/// Die Kopfzeilen, in denen ein signiertes Token oder mehrere Cookies stehen
/// können; dort ist erst ein Wert über [`LONG_SIGN_IN`] ungewöhnlich lang.
const SIGN_IN_HEADERS: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "x-forwarded-authorization",
    "cf-aig-authorization",
    "cookie",
    "set-cookie",
    "x-amz-security-token",
    "x-registry-auth",
    "x-auth-token",
    "x-access-token",
    "cf-access-jwt-assertion",
    "cf-access-token",
];

/// Ab so vielen Bytes ist ein Wert in [`SIGN_IN_HEADERS`] ungewöhnlich lang.
const LONG_SIGN_IN: u64 = 4_096;

/// Ab so vielen Bytes ist ein Schlüssel in jeder anderen Kopfzeile
/// ungewöhnlich lang.
const LONG_KEY: u64 = 512;

/// Die Anmeldeverfahren, deren Name vor dem Wert stehen bleibt, klein
/// geschrieben. Ein anderes erstes Wort könnte schon ein Teil des Geheimnisses
/// sein und wird mit maskiert.
const SCHEMES: &[&str] = &[
    "basic",
    "bearer",
    "digest",
    "token",
    "negotiate",
    "ntlm",
    "dpop",
    "apikey",
    "aws4-hmac-sha256",
];

/// Die Attribute eines `Set-Cookie`, die nichts Geheimes tragen (RFC 6265
/// Abschnitt 4.1, dazu `SameSite`, `Partitioned` und `Priority`).
const COOKIE_ATTRIBUTES: &[&str] = &[
    "expires",
    "max-age",
    "domain",
    "path",
    "secure",
    "httponly",
    "samesite",
    "partitioned",
    "priority",
];

/// Ob der Wert der Kopfzeile `name` immer maskiert wird, ohne Rücksicht auf
/// Groß- und Kleinschreibung.
#[must_use]
pub fn is_credential_header(name: &str) -> bool {
    CREDENTIAL_HEADERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// `value` der Kopfzeile `name`, falls sie Zugangsdaten trägt, mit [`MASK`]
/// an der Stelle jedes Geheimnisses; sonst unverändert.
///
/// Das Anmeldeverfahren bleibt lesbar (`Bearer ••••`), ein Cookie behält
/// seinen Namen (`sid=••••`), ein `Set-Cookie` dazu seine Attribute. Ein
/// zweiter Lauf ändert nichts mehr.
#[must_use]
pub fn mask_credential_header<'a>(name: &str, value: &'a str) -> Cow<'a, str> {
    if is_credential_header(name) {
        Cow::Owned(mask_value(name, value))
    } else {
        Cow::Borrowed(value)
    }
}

/// Der maskierte Wert einer Kopfzeile, die Zugangsdaten trägt.
fn mask_value(name: &str, value: &str) -> String {
    if value.trim().is_empty() {
        return value.to_owned();
    }
    if name.eq_ignore_ascii_case("cookie") {
        return mask_pairs(value, |_, _| false);
    }
    if name.eq_ignore_ascii_case("set-cookie") {
        return mask_pairs(value, |at, pair| at > 0 && is_plain_attribute(pair));
    }
    match value.trim_start().split_once(' ') {
        Some((scheme, _))
            if SCHEMES
                .iter()
                .any(|known| known.eq_ignore_ascii_case(scheme)) =>
        {
            format!("{scheme} {MASK}")
        }
        _ => MASK.to_owned(),
    }
}

/// Ein Paar je `;`: Der Name bleibt, der Wert wird [`MASK`], außer `keep`
/// lässt das ganze Paar stehen. Ein Paar ohne `=` hat keinen Namen und wird
/// ganz ersetzt, ebenso eines, das nach dem ersten `=` nichts als weitere
/// trägt: So endet ein Wert in Base64, und der stünde sonst als Name da.
fn mask_pairs(value: &str, keep: impl Fn(usize, &str) -> bool) -> String {
    let pairs: Vec<Cow<'_, str>> = value
        .split(';')
        .map(str::trim)
        .enumerate()
        .map(|(at, pair)| {
            if pair.is_empty() || keep(at, pair) {
                Cow::Borrowed(pair)
            } else {
                Cow::Owned(match pair.split_once('=') {
                    Some((name, value)) if value.contains(|c| c != '=') => format!("{name}={MASK}"),
                    _ => MASK.to_owned(),
                })
            }
        })
        .collect();
    let mut out = pairs.join("; ");
    out.truncate(out.trim_end().len());
    out
}

/// Ein bekanntes Attribut eines `Set-Cookie`. Ein `=` oder ein Komma im Wert
/// spricht für ein zweites Cookie, das jemand angehängt hat; nur das Datum in
/// `Expires` trägt selbst ein Komma, und nur eines.
fn is_plain_attribute(pair: &str) -> bool {
    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
    let commas = usize::from(name.trim().eq_ignore_ascii_case("expires"));
    !value.contains('=')
        && value.matches(',').count() <= commas
        && COOKIE_ATTRIBUTES
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name.trim()))
}

/// Eine Kopfzeile, wie sie den Hintergrunddienst verlassen darf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownHeader {
    /// Der Name.
    pub name: String,
    /// Der Wert, maskiert.
    pub value: String,
    /// Wie viele Bytes [`MASK`] in `value` verbirgt; 0, wenn nichts verborgen
    /// oder die Länge nicht bekannt ist.
    pub hidden: u64,
}

impl ShownHeader {
    /// `value` von `name`, gezeigt als `shown`.
    #[must_use]
    pub fn new(name: &str, value: &[u8], shown: String) -> Self {
        let hidden = if shown.as_bytes() == value || !shown.contains(MASK) {
            0
        } else {
            let length = value.len() + added_blanks(name, value);
            u64::try_from(length.saturating_sub(visible(&shown)).max(1)).unwrap_or(u64::MAX)
        };
        Self {
            name: name.to_owned(),
            value: shown,
            hidden,
        }
    }

    /// Ob der verborgene Wert länger ist, als Zugangsdaten in dieser
    /// Kopfzeile es üblicherweise sind.
    ///
    /// Was verborgen ist, kann niemand lesen, bevor er entscheidet. Ein Agent
    /// könnte dort etwas anderes hinausschicken als Zugangsdaten, und die
    /// Länge ist das Einzige, woran man es sieht.
    #[must_use]
    pub fn is_unusually_long(&self) -> bool {
        let sign_in = SIGN_IN_HEADERS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(&self.name));
        self.hidden >= if sign_in { LONG_SIGN_IN } else { LONG_KEY }
    }
}

/// Wie viele Bytes des Werts in `shown` zu sehen sind. Das Zeichen für ein
/// Byte, das kein `UTF-8` ist, zählt als dieses eine Byte.
fn visible(shown: &str) -> usize {
    shown
        .replace(MASK, "")
        .chars()
        .map(|c| match c {
            char::REPLACEMENT_CHARACTER => 1,
            c => c.len_utf8(),
        })
        .sum()
}

/// Wie viele Leerzeichen [`mask_pairs`] hinter einem `;` ergänzt: Sie stehen
/// in der gezeigten Kopfzeile und nicht im Wert, und ohne sie zählte jedes
/// Paar ein verborgenes Byte zu wenig.
fn added_blanks(name: &str, value: &[u8]) -> usize {
    if !["cookie", "set-cookie"]
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
    {
        return 0;
    }
    value
        .windows(2)
        .filter(|two| two[0] == b';' && !two[1].is_ascii_whitespace())
        .count()
}

/// Warum [`SecretMasks::restore_headers`] eine Kopfzeile nicht wiederherstellt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unrestorable {
    /// Der Name der Kopfzeile.
    pub name: String,
}

impl SecretMasks {
    /// Der Text einer Kopfzeile, wie er den Weg zum Ziel verlassen darf:
    /// maskiert nach ihrem Namen ([`mask_credential_header`]) und nach jedem
    /// bekannten Wert ([`SecretMasks::apply`]).
    ///
    /// Eine Kopfzeile, die ein Adapter für seinen Schlüssel nennt
    /// ([`SecretMasks::add_for_header`]), zählt dabei wie eine aus
    /// [`CREDENTIAL_HEADERS`]. Bytes, die kein `UTF-8` sind, werden ersetzt.
    #[must_use]
    pub fn header_text(&self, name: &str, value: &[u8]) -> String {
        let text = String::from_utf8_lossy(value);
        if is_credential_header(name) || self.names_header(name) {
            return self.apply(&mask_value(name, &text)).into_owned();
        }
        let text = self.apply(&text);
        // `Host` trägt einen Namen, und ein Name ist ohne Rücksicht auf Groß-
        // und Kleinschreibung derselbe: wie `flows.host` (HUM-140, Review).
        if name.eq_ignore_ascii_case("host") {
            self.apply_host(&text).into_owned()
        } else {
            text.into_owned()
        }
    }

    /// Dieselbe Kopfzeile wie [`SecretMasks::header_text`], mit der Länge
    /// dessen, was sie verbirgt.
    #[must_use]
    pub fn shown_header(&self, name: &str, value: &[u8]) -> ShownHeader {
        ShownHeader::new(name, value, self.header_text(name, value))
    }

    /// `edited` mit jedem maskierten Wert durch den aus `original` ersetzt.
    ///
    /// Eine Oberfläche sieht eine gehaltene Anfrage nur maskiert und schickt
    /// eine Bearbeitung mit `••••` zurück. Steht dort noch genau das, was
    /// [`SecretMasks::header_text`] aus dem Wert des Agenten macht, geht
    /// dieser Wert hinaus; in `Cookie` gilt das für jedes Paar einzeln, über
    /// alle Zeilen hinweg: Trägt die Bearbeitung ein Paar seltener oder
    /// häufiger als die gehaltene Anfrage, lässt sich nicht sagen, welcher
    /// Wert gemeint ist.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`], wenn eine Maske verändert wurde oder zu zwei
    /// verschiedenen Werten gehören könnte: Punkte, die für einen
    /// verborgenen Wert stehen, gehen nie hinaus.
    pub fn restore_headers(
        &self,
        original: &HeaderMap,
        edited: &HeaderMap,
    ) -> Result<HeaderMap, Unrestorable> {
        let mut out = HeaderMap::new();
        for (name, value) in edited {
            let refused = || Unrestorable {
                name: name.as_str().to_owned(),
            };
            let held: Vec<&[u8]> = original
                .get_all(name)
                .iter()
                .map(crate::http::HeaderValue::as_bytes)
                .collect();
            // Wo etwas verborgen war, geht auch eine angeschnittene Maske nicht
            // hinaus; anderswo ist ein einzelner Punkt gewöhnlicher Text.
            let was_hidden = held
                .iter()
                .any(|held| self.header_text(name.as_str(), held).as_bytes() != *held);
            if was_hidden && carries(value.as_bytes(), DOT_TWICE_ENCODED) {
                return Err(refused());
            }
            let mask = if was_hidden { DOT } else { MASK };
            if !carries(value.as_bytes(), mask) {
                out.append(name.clone(), value.clone());
                continue;
            }
            if name.as_str() == "cookie" {
                let lines: Vec<&[u8]> = edited
                    .get_all(name)
                    .iter()
                    .map(crate::http::HeaderValue::as_bytes)
                    .collect();
                let at = edited
                    .get_all(name)
                    .iter()
                    .position(|line| std::ptr::eq(line, value));
                let bytes = at
                    .and_then(|at| self.restore_cookies(&held, &lines, at))
                    .ok_or_else(refused)?;
                let value = crate::http::HeaderValue::from_bytes(&bytes).map_err(|_| refused())?;
                out.append(name.clone(), value);
                continue;
            }
            // Wie oft dieselbe Zeile in der Bearbeitung steht.
            let twins = edited.get_all(name).iter().filter(|v| *v == value).count();
            let shown = |held: &[u8]| self.header_text(name.as_str(), held).into_bytes();
            let nth = edited
                .get_all(name)
                .iter()
                .take_while(|v| !std::ptr::eq(*v, value))
                .filter(|v| *v == value)
                .count();
            let bytes = pick(&held, value.as_bytes(), twins, nth, shown).ok_or_else(refused)?;
            let value = crate::http::HeaderValue::from_bytes(bytes).map_err(|_| refused())?;
            out.append(name.clone(), value);
        }
        Ok(out)
    }

    /// Zeile `at` der bearbeiteten `Cookie`-Zeilen `lines`, jedes maskierte
    /// Paar durch das des Agenten ersetzt; `None`, wenn eines sich nicht
    /// zuordnen lässt.
    fn restore_cookies(&self, held: &[&[u8]], lines: &[&[u8]], at: usize) -> Option<Vec<u8>> {
        let shown = |value: &[u8]| self.header_text("cookie", value).into_bytes();
        // Kein Cookie ist verändert: Jede Zeile geht hinaus, wie sie kam.
        if held.len() == lines.len()
            && held
                .iter()
                .zip(lines)
                .all(|(held, line)| shown(held) == *line)
        {
            return held.get(at).map(|line| line.to_vec());
        }
        let held: Vec<&[u8]> = held.iter().flat_map(|line| pairs(line)).collect();
        let edited: Vec<&[u8]> = lines.iter().flat_map(|line| pairs(line)).collect();
        let before: usize = lines[..at].iter().map(|line| pairs(line).count()).sum();
        let mut out: Vec<&[u8]> = Vec::new();
        for (offset, pair) in pairs(lines[at]).enumerate() {
            if carries(pair, DOT) {
                let twins = edited.iter().filter(|other| **other == pair).count();
                let nth = edited[..before + offset]
                    .iter()
                    .filter(|other| **other == pair)
                    .count();
                out.push(pick(&held, pair, twins, nth, shown)?);
            } else {
                out.push(pair);
            }
        }
        Some(out.join(&b"; "[..]).trim_ascii_end().to_vec())
    }
}

/// Der Wert aus `held`, den `shown` als `masked` zeigt. Zeigen mehrere so aus,
/// gilt die Reihenfolge, solange die Bearbeitung gleich viele trägt oder alle
/// denselben Wert haben; sonst `None`.
fn pick<'a>(
    held: &[&'a [u8]],
    masked: &[u8],
    twins: usize,
    nth: usize,
    shown: impl Fn(&[u8]) -> Vec<u8>,
) -> Option<&'a [u8]> {
    let same: Vec<&[u8]> = held
        .iter()
        .copied()
        .filter(|value| shown(value) == masked)
        .collect();
    if same.len() == twins || same.windows(2).all(|two| two[0] == two[1]) {
        same.get(nth).or_else(|| same.first()).copied()
    } else {
        None
    }
}

/// Ein Punkt von [`MASK`].
const DOT: &str = "•";

/// [`DOT`], dessen Bytes jemand als einzelne Zeichen las und noch einmal
/// kodierte. So schickt eine App vor Protokoll 1.77 die Maske zurück.
const DOT_TWICE_ENCODED: &str = "\u{e2}\u{80}\u{a2}";

/// Ob `mask` in `value` steht.
fn carries(value: &[u8], mask: &str) -> bool {
    value
        .windows(mask.len())
        .any(|window| window == mask.as_bytes())
}

/// Die Paare einer `Cookie`-Zeile, ohne Leerraum am Rand.
fn pairs(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|byte| *byte == b';').map(<[u8]>::trim_ascii)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::http::{HeaderName, HeaderValue};

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                HeaderName::from_static(name),
                HeaderValue::from_bytes(value.as_bytes()).unwrap(),
            );
        }
        map
    }

    #[test]
    fn every_listed_header_loses_its_value_whatever_the_spelling() {
        let masks = SecretMasks::default();
        for name in CREDENTIAL_HEADERS {
            for name in [(*name).to_owned(), name.to_ascii_uppercase()] {
                let shown = masks.header_text(&name, b"s3cret-value");
                assert!(!shown.contains("s3cret"), "{name}: {shown}");
                assert!(shown.contains(MASK), "{name}: {shown}");
                assert_eq!(masks.header_text(&name, shown.as_bytes()), shown);
            }
        }
        assert_eq!(masks.header_text("x-request-id", b"abc"), "abc");
        assert_eq!(masks.header_text("cookie", b""), "");
    }

    /// Ein Strichpunkt am Ende bleibt einer, ohne Leerzeichen dahinter, auch
    /// wenn ein anderes Cookie geändert ist.
    #[test]
    fn a_trailing_semicolon_gains_no_blank() {
        let masks = SecretMasks::default();
        let held = headers(&[("cookie", "a=1; b=2;")]);
        for (edited, sent) in [
            ("a=••••; b=••••;", "a=1; b=2;"),
            ("a=9; b=••••;", "a=9; b=2;"),
        ] {
            let edited = headers(&[("cookie", edited)]);
            assert_eq!(
                masks.restore_headers(&held, &edited),
                Ok(headers(&[("cookie", sent)]))
            );
        }
    }

    /// Ein Punkt ist nur dort ein Stück Maske, wo etwas verborgen war.
    #[test]
    fn a_dot_in_an_open_header_is_text() {
        let masks = SecretMasks::default();
        let held = headers(&[("x-note", "a"), ("x-api-key", "k")]);
        let open = headers(&[("x-note", "a • b")]);
        assert_eq!(masks.restore_headers(&held, &open), Ok(open));
        for (name, value) in [
            ("x-note", "a ••••"),
            ("x-api-key", "k•"),
            ("cookie", "••••"),
        ] {
            assert!(
                masks
                    .restore_headers(&held, &headers(&[(name, value)]))
                    .is_err(),
                "{name}: {value}"
            );
        }
    }

    /// Eine ältere App schickt die Punkte doppelt kodiert zurück; auch die
    /// gehen nicht hinaus. Wo nichts verborgen war, sind es gewöhnliche Bytes.
    #[test]
    fn a_mask_encoded_twice_is_refused() {
        let masks = SecretMasks::default();
        let twice = |text: &str| -> String { text.bytes().map(char::from).collect() };
        let held = headers(&[
            ("authorization", "Bearer real"),
            ("cookie", "a=1; b=2"),
            ("x-note", "a"),
        ]);
        for (name, value) in [
            ("authorization", "Bearer ••••"),
            ("authorization", "Bearer x•"),
            ("cookie", "a=••••; b=••••"),
        ] {
            let edited = headers(&[(name, &twice(value))]);
            let refused = masks.restore_headers(&held, &edited).unwrap_err();
            assert_eq!(refused.name, name, "{value}");
        }
        let open = headers(&[("x-note", &twice("a •"))]);
        assert_eq!(masks.restore_headers(&held, &open), Ok(open));
    }

    #[test]
    fn scheme_cookie_names_and_attributes_stay_and_nothing_else() {
        for (name, value, shown) in [
            ("authorization", "Bearer abc", "Bearer ••••"),
            ("authorization", "bearer  abc def", "bearer ••••"),
            ("authorization", "sk-part one", "••••"),
            ("authorization", "abc", "••••"),
            (
                "authorization",
                "Digest username=\"me\", response=\"r\"",
                "Digest ••••",
            ),
            ("cookie", "a=1; b=2=3;c", "a=••••; b=••••; ••••"),
            ("cookie", "a=1; b=2;", "a=••••; b=••••;"),
            ("cookie", "c2VjcmV0LXRva2Vu=", "••••"),
            ("cookie", "c2VjcmV0LXRva2==; a=1", "••••; a=••••"),
            ("set-cookie", "c2VjcmV0LXRva2Vu=; Path=/", "••••; Path=/"),
            (
                "set-cookie",
                "sid=x; Path=/; HttpOnly; Expires=Wed, 09 Jun 2027 10:18:14 GMT; odd=y",
                "sid=••••; Path=/; HttpOnly; Expires=Wed, 09 Jun 2027 10:18:14 GMT; odd=••••",
            ),
            ("set-cookie", "path=x", "path=••••"),
            ("set-cookie", "a=1; Path=/, b=x", "a=••••; Path=••••"),
            ("set-cookie", "a=1; Path=/, bare", "a=••••; Path=••••"),
            ("set-cookie", "a=1; HttpOnly, bare", "a=••••; ••••"),
            (
                "set-cookie",
                "a=1; Expires=Wed, 09 Jun 2027 10:18:14 GMT, bare",
                "a=••••; Expires=••••",
            ),
        ] {
            assert_eq!(mask_credential_header(name, value), shown);
            assert_eq!(mask_credential_header(name, shown), shown, "a second run");
        }
    }

    #[test]
    fn a_header_an_adapter_names_is_masked_for_every_value() {
        let masks = SecretMasks::default();
        assert_eq!(masks.header_text("x-vendor-key", b"other"), "other");
        masks.add_for_header("the-own-key-0123", None, "X-Vendor-Key");
        assert_eq!(masks.header_text("x-vendor-key", b"other"), MASK);
    }

    /// Mutationsbeweis: Reicht `restore_headers` den bearbeiteten Wert weiter,
    /// statt ihn zu ersetzen oder abzulehnen, ist der Test rot.
    #[test]
    fn an_edit_gets_the_values_of_the_agent_back_and_never_sends_the_mask() {
        let masks = SecretMasks::default();
        let held = headers(&[
            ("authorization", "Bearer real"),
            ("cookie", "a=1; b=2"),
            ("x-api-key", "one"),
            ("x-api-key", "two"),
            ("x-note", "•"),
        ]);
        let mut shown = HeaderMap::new();
        for (name, value) in &held {
            let text = masks.header_text(name.as_str(), value.as_bytes());
            shown.append(
                name.clone(),
                HeaderValue::from_bytes(text.as_bytes()).unwrap(),
            );
        }
        assert_eq!(masks.restore_headers(&held, &shown).unwrap(), held);

        for (edited, sent) in [
            (("cookie", "b=••••"), Some("b=2")),
            (("cookie", "a=••••; c=3"), Some("a=1; c=3")),
            (("authorization", "Bearer mine"), Some("Bearer mine")),
            (("authorization", "token ••••"), None),
            (("authorization", "Bearer x•••"), None),
            (("cookie", "c=••••"), None),
            // Eine von zwei Zeilen ist weg, und beide sahen gleich aus.
            (("x-api-key", "••••"), None),
            (("x-new", "••••"), None),
        ] {
            let result = masks.restore_headers(&held, &headers(&[edited]));
            match sent {
                Some(sent) => assert_eq!(result.unwrap(), headers(&[(edited.0, sent)])),
                None => assert_eq!(result.unwrap_err().name, edited.0),
            }
        }
    }

    /// Ein Cookie, das zweimal vorkam und nur noch einmal dasteht, ist nicht
    /// zuzuordnen; keines geht hinaus, erst recht nicht das entfernte.
    #[test]
    fn a_cookie_that_could_be_two_is_refused() {
        let masks = SecretMasks::default();
        let held = headers(&[("cookie", "a=FIRST; b=2"), ("cookie", "a=SECOND")]);
        for (edited, sent) in [
            // Die zweite Zeile und `b` sind weg.
            (vec!["a=••••"], None),
            (vec!["a=••••; b=••••"], None),
            (vec!["a=••••", "a=••••", "a=••••"], None),
            (vec!["b=••••"], Some(vec!["b=2"])),
            (vec!["a=••••", "a=••••"], Some(vec!["a=FIRST", "a=SECOND"])),
            (
                vec!["a=••••; b=••••", "a=••••"],
                Some(vec!["a=FIRST; b=2", "a=SECOND"]),
            ),
        ] {
            let pairs = |lines: &[&'static str]| {
                headers(
                    &lines
                        .iter()
                        .map(|line| ("cookie", *line))
                        .collect::<Vec<_>>(),
                )
            };
            let result = masks.restore_headers(&held, &pairs(&edited));
            assert_eq!(result.ok(), sent.map(|lines| pairs(&lines)), "{edited:?}");
        }
    }

    #[test]
    fn a_hidden_value_tells_its_length_and_stands_out_when_long() {
        let masks = SecretMasks::default();
        let hidden = |name: &str, value: &str| masks.shown_header(name, value.as_bytes()).hidden;
        assert_eq!(hidden("authorization", "Bearer 12345"), 5);
        assert_eq!(hidden("cookie", "a=123; b=45"), 5);
        // Ohne Leerzeichen hinter dem `;`: Die Anzeige ergänzt eines.
        assert_eq!(hidden("cookie", "a=1;b=2"), 2);
        assert_eq!(hidden("Set-Cookie", "a=1;Path=/;b=23;"), 3);
        assert_eq!(hidden("cookie", &"a=xy;".repeat(4_000)), 8_000);
        assert_eq!(masks.shown_header("cookie", b"\xff\xff\xff=12").hidden, 2);
        assert_eq!(hidden("x-api-key", "123"), 3);
        assert_eq!(hidden("x-api-key", ""), 0);
        assert_eq!(hidden("accept", "*/*"), 0);
        // Schon verborgen: Die Länge ist nicht bekannt.
        assert_eq!(hidden("x-api-key", MASK), 0);

        let long = |name: &str, size: usize| {
            masks
                .shown_header(name, "x".repeat(size).as_bytes())
                .is_unusually_long()
        };
        assert!(!long("x-csrf-token", 511) && long("X-Csrf-Token", 512));
        assert!(!long("authorization", 4_095) && long("authorization", 4_096));
        assert!(!long("accept", 9_000), "nothing is hidden there");
    }
}
