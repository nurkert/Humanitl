//! `rules.yaml` lesen und schreiben.
//!
//! Gelesen wird streng: ein unbekannter Schlüssel, eine unbekannte Methode oder
//! ein Muster, das sich nicht übersetzen lässt, sind Fehler, keine stillen
//! Vorgaben. Eine Regel-Datei ist Sicherheitskonfiguration; ein Tippfehler
//! darin muss auffallen, statt eine Regel wirkungslos zu machen, an die sich
//! jemand hält.
//!
//! Zwei Lesarten mit demselben Parser:
//!
//! - [`parse_rules`] und [`parse_rules_for_session`] lehnen bei jedem Fehler
//!   die ganze Eingabe ab ([`Err`]). So lesen Profile, `rules/default.yaml`
//!   und die Prüfung einer Regel, die über die Leitung kommt: Dort gibt es
//!   keinen Nutzer, dem eine halbe Datei mehr hilft als ein klarer Befund.
//! - [`read_user_rules`] liest die `rules.yaml` des Nutzers. Ein Fehler in
//!   einer Regel kostet dort nur diese Regel (HUM-561); abgelehnt wird die
//!   Datei nur, wenn sie als Ganzes nicht lesbar ist (kein YAML, unbekannte
//!   Version, unbekannter Schlüssel der obersten Ebene, ein unlesbarer
//!   Eintrag in `disabled_bundled`). Was aus einer unlesbaren Regel wird,
//!   steht an [`crate::unreadable`].
//!
//! Warnungen kommen in beiden Lesarten mit dem Regelsatz zusammen zurück.

use humanitl_core::diagnostics::codes::{
    RULES_001, RULES_005, RULES_006, RULES_007, RULES_008, RULES_010,
};
use humanitl_core::rule::{Action, Expiry, HostPattern, Matcher, PathPattern, Rule};
use humanitl_core::{
    Diagnostic, FixAction, FlowId, Method, RuleId, Scheme, SessionId, Severity, Upgrade,
};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::eval::{RuleSet, is_known_method};
use crate::host;
use crate::path::PathMatcher;
use crate::unreadable::{self, UnreadableRule};

/// Die einzige Fassung des Dateiformats, die es gibt.
pub const RULES_VERSION: u32 = 1;

/// Liest einen Regelsatz aus YAML.
///
/// `expires: session` ohne Sitzungs-Id gehört zu keiner laufenden Sitzung: die
/// Regel wird geladen, gilt aber nirgends und verschwindet beim nächsten
/// [`RuleSet::prune`]. Das ist beabsichtigt (HUM-027 schreibt Sitzungsregeln
/// gar nicht erst in die Datei). Wer eine Datei für eine laufende Sitzung
/// einliest, ruft [`parse_rules_for_session`].
///
/// # Errors
///
/// Alle gefundenen Befunde, sobald einer davon [`Severity::Error`] trägt: die
/// Datei wird als Ganzes abgelehnt.
pub fn parse_rules(yaml: &str) -> Result<(RuleSet, Vec<Diagnostic>), Vec<Diagnostic>> {
    parse_rules_for_session(yaml, SessionId::new())
}

/// Liest einen Regelsatz aus YAML und setzt für `expires: session` diese Sitzung ein.
///
/// # Errors
///
/// Wie [`parse_rules`].
pub fn parse_rules_for_session(
    yaml: &str,
    session: SessionId,
) -> Result<(RuleSet, Vec<Diagnostic>), Vec<Diagnostic>> {
    let read = read(yaml, session)?;
    if read.diagnostics.iter().any(is_error) {
        return Err(read.diagnostics);
    }
    let mut set = RuleSet::from_rules(read.rules);
    set.set_disabled_bundled(read.disabled_bundled);
    Ok((set, read.diagnostics))
}

/// Was [`read_user_rules`] aus der `rules.yaml` des Nutzers liest.
#[derive(Debug, Clone)]
pub struct UserRules {
    /// Die lesbaren Regeln, in der Reihenfolge der Datei.
    pub rules: Vec<Rule>,
    /// Die Ids der mitgelieferten Regeln, die der Nutzer abgeschaltet hat.
    pub disabled_bundled: Vec<RuleId>,
    /// Die Regeln, die sich nicht lesen ließen, je mit ihrem Platz, ihrem
    /// Eintrag, wie er in der Datei steht, und ihrem Ersatz.
    pub unreadable: Vec<UnreadableRule>,
    /// Die Warnungen zu den lesbaren Teilen.
    pub warnings: Vec<Diagnostic>,
}

impl UserRules {
    /// Alle Befunde: je unlesbarer Regel einer, dann die Warnungen.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.unreadable
            .iter()
            .map(|entry| entry.diagnostic().clone())
            .chain(self.warnings.iter().cloned())
            .collect()
    }
}

