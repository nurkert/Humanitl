//! Kopfzeilen und Body auf dem Weg in die Datenbank.
//!
//! Die Kopfzeilen stehen als `[["name","value"],…]` in `messages.headers_json`,
//! in der Reihenfolge, in der sie ankamen: mehrere `Set-Cookie` bleiben
//! mehrere, und eine Sortierung nach Namen würde die Anfrage verfälschen, die
//! der Mensch freigegeben hat.
//!
//! Ein Header-Wert darf nach RFC 9110 Bytes tragen, die kein `UTF-8` sind.
//! Solche Bytes werden beim Schreiben ersetzt (`U+FFFD`), weil `SQLite` in
//! einer `TEXT`-Spalte nichts anderes hält; das Original bleibt im Body-Verweis
//! unberührt.

use humanitl_core::credential_header::ShownHeader;
use humanitl_core::{HeaderMap, SecretMasks};

/// Kopfzeilen als `JSON`-Liste von Paaren, maskiert wie in [`masked_pairs`].
pub fn encode_headers(headers: &HeaderMap, masks: &SecretMasks) -> String {
    encode_pairs(&masked_pairs(headers, masks))
}

/// Kopfzeilen in der Form von `messages.headers_json`; `["name","value",43]`,
/// wo der Wert 43 Bytes verbirgt.
pub fn encode_pairs(pairs: &[ShownHeader]) -> String {
    let pairs: Vec<serde_json::Value> = pairs
        .iter()
        .map(|header| match header.hidden {
            0 => serde_json::json!([header.name, header.value]),
            hidden => serde_json::json!([header.name, header.value, hidden]),
        })
        .collect();
    serde_json::Value::Array(pairs).to_string()
}

/// Kopfzeilen mit Name und Text, in Originalreihenfolge, so wie
/// [`encode_headers`] sie in die Datenbank schreibt: ohne den Wert einer
/// Kopfzeile, die Zugangsdaten trägt (GitHub #312), und ohne jedes Geheimnis
/// aus `masks` (HUM-140), siehe [`SecretMasks::header_text`].
pub fn masked_pairs(headers: &HeaderMap, masks: &SecretMasks) -> Vec<ShownHeader> {
    headers
        .iter()
        .map(|(name, value)| masks.shown_header(name.as_str(), value.as_bytes()))
        .collect()
}

/// Der Wert aus `Content-Type`, falls einer da ist, maskiert wie jede andere
/// Kopfzeile.
///
/// Die Spalte `messages.content_type` steht neben `headers_json`; ein
/// Geheimnis, das der Agent in diese Kopfzeile schreibt, stünde dort sonst im
/// Klartext (HUM-140, Review).
pub fn content_type_of(headers: &HeaderMap, masks: &SecretMasks) -> Option<String> {
    header_text(headers, "content-type", masks)
}

/// Der Wert aus `Content-Encoding`, falls einer da ist, maskiert wie
/// [`content_type_of`].
pub fn content_encoding_of(headers: &HeaderMap, masks: &SecretMasks) -> Option<String> {
    header_text(headers, "content-encoding", masks)
}

/// Ein Header als Text, verlustbehaftet gelesen und maskiert.
fn header_text(headers: &HeaderMap, name: &str, masks: &SecretMasks) -> Option<String> {
    let value = headers.get(name)?;
    let text = masks
        .apply(&String::from_utf8_lossy(value.as_bytes()))
        .into_owned();
    if text.is_empty() { None } else { Some(text) }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_core::http::HeaderValue;
    use humanitl_core::{HeaderMap, SecretMasks};

    use super::{content_encoding_of, content_type_of, encode_headers};

    #[test]
    fn headers_keep_their_order_and_their_repetitions() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("api.github.com"));
        headers.append("set-cookie", HeaderValue::from_static("a=1"));
        headers.append("set-cookie", HeaderValue::from_static("b=2"));
        let json = encode_headers(&headers, &SecretMasks::default());
        assert_eq!(
            json,
            r#"[["host","api.github.com"],["set-cookie","a=••••",1],["set-cookie","b=••••",1]]"#
        );
    }

    #[test]
    fn content_type_and_encoding_come_from_the_headers() {
        let mut headers = HeaderMap::new();
        assert_eq!(content_type_of(&headers, &SecretMasks::default()), None);
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        headers.insert("content-encoding", HeaderValue::from_static("gzip"));
        assert_eq!(
            content_type_of(&headers, &SecretMasks::default()),
            Some("application/json".to_owned())
        );
        assert_eq!(
            content_encoding_of(&headers, &SecretMasks::default()),
            Some("gzip".to_owned())
        );
    }

    #[test]
    fn a_value_that_is_not_utf8_is_replaced_not_dropped() {
        let mut headers = HeaderMap::new();
        let value = HeaderValue::from_bytes(&[0xff, 0x41]).unwrap_or_else(|err| panic!("{err}"));
        headers.insert("x-odd", value);
        let json = encode_headers(&headers, &SecretMasks::default());
        assert!(json.contains("x-odd"));
        assert!(json.contains('A'));
    }
}
