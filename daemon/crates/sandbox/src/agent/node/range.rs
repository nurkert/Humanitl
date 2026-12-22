//! Version ranges as npm packages write them in `engines.node`
//! (GitHub #307), read strictly.
//!
//! The range is text of a vendor. Out of it come numbers only: whatever
//! does not parse is no range, and an unknown range never holds anything up.
//! The forms are those of npm's own documentation of ranges
//! (`github.com/npm/node-semver`, "Ranges"): comparators (`>=22.19.0`, `<21`,
//! `=20.1.0`, a bare version), `^`, `~`, partial and `x` versions, hyphen
//! ranges, several comparators in a row, and alternatives with `||`. A range
//! that names a pre-release (`>=22.0.0-rc.1`) is not read.

/// The longest range read.
const MAX_LEN: usize = 256;

/// The most alternatives (`||`) read.
const MAX_ALTERNATIVES: usize = 16;

/// The most digits of one number.
const MAX_DIGITS: usize = 9;

/// A released version: three numbers, without a pre-release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Release {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Release {
    /// The version of these numbers.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Reads `20.19.2` or `v20.19.2`; `None` for anything else, a
    /// pre-release or a nightly build included.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        match partial(text)? {
            Partial::Patch(version) => Some(version),
            Partial::Any | Partial::Major(_) | Partial::Minor(..) => None,
        }
    }

    /// The version without trailing zeros, as a person would say it:
    /// `22.19` for 22.19.0, `18` for 18.0.0.
    #[must_use]
    pub fn short(&self) -> String {
        match (self.minor, self.patch) {
            (0, 0) => self.major.to_string(),
            (minor, 0) => format!("{}.{minor}", self.major),
            _ => self.to_string(),
        }
    }

    const fn next_major(self) -> Self {
        Self::new(self.major + 1, 0, 0)
    }

    const fn next_minor(self) -> Self {
        Self::new(self.major, self.minor + 1, 0)
    }

    const fn next_patch(self) -> Self {
        Self::new(self.major, self.minor, self.patch + 1)
    }
}

impl std::fmt::Display for Release {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// From `from` on, up to `until`, which is not part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    from: Release,
    until: Option<Release>,
}

impl Span {
    const ALL: Self = Self {
        from: Release::new(0, 0, 0),
        until: None,
    };

    fn holds(&self, version: Release) -> bool {
        version >= self.from && self.until.is_none_or(|until| version < until)
    }

    /// What both hold; `None` when that is nothing.
    fn and(self, other: Self) -> Option<Self> {
        let until = match (self.until, other.until) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let both = Self {
            from: self.from.max(other.from),
            until,
        };
        until.is_none_or(|until| both.from < until).then_some(both)
    }

    fn words(&self) -> String {
        let from = self.from.short();
        match self.until {
            None => format!("{from} or newer"),
            Some(until) if until == self.from.next_patch() => self.from.to_string(),
            Some(until) if until == self.from.next_major() && self.from.minor == 0 => from,
            Some(until) if until == self.from.next_major() => {
                format!("{from} or a newer {}", self.from.major)
            }
            Some(until) => format!("{from} or newer but older than {}", until.short()),
        }
    }
}

/// A version range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range(Vec<Span>);

impl Range {
    /// Reads a range; `None` for anything this module does not read whole,
    /// and for a range no version can satisfy.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_LEN || !text.is_ascii() {
            return None;
        }
        let alternatives: Vec<&str> = text.split("||").collect();
        if alternatives.len() > MAX_ALTERNATIVES {
            return None;
        }
        let mut spans = Vec::new();
        for alternative in alternatives {
            // An alternative nothing satisfies adds nothing; one that cannot
            // be read makes the whole range unknown.
            if let Some(span) = all_of(alternative)? {
                spans.push(span);
            }
        }
        spans.sort_by_key(|span| span.from);
        (!spans.is_empty()).then_some(Self(spans))
    }

    /// Whether `version` is in the range.
    #[must_use]
    pub fn holds(&self, version: Release) -> bool {
        self.0.iter().any(|span| span.holds(version))
    }

    /// Whether `version` is outside the range and a newer one would be in
    /// it. A version above everything the range names is not too old: the
    /// vendor had not seen it yet, and that says nothing about whether it
    /// works.
    #[must_use]
    pub fn too_old(&self, version: Release) -> bool {
        !self.holds(version) && self.0.iter().any(|span| span.from > version)
    }

    /// The range for a sentence: `22.19 or newer`, `20.19 or a newer 20, or
    /// 22.12 or newer`. Numbers and fixed words only.
    #[must_use]
    pub fn words(&self) -> String {
        self.0
            .iter()
            .map(Span::words)
            .collect::<Vec<_>>()
            .join(", or ")
    }
}