/// Liest die `rules.yaml` des Nutzers; eine unlesbare Regel kostet nur sich.
///
/// Jede Regel, die sich nicht lesen lässt, fällt aus den geltenden Regeln
/// heraus, bleibt aber mit ihrem Eintrag erhalten ([`UnreadableRule`]): Der
/// Speicher schreibt ihn beim nächsten Speichern unverändert an ihren Platz
/// zurück ([`serialize_user_rules`]), und solange sie nicht lesbar ist, steht
/// an ihrem Platz ein Ersatz, der nie mehr erlaubt als die Regel selbst
/// ([`crate::unreadable`]). Ihr Befund nennt Zeile und Grund.
///
/// # Errors
///
/// Die Befunde, wenn die Datei als Ganzes nicht lesbar ist: kein gültiges
/// YAML, ein unbekannter Schlüssel der obersten Ebene, `version` fehlt oder
/// ist unbekannt, ein Eintrag in `disabled_bundled` ist keine Regel-Id. Ein
/// Eintrag in `disabled_bundled` schaltet eine mitgelieferte Regel ab, die
/// auch erlauben kann; ihn zu überspringen, schaltete sie still wieder an.
pub fn read_user_rules(yaml: &str, session: SessionId) -> Result<UserRules, Vec<Diagnostic>> {
    let read = read(yaml, session)?;
    if read.file_failed {
        return Err(read.diagnostics);
    }
    Ok(UserRules {
        rules: read.rules,
        disabled_bundled: read.disabled_bundled,
        unreadable: read.unreadable,
        warnings: read
            .diagnostics
            .into_iter()
            .filter(|diagnostic| !is_error(diagnostic))
            .collect(),
    })
}

/// Der eine Befund, der stehen bleibt, solange `rules.yaml` als Ganzes nicht
/// lesbar ist: die Gründe aus [`read_user_rules`] und was daraus folgt.
///
/// Eine Warnung, weil er einen Zustand beschreibt und keinen gescheiterten
/// Aufruf; der Regel-RPC legt ihn jeder Liste bei, und der Doctor zeigt ihn.
#[must_use]
pub fn refused_finding(diagnostics: &[Diagnostic]) -> Diagnostic {
    let reason = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.why.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    Diagnostic::builder(
        diagnostics.first().map_or(RULES_001, |first| first.code),
        Severity::Warning,
    )
    .why(format!(
        "rules.yaml could not be read: {reason}. None of your persistent rules apply, and the \
         background service does not write the file until it can be read again; fix it and reload the rules"
    ))
    .fix(FixAction::CopyCommand("humanitl rules reload".to_owned()))
    .build()
}

/// Wahr für einen Befund, der eine Regel oder die Datei ablehnt.
fn is_error(diagnostic: &Diagnostic) -> bool {
    matches!(diagnostic.severity, Severity::Error | Severity::Blocking)
}

/// Das gemeinsame Ergebnis beider Lesarten.
struct Read {
    rules: Vec<Rule>,
    disabled_bundled: Vec<RuleId>,
    unreadable: Vec<UnreadableRule>,
    /// Alle Befunde in der Reihenfolge, in der sie auffielen.
    diagnostics: Vec<Diagnostic>,
    /// Ein Fehler, der nicht an einer einzelnen Regel hängt.
    file_failed: bool,
}

/// Liest die Datei Regel für Regel.
///
/// [`Err`] nur, wenn schon die Struktur der obersten Ebene nicht passt; jede
/// Regel wird für sich gelesen, damit ein Fehler darin bei ihr bleibt.
fn read(yaml: &str, session: SessionId) -> Result<Read, Vec<Diagnostic>> {
    let file: RulesFile = match serde_yaml_ng::from_str(yaml) {
        Ok(file) => file,
        Err(err) => {
            return Err(vec![
                Diagnostic::builder(RULES_001, Severity::Error)
                    .why(format!("rules.yaml is not valid: {err}"))
                    .build(),
            ]);
        }
    };

    let mut diagnostics = Vec::new();
    let source = Source::new(yaml);
    let mut file_failed = !version_ok(file.version, &source, &mut diagnostics);

    let mut rules: Vec<Rule> = Vec::with_capacity(file.rules.len());
    let mut unreadable_rules = Vec::new();
    for (index, entry) in file.rules.into_iter().enumerate() {
        let first = diagnostics.len();
        if let Some(rule) = read_one(&entry, index, session, &source, &rules, &mut diagnostics) {
            diagnostics.extend(too_broad(index, &rule));
            rules.push(rule);
        } else {
            let errors: Vec<Diagnostic> = diagnostics[first..]
                .iter()
                .filter(|diagnostic| is_error(diagnostic))
                .cloned()
                .collect();
            let readable = readable_parts(&entry, index, session, &source);
            unreadable_rules.push(UnreadableRule::new(
                index,
                source.rule_start(index),
                rules.last().map(|rule| rule.id),
                entry,
                &errors,
                &readable,
            ));
        }
    }

    let mut disabled_bundled = Vec::with_capacity(file.disabled_bundled.len());
    for text in &file.disabled_bundled {
        match RuleId::parse(text) {
            Ok(id) => {
                if rules.iter().any(|rule| rule.id == id) {
                    diagnostics.push(own_rule_disabled(id, &source));
                }
                disabled_bundled.push(id);
            }
            Err(err) => {
                file_failed = true;
                diagnostics.push(
                    Diagnostic::builder(RULES_001, Severity::Error)
                        .why(format!(
                            "{}: disabled_bundled holds {text:?}, which is not a rule id: {err}",
                            place("disabled_bundled", source.top_key("disabled_bundled"))
                        ))
                        .build(),
                );
            }
        }
    }

    Ok(Read {
        rules,
        disabled_bundled,
        unreadable: unreadable_rules,
        diagnostics,
        file_failed,
    })
}