/// One alternative: `None` when it cannot be read, `Some(None)` when nothing
/// satisfies it.
#[allow(clippy::option_option)]
fn all_of(text: &str) -> Option<Option<Span>> {
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    if let [low, "-", high] = words.as_slice() {
        let low = bare(low)?;
        let high = bare(high)?;
        return Some(low.at_least().and(high.at_most()));
    }
    let mut span = Some(Span::ALL);
    let mut waiting = words.into_iter();
    while let Some(word) = waiting.next() {
        let (operator, version) = split_operator(word);
        // `>= 22` is one comparator written in two words.
        let version = if version.is_empty() {
            waiting.next()?
        } else {
            version
        };
        let next = comparator(operator, bare(version)?)?;
        span = span.and_then(|span| span.and(next?));
    }
    Some(span)
}

/// A version of a comparator, with the leading `v` npm allows.
fn bare(text: &str) -> Option<Partial> {
    partial(text.strip_prefix('v').unwrap_or(text))
}

fn split_operator(word: &str) -> (&str, &str) {
    for operator in [">=", "<=", ">", "<", "=", "^", "~"] {
        if let Some(rest) = word.strip_prefix(operator) {
            return (operator, rest);
        }
    }
    ("", word)
}

/// One comparator; `None` when it cannot be read, `Some(None)` when nothing
/// satisfies it (`<0.0.0`).
#[allow(clippy::option_option)]
fn comparator(operator: &str, version: Partial) -> Option<Option<Span>> {
    let span = match operator {
        "" | "=" => version.exactly(),
        ">=" => version.at_least(),
        "<=" => version.at_most(),
        ">" => {
            // Above a partial version is above everything it names.
            let Some(from) = version.exactly().until else {
                return Some(None);
            };
            Span { from, until: None }
        }
        "<" => {
            let until = version.exactly().from;
            if until == Release::new(0, 0, 0) {
                return Some(None);
            }
            Span {
                from: Release::new(0, 0, 0),
                until: Some(until),
            }
        }
        "^" => version.caret(),
        "~" => version.tilde(),
        _ => return None,
    };
    Some(Some(span))
}

/// A version as a comparator writes it: whole, or with its end left open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Partial {
    /// `*`, `x`.
    Any,
    /// `20`, `20.x`.
    Major(u64),
    /// `20.19`, `20.19.x`.
    Minor(u64, u64),
    /// `20.19.2`.
    Patch(Release),
}

impl Partial {
    /// Everything this version names.
    const fn exactly(self) -> Span {
        match self {
            Self::Any => Span::ALL,
            Self::Major(major) => {
                let from = Release::new(major, 0, 0);
                Span {
                    from,
                    until: Some(from.next_major()),
                }
            }
            Self::Minor(major, minor) => {
                let from = Release::new(major, minor, 0);
                Span {
                    from,
                    until: Some(from.next_minor()),
                }
            }
            Self::Patch(from) => Span {
                from,
                until: Some(from.next_patch()),
            },
        }
    }

    const fn at_least(self) -> Span {
        Span {
            from: self.exactly().from,
            until: None,
        }
    }

    const fn at_most(self) -> Span {
        Span {
            from: Release::new(0, 0, 0),
            until: self.exactly().until,
        }
    }

    /// `^`: the first number that is not zero stays.
    const fn caret(self) -> Span {
        let from = self.exactly().from;
        let until = match self {
            Self::Any => return Span::ALL,
            Self::Patch(Release {
                major: 0, minor: 0, ..
            }) => from.next_patch(),
            Self::Minor(0, _) | Self::Patch(Release { major: 0, .. }) => from.next_minor(),
            Self::Major(_) | Self::Minor(..) | Self::Patch(_) => from.next_major(),
        };
        Span {
            from,
            until: Some(until),
        }
    }

    /// `~`: the minor number stays where one is given.
    const fn tilde(self) -> Span {
        let from = self.exactly().from;
        let until = match self {
            Self::Any => return Span::ALL,
            Self::Major(_) => from.next_major(),
            Self::Minor(..) | Self::Patch(_) => from.next_minor(),
        };
        Span {
            from,
            until: Some(until),
        }
    }
}

/// Up to three numbers, the last ones open as `x`, `X` or `*`.
fn partial(text: &str) -> Option<Partial> {
    let mut numbers = Vec::new();
    let mut open = false;
    let mut parts = 0;
    for part in text.split('.') {
        parts += 1;
        if matches!(part, "x" | "X" | "*") {
            open = true;
        } else if open {
            return None;
        } else {
            numbers.push(number(part)?);
        }
    }
    if parts > 3 {
        return None;
    }
    Some(match numbers.as_slice() {
        [] => Partial::Any,
        [major] => Partial::Major(*major),
        [major, minor] => Partial::Minor(*major, *minor),
        [major, minor, patch] => Partial::Patch(Release::new(*major, *minor, *patch)),
        _ => return None,
    })
}