/// Prüft `version`; falsch, wenn die Datei damit als Ganzes nicht lesbar ist.
fn version_ok(
    version: Option<u32>,
    source: &Source<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let why = match version {
        Some(RULES_VERSION) => return true,
        Some(other) => format!(
            "{}: rules.yaml has version {other}, and only version {RULES_VERSION} exists",
            place("version", source.top_key("version"))
        ),
        None => format!("rules.yaml has no `version` key; write `version: {RULES_VERSION}`"),
    };
    diagnostics.push(
        Diagnostic::builder(RULES_006, Severity::Error)
            .why(why)
            .build(),
    );
    false
}

/// Liest einen Eintrag der Liste `rules`; `None`, wenn dabei ein Fehler auffiel.
///
/// Eine Id, die eine Regel davor schon trägt, macht den Eintrag unlesbar: Zwei
/// Regeln mit derselben Id ließen sich weder ändern noch löschen, ohne dass
/// offen bliebe, welche gemeint ist.
fn read_one(
    entry: &Value,
    index: usize,
    session: SessionId,
    source: &Source<'_>,
    before: &[Rule],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Rule> {
    let rule = match serde_yaml_ng::from_value::<RawRule>(entry.clone()) {
        Ok(raw) => raw.into_rule(index, session, source, diagnostics)?,
        Err(err) => {
            diagnostics.push(
                Diagnostic::builder(RULES_001, Severity::Error)
                    .why(format!(
                        "{}: {err}",
                        place(&format!("rules[{index}]"), source.rule_start(index))
                    ))
                    .build(),
            );
            return None;
        }
    };
    if before.iter().any(|existing| existing.id == rule.id) {
        let line = source
            .field(index, "id")
            .or_else(|| source.rule_start(index));
        diagnostics.push(
            Diagnostic::builder(RULES_007, Severity::Error)
                .why(format!(
                    "{}: the id {} is already taken; every rule needs its own",
                    at(index, "id", line),
                    rule.id
                ))
                .build(),
        );
        return None;
    }
    Some(rule)
}

/// Was sich aus einem unlesbaren Eintrag noch sicher lesen lässt.
///
/// Gelesen wird jedes Teil für sich: die Aktion, die ganze Bedingung und, wenn
/// die nicht durchgeht, wenigstens das Host-Muster, dazu, ob die Regel nur für
/// die Sitzung gilt: Eine Sitzungsregel wird vor allen dauerhaften Regeln
/// geprüft, und ihr Ersatz soll diesen Rang behalten. Befunde dieses zweiten
/// Lesens gehen verloren; sie stehen schon im Befund der Regel.
fn readable_parts(
    entry: &Value,
    index: usize,
    session: SessionId,
    source: &Source<'_>,
) -> unreadable::Readable {
    let action = entry
        .get("action")
        .and_then(|value| serde_yaml_ng::from_value::<Action>(value.clone()).ok());
    let raw_match = entry.get("match");
    let mut ignored = Vec::new();
    let matcher = raw_match
        .and_then(|value| serde_yaml_ng::from_value::<RawMatch>(value.clone()).ok())
        .and_then(|raw| raw.into_matcher(index, source, &mut ignored));
    let host = raw_match
        .and_then(|value| value.get("host"))
        .and_then(Value::as_str)
        .and_then(|text| host::parse_pattern(text).ok())
        .map(|(pattern, _warnings)| pattern);
    let session = entry
        .get("expires")
        .and_then(Value::as_str)
        .filter(|text| *text == "session")
        .map(|_| session);
    unreadable::Readable {
        action,
        matcher,
        host,
        session,
    }
}

/// Schreibt die `rules.yaml` des Nutzers samt der Regeln, die sich nicht lesen ließen.
///
/// Jeder unlesbare Eintrag steht danach wieder hinter der Regel, hinter der er
/// stand ([`UnreadableRule::after`]), und zwar so, wie er gelesen wurde: Wer
/// ihn repariert, findet seinen Text wieder, statt ihn neu schreiben zu
/// müssen. Kommentare und Schreibweise der Datei überleben das Schreiben
/// nicht, das gilt für jede Regel gleich.
#[must_use]
pub fn serialize_user_rules(set: &RuleSet, unreadable: &[UnreadableRule]) -> String {
    let rules: Vec<Rule> = set.iter().cloned().collect();
    let entries = unreadable::interleave(
        &rules,
        unreadable,
        |rule| OutEntry::Rule(Box::new(OutRule::from_rule(rule))),
        |entry| OutEntry::Kept(entry.entry().clone()),
    );
    let file = OutFile {
        version: RULES_VERSION,
        rules: entries,
        disabled_bundled: set.disabled_bundled().map(|id| id.to_string()).collect(),
    };
    serde_yaml_ng::to_string(&file).unwrap_or_else(|err| {
        // Die Struktur besteht aus Zeichenketten, Zahlen, Wahrheitswerten und
        // gelesenen YAML-Werten; sie kann nicht scheitern. Der Zweig steht
        // hier, weil ein `unwrap` in dieser Codebasis nicht vorkommt
        // (CONVENTIONS 3.12).
        format!("# rules.yaml could not be written: {err}\nversion: {RULES_VERSION}\nrules: []\n")
    })
}

/// Schreibt einen Regelsatz als YAML.
///
/// Die Feldreihenfolge ist fest und entspricht `backlog/CONVENTIONS.md` 3.3,
/// jede Regel trägt ihre Id, und `expires: session` wird ohne Sitzungs-Id
/// geschrieben: eine Sitzung von gestern gibt es morgen nicht mehr.
#[must_use]
pub fn serialize_rules(set: &RuleSet) -> String {
    serialize_user_rules(set, &[])
}

/// Findet die Zeile eines Schlüssels im Quelltext.
///
/// `serde_yaml_ng` meldet die Stelle nur für Syntax- und Schemafehler. Alles,
/// was erst beim Umwandeln auffällt (ein Host-Muster, ein regulärer Ausdruck,
/// eine doppelte Id), bekommt seine Zeile hier — und zwar über den
/// **Schlüssel**, nicht über den Wert: ein leerer Wert (`host: ""`) und ein
/// zweimal vergebener Wert haben keine eigene Fundstelle, ein Schlüssel schon.
///
/// Dafür werden beim Einlesen die Zeilenbereiche der Regeln bestimmt: der
/// Listenpunkt `- ` auf der Einrückung des ersten Punktes unter `rules:`
/// beginnt eine Regel, alles bis zum nächsten gehört zu ihr. Tiefer eingerückte
/// Listen (`method:` über mehrere Zeilen) zählen deshalb nicht als neue Regel.
struct Source<'a> {
    lines: Vec<&'a str>,
    rules: Vec<usize>,
}

impl<'a> Source<'a> {
    fn new(text: &'a str) -> Self {
        let lines: Vec<&str> = text.lines().collect();
        let mut rules = Vec::new();
        let mut item_indent: Option<usize> = None;
        let mut in_rules = false;

        for (number, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = line.len() - trimmed.len();
            if !in_rules {
                in_rules = indent == 0 && key_starts(trimmed, "rules");
                continue;
            }
            if !trimmed.starts_with("- ") {
                continue;
            }
            match item_indent {
                None => {
                    item_indent = Some(indent);
                    rules.push(number);
                }
                Some(expected) if expected == indent => rules.push(number),
                Some(_) => {}
            }
        }

        Self { lines, rules }
    }

    /// Die 1-basierte Zeile eines Schlüssels der obersten Ebene.
    fn top_key(&self, key: &str) -> Option<usize> {
        self.lines
            .iter()
            .position(|line| !line.starts_with(char::is_whitespace) && key_starts(line, key))
            .map(|found| found + 1)
    }

    /// Die 1-basierte Zeile, in der die Regel beginnt.
    fn rule_start(&self, index: usize) -> Option<usize> {
        self.rules.get(index).map(|start| start + 1)
    }

    /// Die 1-basierte Zeile eines Schlüssels innerhalb einer Regel.
    fn field(&self, index: usize, key: &str) -> Option<usize> {
        let start = *self.rules.get(index)?;
        let end = self
            .rules
            .get(index + 1)
            .copied()
            .unwrap_or(self.lines.len());
        self.lines[start..end]
            .iter()
            .position(|line| key_starts(line.trim_start(), key))
            .map(|offset| start + offset + 1)
    }
}