fn number(text: &str) -> Option<u64> {
    let plain = !text.is_empty()
        && text.len() <= MAX_DIGITS
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    plain.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn version(text: &str) -> Release {
        Release::parse(text).unwrap_or_else(|| panic!("{text} is a version"))
    }

    /// Each range with versions in it and versions outside, as npm's own
    /// semver decides them.
    ///
    /// Mutation proofs: `>=` read as `>`, `^` that keeps only the minor
    /// number, `||` taken as "and", each turns a line of this table red.
    #[test]
    fn a_range_holds_what_npm_says_it_holds() {
        for (range, inside, outside) in [
            (
                ">=22.19.0",
                &["22.19.0", "24.0.0"][..],
                &["22.18.9", "20.19.2"][..],
            ),
            (">= 22.19", &["22.19.0"], &["22.18.0"]),
            (">22", &["23.0.0"], &["22.0.0", "22.99.0"]),
            (">22.1.0", &["22.1.1"], &["22.1.0"]),
            ("<=20", &["20.99.9", "18.0.0"], &["21.0.0"]),
            ("<21", &["20.19.2"], &["21.0.0"]),
            (">=14 <21", &["14.0.0", "20.9.9"], &["13.9.9", "21.0.0"]),
            (
                "^20.19.0 || >=22.12.0",
                &["20.19.0", "20.20.1", "22.12.0", "25.1.0"],
                &["20.18.9", "21.7.0", "22.11.0"],
            ),
            ("^0.2.3", &["0.2.9"], &["0.3.0", "0.2.2"]),
            ("^0.0.3", &["0.0.3"], &["0.0.4"]),
            ("^0", &["0.9.0"], &["1.0.0"]),
            ("~18.3", &["18.3.7"], &["18.4.0", "18.2.0"]),
            ("~18.3.1", &["18.3.1"], &["18.3.0", "18.4.0"]),
            ("~18", &["18.9.0"], &["19.0.0"]),
            (
                "18 || 20 || >=22",
                &["18.1.0", "20.0.0", "23.0.0"],
                &["19.0.0", "21.0.0"],
            ),
            ("18.x", &["18.4.0"], &["17.0.0", "19.0.0"]),
            ("18.17.x", &["18.17.4"], &["18.18.0"]),
            ("14 - 16", &["14.0.0", "16.99.0"], &["17.0.0", "13.0.0"]),
            ("1.2.3 - 2.3.4", &["1.2.3", "2.3.4"], &["2.3.5"]),
            ("=20.1.0", &["20.1.0"], &["20.1.1"]),
            ("v20.1.0", &["20.1.0"], &["20.1.1"]),
            ("*", &["0.1.0", "99.0.0"], &[]),
            ("", &["20.0.0"], &[]),
            (">=20 || <0.0.0", &["20.0.0"], &["19.0.0"]),
        ] {
            let read = Range::parse(range).unwrap_or_else(|| panic!("{range:?} is a range"));
            for text in inside {
                assert!(read.holds(version(text)), "{text} in {range:?}");
                assert!(!read.too_old(version(text)), "{text} for {range:?}");
            }
            for text in outside {
                assert!(!read.holds(version(text)), "{text} not in {range:?}");
            }
        }
    }

    /// What does not parse whole is no range: nothing is guessed out of a
    /// vendor's text.
    ///
    /// Mutation proof: a comparator that skips a word it cannot read makes
    /// the third line a range and turns this red.
    #[test]
    fn what_is_not_a_range_is_unknown() {
        let long = format!(">=20{}", " ".repeat(MAX_LEN));
        let many = vec!["20"; MAX_ALTERNATIVES + 1].join("||");
        for text in [
            "node >= 20",
            "lts",
            ">=20 please",
            ">=20.0.0-rc.1",
            ">=20.0.0+build",
            ">=",
            ">>20",
            "~>20",
            "20.x.1",
            "1.2.3.4",
            "020",
            ">=99999999999999999999",
            ">=2\u{0660}",
            "20,21",
            "<0.0.0",
            ">=22 <20",
            "14 -16",
            long.as_str(),
            many.as_str(),
        ] {
            assert_eq!(Range::parse(text), None, "{text:?}");
        }
    }

    /// Too old means that a newer version would do. A version above the
    /// range is not too old.
    ///
    /// Mutation proof: `too_old` as `!holds` turns this red at Node 24.
    #[test]
    fn a_version_above_the_range_is_not_too_old() {
        let range = Range::parse("^20.19.0 || ^22.12.0").unwrap();
        assert!(range.too_old(version("18.0.0")));
        assert!(range.too_old(version("20.18.0")));
        assert!(range.too_old(version("21.0.0")));
        assert!(!range.too_old(version("24.0.0")));
    }

    #[test]
    fn the_words_are_those_a_person_would_say() {
        for (range, words) in [
            (">=22.19.0", "22.19 or newer"),
            (">=18", "18 or newer"),
            (">=20.1.2", "20.1.2 or newer"),
            (
                ">=22.12.0 || ^20.19.0",
                "20.19 or a newer 20, or 22.12 or newer",
            ),
            ("20 || 22", "20, or 22"),
            (">=14 <21", "14 or newer but older than 21"),
            ("20.1.0", "20.1.0"),
        ] {
            assert_eq!(Range::parse(range).unwrap().words(), words, "{range}");
        }
    }

    #[test]
    fn a_nightly_build_is_no_release() {
        assert_eq!(Release::parse("v20.19.2"), Some(Release::new(20, 19, 2)));
        for text in ["23.0.0-nightly20260101", "20.19", "20", "", "node", "v"] {
            assert_eq!(Release::parse(text), None, "{text:?}");
        }
    }
}