/// Wahr, wenn die Zeile mit diesem Schlüssel beginnt (`host: …`).
///
/// Ein führender Listenpunkt wird übersprungen, damit `- action: allow` den
/// Schlüssel `action` trägt.
fn key_starts(line: &str, key: &str) -> bool {
    let text = line.trim_start();
    let text = text.strip_prefix("- ").map_or(text, str::trim_start);
    text.strip_prefix(key)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// `rules[3].match.host (line 12)`, soweit die Zeile bekannt ist.
fn at(index: usize, field: &str, line: Option<usize>) -> String {
    place(&format!("rules[{index}].{field}"), line)
}

/// Die Warnung, dass `disabled_bundled` eine Regel dieser Datei benennt.
///
/// Die Liste ist für mitgelieferte Regeln gedacht; sie stehen nie in der Datei
/// des Nutzers, sondern kommen aus `rules/default.yaml` (HUM-038). Eine Id
/// darin, die zu einer Regel derselben Datei gehört, ist deshalb fast immer
/// ein Missverständnis: gemeint war, eine eigene Regel loszuwerden, und der
/// Weg dahin ist, sie zu löschen.
///
/// Abgeschaltet wird sie trotzdem. Wer „aus" schreibt, soll nicht die
/// entgegengesetzte Wirkung bekommen, und eine Regel, die nichts entscheidet,
/// führt zur Vorgabe `ask`, nie zu einer Freigabe, die niemand gegeben hat.
fn own_rule_disabled(id: RuleId, source: &Source) -> Diagnostic {
    Diagnostic::builder(RULES_010, Severity::Warning)
        .why(format!(
            "{}: the id {id} belongs to a rule of this file, and that list is meant for the \
             bundled rules, which never stand here. The rule is switched off, but a rule of \
             your own is removed, not disabled",
            place("disabled_bundled", source.top_key("disabled_bundled"))
        ))
        .fix(FixAction::CopyCommand(format!(
            "humanitl rules remove {id}"
        )))
        .build()
}

/// Die Warnung, dass eine Regel der Datei sich selbst als mitgeliefert ausgibt.
///
/// `bundled` sagt, **woher** eine Regel kommt, und das weiss die Datei nicht.
/// Den Vermerk setzt der Lader ([`RuleSet::add_bundled`](crate::RuleSet::add_bundled))
/// fuer genau die Regeln, die der Agent-Adapter und `rules/default.yaml`
/// beisteuern; von der Leitung wird er ebenso verworfen
/// (`humanitl_ipc::convert::rule_from_proto`).
///
/// Seit HUM-104 haengt daran mehr als ein Abzeichen: Nur eine **mitgelieferte**
/// Durchreiche wird vor allen anderen Regeln geprueft
/// (`backlog/CONVENTIONS.md` 4.5). Eine Datei, die sich den Vermerk selbst
/// ausstellte, stellte sich damit den Rang aus und ueberholte die eigenen
/// Block-Regeln ihres Verfassers - und zwar unsichtbar, denn eine Durchreiche
/// wird nicht gehalten. Deshalb faellt der Vermerk hier weg.
///
/// Warnung und keine Ablehnung: Die Regel gilt weiter, sie gilt nur an ihrem
/// Platz. Eine abgelehnte Datei kostete den Nutzer alle seine Regeln.
fn declared_bundled(index: usize, source: &Source) -> Diagnostic {
    Diagnostic::builder(RULES_010, Severity::Warning)
        .why(format!(
            "{}: a file does not decide where a rule comes from. The mark is set when the \
             shipped rules are loaded; here it is ignored, and the rule keeps its place in the \
             order",
            place("bundled", source.field(index, "bundled"))
        ))
        .build()
}

/// Ein Feldpfad mit seiner Zeile, soweit sie bekannt ist.
fn place(field: &str, line: Option<usize>) -> String {
    match line {
        Some(line) => format!("{field} (line {line})"),
        None => field.to_owned(),
    }
}

fn schema_error(index: usize, field: &str, line: Option<usize>, detail: &str) -> Diagnostic {
    Diagnostic::builder(RULES_001, Severity::Error)
        .why(format!("{}: {detail}", at(index, field, line)))
        .build()
}

/// Eine Regel, die mehr erlaubt, als sie vermutlich soll.
///
/// Jede weitere Bedingung schränkt ein, auch `upgrade: websocket`: eine Regel,
/// die nur WebSocket-Upgrades trifft, hebt die Moderation für gewöhnliche
/// Anfragen nicht auf.
fn too_broad(index: usize, rule: &Rule) -> Vec<Diagnostic> {
    let matcher = &rule.matcher;
    let mut diagnostics = Vec::new();
    let warn = |why: String| {
        Diagnostic::builder(RULES_008, Severity::Warning)
            .why(why)
            .build()
    };

    // Die Durchreiche ist die eine erklärte Ausnahme davon, dass nichts
    // ungefragt hinausgeht (BACKLOG.md 4.2). Sie darf deshalb genau ein Ziel
    // meinen: einen Host, einen Port, ein Schema. Fehlt eine dieser Grenzen,
    // deckt sie mehr, als der Mensch beim Hinschreiben gemeint haben dürfte —
    // und das Ergebnis ist ungehalten und in der voreingestellten Ansicht
    // unsichtbar. Beides bleibt eine Warnung und keine Ablehnung: Wer es
    // hinschreibt, darf es meinen, sichtbar muss es sein (HUM-039).
    if rule.passthrough_llm {
        let mut missing = Vec::new();
        // Ein Glob nennt keinen Host, sondern eine Menge. `**` deckt jeden
        // Host der Welt, und die Regel reichte ihn ungehalten durch.
        if matcher.host.is_glob() {
            missing.push("a single host");
        }
        if matcher.port.is_none() {
            missing.push("a port");
        }
        if matcher.scheme.is_none() {
            missing.push("a scheme");
        }
        if matcher.path.is_none() && matcher.path_prefixes.is_empty() {
            missing.push("a path condition");
        }
        if !missing.is_empty() {
            diagnostics.push(warn(format!(
                "rules[{index}] passes traffic through to the language model without naming {}; \
                 everything it covers goes out unheld and stays out of the default view",
                missing.join(", ")
            )));
        }
    }

    let everything = matches!(&matcher.host, HostPattern::Glob(glob) if glob == "**")
        && matcher.methods.is_none()
        && matcher.path.is_none()
        && matcher.path_prefixes.is_empty()
        && matcher.scheme.is_none()
        && matcher.port.is_none()
        && matcher.upgrade.is_none();
    if rule.action == Action::Allow && everything {
        diagnostics.push(warn(format!(
            "rules[{index}] allows every host without any further condition; \
             the moderation is off for everything below it"
        )));
    }
    diagnostics
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesFile {
    version: Option<u32>,
    /// Jede Regel als YAML-Wert: gelesen wird sie einzeln, damit ein Fehler
    /// darin bei ihr bleibt ([`read_user_rules`]).
    #[serde(default)]
    rules: Vec<Value>,
    /// Ids mitgelieferter Regeln, die der Nutzer abgeschaltet hat.
    ///
    /// Der Zustand steht hier und nicht an der Regel: `rules/default.yaml`
    /// gehört zum Build und wird nie geschrieben, die Entscheidung des Nutzers
    /// gehört in seine Datei (HUM-038).
    #[serde(default)]
    disabled_bundled: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
// Die Struktur bildet `rules.yaml` eins zu eins ab; jeder Wahrheitswert ist ein
// eigener Schlüssel der Datei (`backlog/CONVENTIONS.md` 3.3). Dieselbe
// Begründung wie an `humanitl_core::rule::Rule`.
#[allow(clippy::struct_excessive_bools)]
struct RawRule {
    #[serde(default)]
    id: Option<String>,
    action: Action,
    #[serde(rename = "match")]
    matcher: RawMatch,
    #[serde(default)]
    expires: Option<String>,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    allow_private: bool,
    #[serde(default)]
    created_from: Option<String>,
    #[serde(default)]
    bundled: bool,
    #[serde(default)]
    passthrough_llm: bool,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMatch {
    host: String,
    #[serde(default)]
    method: Option<Vec<String>>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    path_prefixes: Vec<String>,
    #[serde(default)]
    scheme: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    upgrade: Option<String>,
}

impl RawRule {
    /// Wandelt eine gelesene Regel um; `None`, wenn dabei ein Fehler auffiel.
    ///
    /// Die Befunde landen in `diagnostics`, auch wenn die Regel entfällt: der
    /// Mensch soll alle Fehler einer Datei auf einmal sehen, nicht einen pro
    /// Durchlauf.
    fn into_rule(
        self,
        index: usize,
        session: SessionId,
        source: &Source<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Rule> {
        let mut failed = false;

        let id = match self.id.as_deref() {
            None => RuleId::new(),
            Some(text) => {
                let line = source.field(index, "id");
                match RuleId::parse(text) {
                    Ok(id) => id,
                    Err(err) => {
                        diagnostics.push(schema_error(index, "id", line, &err.to_string()));
                        failed = true;
                        RuleId::new()
                    }
                }
            }
        };

        let matcher = self.matcher.into_matcher(index, source, diagnostics);

        let expires = match self.expires.as_deref() {
            None => Expiry::Never,
            Some(text) => {
                let line = source.field(index, "expires");
                if let Some(expiry) = parse_expiry(text, session) {
                    expiry
                } else {
                    diagnostics.push(schema_error(
                        index,
                        "expires",
                        line,
                        &format!(
                            "{text:?} is neither `never`, `session` nor an ISO-8601 timestamp"
                        ),
                    ));
                    failed = true;
                    Expiry::Never
                }
            }
        };

        let created_from = match self.created_from.as_deref() {
            None => None,
            Some(text) => {
                let line = source.field(index, "created_from");
                match FlowId::parse(text) {
                    Ok(flow) => Some(flow),
                    Err(err) => {
                        diagnostics.push(schema_error(
                            index,
                            "created_from",
                            line,
                            &err.to_string(),
                        ));
                        failed = true;
                        None
                    }
                }
            }
        };

        if self.bundled {
            diagnostics.push(declared_bundled(index, source));
        }

        if self.passthrough_llm && self.action != Action::Allow {
            diagnostics.push(schema_error(
                index,
                "passthrough_llm",
                source.field(index, "passthrough_llm"),
                &format!(
                    "passthrough_llm goes with `action: allow` only; this rule says `action: {}`",
                    self.action
                ),
            ));
            failed = true;
        }

        let matcher = matcher?;
        if failed {
            return None;
        }

        let mut rule = Rule::new(id, self.action, matcher)
            .with_expiry(expires)
            .with_stream(self.stream)
            .with_allow_private(self.allow_private)
            .passthrough_llm(self.passthrough_llm);
        rule.created_from = created_from;
        rule.note = self.note;
        Some(rule)
    }
}

impl RawMatch {
    /// Wandelt die Bedingung um; `None`, wenn eines ihrer Felder ungültig ist.
    fn into_matcher(
        self,
        index: usize,
        source: &Source<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Option<Matcher> {
        let mut failed = false;

        let host_line = source.field(index, "host");
        let host = match host::parse_pattern(&self.host) {
            Ok((pattern, warnings)) => {
                for warning in warnings {
                    diagnostics.push(with_place(warning, index, "match.host", host_line));
                }
                Some(pattern)
            }
            Err(error) => {
                diagnostics.push(with_place(error, index, "match.host", host_line));
                failed = true;
                None
            }
        };

        let methods = self
            .method
            .map(|raw| parse_methods(index, raw, source, diagnostics, &mut failed));

        let path = match self.path.as_deref() {
            None => None,
            Some(text) => {
                let line = source.field(index, "path");
                let pattern = PathPattern::parse(text);
                match PathMatcher::compile(&pattern) {
                    Ok(_) => Some(pattern),
                    Err(error) => {
                        diagnostics.push(with_place(error, index, "match.path", line));
                        failed = true;
                        None
                    }
                }
            }
        };

        let path_prefixes =
            parse_path_prefixes(index, &self.path_prefixes, source, diagnostics, &mut failed);

        let scheme = match self.scheme.as_deref() {
            None => None,
            Some(text) => {
                let line = source.field(index, "scheme");
                let parsed = Scheme::parse(text);
                if parsed.is_none() {
                    diagnostics.push(schema_error(
                        index,
                        "match.scheme",
                        line,
                        &format!("{text:?} is not http, https, ws or wss"),
                    ));
                    failed = true;
                }
                parsed
            }
        };

        let port = match self.port {
            None => None,
            Some(0) => {
                diagnostics.push(schema_error(
                    index,
                    "match.port",
                    source.field(index, "port"),
                    "0 is not a port; the range is 1..=65535",
                ));
                failed = true;
                None
            }
            Some(port) => Some(port),
        };

        let upgrade = match self.upgrade.as_deref() {
            None => None,
            Some(text) if text.eq_ignore_ascii_case(Upgrade::WebSocket.as_str()) => {
                Some(Upgrade::WebSocket)
            }
            Some(text) => {
                let line = source.field(index, "upgrade");
                diagnostics.push(schema_error(
                    index,
                    "match.upgrade",
                    line,
                    &format!("{text:?} is not a protocol upgrade; only `websocket` exists"),
                ));
                failed = true;
                None
            }
        };

        let host = host?;
        if failed {
            return None;
        }

        let mut matcher = Matcher::host(host);
        matcher.methods = methods;
        matcher.path = path;
        matcher.path_prefixes = path_prefixes;
        matcher.scheme = scheme;
        matcher.port = port;
        matcher.upgrade = upgrade;
        Some(matcher)
    }
}

/// Liest die Pfadpräfixe: jeder muss eine Grenze ziehen können.
///
/// Ein unbrauchbarer Präfix wird nicht stillschweigend weggelassen, sondern
/// lehnt die Datei ab. `""` und `/` träfen jeden Pfad; eine Regel, die dadurch
/// breiter würde, als sie dasteht, ist schlimmer als keine (HUM-039).
fn parse_path_prefixes(
    index: usize,
    raw: &[String],
    source: &Source<'_>,
    diagnostics: &mut Vec<Diagnostic>,
    failed: &mut bool,
) -> Vec<String> {
    let mut prefixes = Vec::with_capacity(raw.len());
    for prefix in raw {
        if humanitl_core::path_prefix_is_valid(prefix) {
            if let Some(exact) = humanitl_core::exact_path_of(prefix) {
                // Bis HUM-261 traf ein solcher Eintrag nichts; jetzt trifft er
                // genau einen Pfad. Wer ein Präfix meinte, soll es erfahren.
                let line = source.field(index, "path_prefixes");
                let query = if humanitl_core::excludes_query(prefix) {
                    "without a query"
                } else {
                    "with any query"
                };
                diagnostics.push(
                    Diagnostic::builder(RULES_005, Severity::Warning)
                        .why(format!(
                            "{}: {prefix:?} ends in `?`, so it matches exactly the path {exact:?} \
                             ({query}) and nothing below it; drop the `?` if you meant \
                             a prefix",
                            at(index, "match.path_prefixes", line)
                        ))
                        .build(),
                );
            }
            prefixes.push(prefix.clone());
        } else {
            let line = source.field(index, "path_prefixes");
            diagnostics.push(
                Diagnostic::builder(RULES_005, Severity::Error)
                    .why(format!(
                        "{}: {prefix:?} is not a path prefix; it has to start with `/` and be at \
                         least two characters long, otherwise it matches every path",
                        at(index, "match.path_prefixes", line)
                    ))
                    .build(),
            );
            *failed = true;
        }
    }
    prefixes
}

/// Liest die Methodenliste: unabhängig von Groß- und Kleinschreibung, intern
/// immer in Großbuchstaben, und nur aus der bekannten Menge.
fn parse_methods(
    index: usize,
    raw: Vec<String>,
    source: &Source<'_>,
    diagnostics: &mut Vec<Diagnostic>,
    failed: &mut bool,
) -> Vec<Method> {
    let line = source.field(index, "method");
    let mut methods = Vec::with_capacity(raw.len());
    for text in raw {
        match Method::from_bytes(text.to_ascii_uppercase().as_bytes()) {
            Ok(method) if is_known_method(&method) => methods.push(method),
            Ok(_) | Err(_) => {
                diagnostics.push(schema_error(
                    index,
                    "match.method",
                    line,
                    &format!("{text:?} is not one of the known HTTP methods"),
                ));
                *failed = true;
            }
        }
    }
    methods
}

/// Ergänzt einen Befund aus `host`/`path` um Regel, Feld und Zeile.
fn with_place(
    diagnostic: Diagnostic,
    index: usize,
    field: &str,
    line: Option<usize>,
) -> Diagnostic {
    let mut builder = Diagnostic::builder(diagnostic.code, diagnostic.severity)
        .why(format!("{}: {}", at(index, field, line), diagnostic.why))
        .title(diagnostic.title);
    if let Some(fix) = diagnostic.fix {
        builder = builder.fix(fix);
    }
    if let Some(docs) = diagnostic.docs {
        builder = builder.docs(docs);
    }
    builder.build()
}

fn parse_expiry(text: &str, session: SessionId) -> Option<Expiry> {
    match text {
        "never" => Some(Expiry::Never),
        "session" => Some(Expiry::Session(session)),
        stamp => humanitl_core::time::parse_rfc3339(stamp)
            .ok()
            .map(Expiry::At),
    }
}

#[derive(Debug, Serialize)]
struct OutFile {
    version: u32,
    rules: Vec<OutEntry>,
    /// Leer weggelassen, damit eine Datei ohne abgeschaltete Regel so aussieht
    /// wie bisher.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    disabled_bundled: Vec<String>,
}

/// Ein Eintrag der Liste `rules`: eine gelesene Regel oder ein Eintrag, der
/// sich nicht lesen ließ und so bleibt, wie er war.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum OutEntry {
    Rule(Box<OutRule>),
    Kept(Value),
}

#[derive(Debug, Serialize)]
#[allow(clippy::struct_excessive_bools)]
struct OutRule {
    id: String,
    action: Action,
    #[serde(rename = "match")]
    matcher: OutMatch,
    expires: String,
    stream: bool,
    allow_private: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_from: Option<String>,
    bundled: bool,
    /// Nur bei der Durchreichregel wahr; sonst weggelassen, damit eine
    /// gewöhnliche `rules.yaml` so aussieht wie bisher.
    #[serde(skip_serializing_if = "is_false")]
    passthrough_llm: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

/// Für `skip_serializing_if`: ein `false` steht nicht in der Datei.
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Serialize)]
struct OutMatch {
    host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    path_prefixes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    upgrade: Option<String>,
}

impl OutRule {
    fn from_rule(rule: &Rule) -> Self {
        Self {
            id: rule.id.to_string(),
            action: rule.action,
            matcher: OutMatch {
                host: rule.matcher.host.to_string(),
                method: rule
                    .matcher
                    .methods
                    .as_ref()
                    .map(|methods| methods.iter().map(|m| m.as_str().to_owned()).collect()),
                path: rule.matcher.path.as_ref().map(ToString::to_string),
                path_prefixes: rule.matcher.path_prefixes.clone(),
                scheme: rule.matcher.scheme.map(|s| s.as_str().to_owned()),
                port: rule.matcher.port,
                upgrade: rule.matcher.upgrade.map(|u| u.as_str().to_owned()),
            },
            expires: match rule.expires {
                Expiry::Never => "never".to_owned(),
                Expiry::Session(_) => "session".to_owned(),
                Expiry::At(at) => humanitl_core::time::rfc3339_secs(at),
            },
            stream: rule.stream,
            allow_private: rule.allow_private,
            created_from: rule.created_from.map(|flow| flow.to_string()),
            bundled: rule.bundled,
            passthrough_llm: rule.passthrough_llm,
            note: rule.note.clone(),
        }
    }
}
