//! `humanitl rules list|add|update|remove|reorder|dry-run|reload`: der Regelsatz
//! des Daemons, über den `Rules`-RPC.
//!
//! Jedes Unterkommando ist genau ein Aufruf (ADR-018). Was eine Regel ist und
//! ob sie gültig ist, entscheidet der Dienst; hier wird die Wire-Form gebaut,
//! die Antwort ausgerichtet und der Befund des Dienstes unverändert
//! weitergegeben — mit Zeile und Feld, so wie er kam. Eine zweite Regel-Engine
//! in der Kommandozeile gäbe es sonst zweimal, und sie liefen auseinander.
//!
//! # Was die Ausgabe behauptet
//!
//! Nur das, was in der Antwort steht (`backlog/CONVENTIONS.md` 4.13). `add`
//! zeigt die Zeile, die der Daemon danach führt, nicht die, die geschickt
//! wurde; `remove` meldet erst dann eine gelöschte Regel, wenn sie in der
//! Antwort wirklich fehlt; `reload` schreibt den Befund `RULES_011` des
//! Dienstes hin und nicht eine eigene Zusammenfassung; und wo der Daemon
//! nichts weiß, steht ein Strich.
//!
//! # Die Id einer neuen Regel
//!
//! `RulesResponse` trägt den ganzen Regelsatz, sagt aber nicht, welche Zeile
//! neu ist. Damit `add` die angelegte Regel benennen kann, ohne zu raten,
//! vergibt die Kommandozeile die Id vor dem Aufruf und sucht sie danach in der
//! Antwort. Der Vertrag lässt das zu (`rule_id` leer heißt „der Daemon
//! vergibt sie", nicht „nur der Daemon darf"), und eine doppelte Id lehnt der
//! Dienst mit `RULES_007` ab.

use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, RuleId, Severity};
use humanitl_ipc::client::Client;
use humanitl_ipc::v1;
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::cli::{RuleArgs, RulesCmd};
use crate::cmd::{Context, EXIT_ASK, EXIT_BLOCK, EXIT_OK, Failure, from_proto, status_diagnostic};
use crate::render::{diagnostic_block, diagnostic_json, table};

/// Die Spalten von `rules list` (`backlog/sprint-2.md`, HUM-065).
const HEADERS: [&str; 8] = [
    "POS", "ACTION", "HOST", "METHODS", "PATH", "EXPIRES", "ORIGIN", "ID",
];

/// Führt `humanitl rules <cmd>` aus.
///
/// # Errors
///
/// `DAEMON_001`, wenn kein Daemon antwortet, `CLI_004` bei einer Regel, die
/// die Kommandozeile nicht in die Wire-Form bringt, `IPC_005` bei einer Id,
/// die der Daemon nicht kennt, und sonst der Befund des Dienstes, zum Beispiel
/// `RULES_003` bei einem Host-Muster oder `RULES_010` bei einer
/// mitgelieferten Regel.
pub async fn run(ctx: &Context, cmd: &RulesCmd) -> Result<u8, Failure> {
    match cmd {
        RulesCmd::Test {
            url,
            method,
            upgrade,
        } => test(ctx, url, method.as_deref(), upgrade.as_deref()).await,
        RulesCmd::List { all } => list(ctx, *all).await,
        RulesCmd::Add { rule } => add(ctx, rule).await,
        RulesCmd::Update { id, rule } => update(ctx, id, rule).await,
        RulesCmd::Remove { id } => remove(ctx, id).await,
        RulesCmd::Reorder { id, position } => reorder(ctx, id, *position).await,
        RulesCmd::DryRun { rule, scan } => dry_run(ctx, rule, *scan).await,
        RulesCmd::Disable { id } => set_disabled(ctx, id, true).await,
        RulesCmd::Enable { id } => set_disabled(ctx, id, false).await,
        RulesCmd::Reload => reload(ctx).await,
    }
}

/// `rules list [--all]`.
async fn list(ctx: &Context, all: bool) -> Result<u8, Failure> {
    let response = call(ctx, v1::rules_request::Op::List(())).await?;
    warnings(ctx, &response);
    if ctx.render.is_json() {
        emit(ctx, &response, Vec::new());
        return Ok(EXIT_OK);
    }
    print_rules(ctx, &response.rules, all);
    Ok(EXIT_OK)
}

/// `rules add`.
async fn add(ctx: &Context, args: &RuleArgs) -> Result<u8, Failure> {
    let mut rule = rule_from_args(args, None)?;
    let id = RuleId::new().to_string();
    rule.rule_id.clone_from(&id);

    let response = call(ctx, v1::rules_request::Op::Add(rule)).await?;
    let added = find(&response, &id).ok_or_else(|| not_reported(&id, "adding"))?;
    warnings(ctx, &response);

    if ctx.render.is_json() {
        emit(ctx, &response, vec![("added", rule_json(added))]);
        return Ok(EXIT_OK);
    }
    print!("{}", table(&HEADERS, &[rule_row(added, Timestamp::now())]));
    Ok(EXIT_OK)
}

/// `rules update ID`.
async fn update(ctx: &Context, id: &str, args: &RuleArgs) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let before = call_on(&mut client, v1::rules_request::Op::List(())).await?;
    let base = find(&before, id).ok_or_else(|| unknown_rule(id))?.clone();

    let rule = rule_from_args(args, Some(&base))?;
    let response = call_on(&mut client, v1::rules_request::Op::Update(rule)).await?;
    let changed = find(&response, id).ok_or_else(|| not_reported(id, "changing"))?;
    warnings(ctx, &response);

    if ctx.render.is_json() {
        emit(ctx, &response, vec![("updated", rule_json(changed))]);
        return Ok(EXIT_OK);
    }
    print!(
        "{}",
        table(&HEADERS, &[rule_row(changed, Timestamp::now())])
    );
    Ok(EXIT_OK)
}

/// `rules remove ID`.
///
/// Erst nachsehen, dann löschen: ein Daemon, der eine unbekannte Id
/// stillschweigend hinnimmt, dürfte sonst als „gelöscht" gemeldet werden,
/// obwohl nie etwas da war.
async fn remove(ctx: &Context, id: &str) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let before = call_on(&mut client, v1::rules_request::Op::List(())).await?;
    let target = find(&before, id).ok_or_else(|| unknown_rule(id))?.clone();

    let response = call_on(&mut client, v1::rules_request::Op::Remove(id.to_owned())).await?;
    if let Some(still) = find(&response, id) {
        return Err(still_there(still));
    }
    warnings(ctx, &response);

    if ctx.render.is_json() {
        emit(ctx, &response, vec![("removed", rule_json(&target))]);
        return Ok(EXIT_OK);
    }
    ctx.render.line(&format!("removed {id}"));
    Ok(EXIT_OK)
}

/// `rules disable ID` und `rules enable ID`.
///
/// Nur für mitgelieferte Regeln: sie gehören nicht dem Nutzer und lassen sich
/// nicht löschen (`RULES_010`), aber abschalten. Der Zustand steht in der
/// `rules.yaml` des Nutzers als Liste `disabled_bundled` und überlebt eine neue
/// Fassung von `rules/default.yaml` (HUM-038).
async fn set_disabled(ctx: &Context, id: &str, disabled: bool) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let before = call_on(&mut client, v1::rules_request::Op::List(())).await?;
    find(&before, id).ok_or_else(|| unknown_rule(id))?;

    let response = call_on(
        &mut client,
        v1::rules_request::Op::SetDisabled(v1::rules_request::SetDisabled {
            rule_id: id.to_owned(),
            disabled,
        }),
    )
    .await?;
    warnings(ctx, &response);

    let changed = find(&response, id).ok_or_else(|| unknown_rule(id))?.clone();
    if ctx.render.is_json() {
        emit(ctx, &response, vec![("changed", rule_json(&changed))]);
        return Ok(EXIT_OK);
    }
    ctx.render.line(&format!(
        "{} {id}",
        if disabled { "disabled" } else { "enabled" }
    ));
    print!(
        "{}",
        table(&HEADERS, &[rule_row(&changed, Timestamp::now())])
    );
    Ok(EXIT_OK)
}

/// `rules reorder ID POSITION`.
///
/// Der Vertrag kennt nur die vollständige Reihenfolge (`Reorder
/// .rule_ids_in_order`); die eine verschobene Regel wird deshalb hier in die
/// Liste eingesetzt, die der Daemon gerade gemeldet hat.
async fn reorder(ctx: &Context, id: &str, position: u32) -> Result<u8, Failure> {
    let mut client = ctx.connect().await?;
    let before = call_on(&mut client, v1::rules_request::Op::List(())).await?;
    let target = find(&before, id).ok_or_else(|| unknown_rule(id))?.clone();
    if target.bundled {
        // Der Dienst sortiert mitgelieferte Regeln nicht mit und meldet dabei
        // auch nichts. Ohne diese Prüfung stünde hinterher eine Zeile da, die
        // eine Bewegung behauptet, die es nicht gab.
        return Err(bundled_immutable(&target, "moved"));
    }

    let order = order_with(&before.rules, &target, position);
    let response = call_on(
        &mut client,
        v1::rules_request::Op::Reorder(v1::rules_request::Reorder {
            rule_ids_in_order: order,
        }),
    )
    .await?;
    let moved = find(&response, id).ok_or_else(|| not_reported(id, "moving"))?;
    warnings(ctx, &response);

    if ctx.render.is_json() {
        emit(ctx, &response, vec![("moved", rule_json(moved))]);
        return Ok(EXIT_OK);
    }
    if moved.position != position {
        ctx.render.note(&format!(
            "the background service keeps {id} at position {}, not {position}",
            moved.position
        ));
    }
    print!("{}", table(&HEADERS, &[rule_row(moved, Timestamp::now())]));
    Ok(EXIT_OK)
}

/// `rules dry-run`.
async fn dry_run(ctx: &Context, args: &RuleArgs, scan: u32) -> Result<u8, Failure> {
    let rule = rule_from_args(args, None)?;
    let response = call(
        ctx,
        v1::rules_request::Op::DryRun(v1::rules_request::DryRun {
            rule: Some(rule),
            limit: scan,
        }),
    )
    .await?;
    warnings(ctx, &response);

    let scanned = response.dry_run_scanned;
    let hits = response.dry_run_matches.len();
    if ctx.render.is_json() {
        emit(
            ctx,
            &response,
            vec![
                ("scanned", json!(scanned)),
                (
                    "matches",
                    Value::Array(
                        response
                            .dry_run_matches
                            .iter()
                            .map(crate::cmd::flows::summary_json)
                            .collect(),
                    ),
                ),
            ],
        );
        return Ok(EXIT_OK);
    }

    ctx.render.line(&format!(
        "{hits} of {scanned} recorded requests would have matched this rule"
    ));
    if scanned == 0 {
        ctx.render
            .note("the background service has no recorded requests to scan");
    }
    if !response.dry_run_matches.is_empty() {
        // Dieselbe Breite der Spalte `ID` wie in `flows list`: gemessen an
        // der Menge, in der `flows show` ein Ende nachschlägt (HUM-316).
        let mut client = ctx.connect().await?;
        let searched = crate::cmd::flows::search_set(&mut client).await?;
        crate::cmd::flows::print_flows(&response.dry_run_matches, &searched);
    }
    ctx.render
        .note("a match is not a decision: another rule may match first");
    Ok(EXIT_OK)
}

/// `rules reload`.
///
/// Was sich geändert hat, sagt der Daemon mit `RULES_011`; die Kommandozeile
/// schreibt seinen Befund hin und zählt nicht selbst nach.
async fn reload(ctx: &Context) -> Result<u8, Failure> {
    let response = call(ctx, v1::rules_request::Op::Reload(())).await?;
    if ctx.render.is_json() {
        emit(ctx, &response, Vec::new());
        return Ok(EXIT_OK);
    }
    if response.diagnostics.is_empty() {
        ctx.render.line(&format!(
            "the background service answered without a report of what changed; the rule set has {} rules",
            response.rules.len()
        ));
        return Ok(EXIT_OK);
    }
    for wire in &response.diagnostics {
        print!("{}", wire_block(wire));
    }
    Ok(EXIT_OK)
}

/// Verbindet sich und schickt eine Operation.
async fn call(ctx: &Context, op: v1::rules_request::Op) -> Result<v1::RulesResponse, Failure> {
    let mut client = ctx.connect().await?;
    call_on(&mut client, op).await
}

/// Schickt eine Operation über eine bestehende Verbindung.
///
/// Ein Fehlerbefund in der Antwort wird zum [`Failure`]: der Aufruf hat dann
/// nichts bewirkt, und der Exit-Code folgt dem Code des Befunds.
async fn call_on(
    client: &mut Client,
    op: v1::rules_request::Op,
) -> Result<v1::RulesResponse, Failure> {
    let response = client
        .rules(v1::RulesRequest { op: Some(op) })
        .await
        .map(tonic::Response::into_inner)
        .map_err(|status| Failure::new(status_diagnostic(&status, "Rules")))?;
    match first_error(&response) {
        Some(diagnostic) => Err(Failure::new(diagnostic)),
        None => Ok(response),
    }
}

/// Der erste Befund der Antwort, der den Aufruf hat scheitern lassen.
fn first_error(response: &v1::RulesResponse) -> Option<Diagnostic> {
    let wire = response
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.severity >= v1::Severity::Error as i32)?;
    Some(from_proto(wire).unwrap_or_else(|| unknown_diagnostic(wire)))
}

/// Die Befunde der Antwort, die kein Fehler sind, als Hinweis.
fn warnings(ctx: &Context, response: &v1::RulesResponse) {
    for wire in &response.diagnostics {
        if wire.severity < v1::Severity::Error as i32 {
            ctx.render.note(wire_block(wire).trim_end());
        }
    }
}

/// Ein Befund der Leitung als Block.
pub(crate) fn wire_block(wire: &v1::Diagnostic) -> String {
    from_proto(wire).map_or_else(
        || {
            format!(
                "{}[{}]: {}\n  why: {}\n",
                severity_word(wire.severity),
                wire.code,
                wire.title,
                crate::render::one_line(&wire.why)
            )
        },
        |diagnostic| diagnostic_block(&diagnostic),
    )
}

/// Der JSON-Wert einer Antwort, plus die Felder des Unterkommandos.
fn emit(ctx: &Context, response: &v1::RulesResponse, extra: Vec<(&str, Value)>) {
    let mut value = json!({
        "rules": response.rules.iter().map(rule_json).collect::<Vec<Value>>(),
        "diagnostics": response
            .diagnostics
            .iter()
            .map(wire_json)
            .collect::<Vec<Value>>(),
    });
    if let Some(object) = value.as_object_mut() {
        for (key, item) in extra {
            object.insert((*key).to_owned(), item);
        }
    }
    ctx.render.value(&value);
}

/// Ein Befund der Leitung als JSON.
pub(crate) fn wire_json(wire: &v1::Diagnostic) -> Value {
    from_proto(wire).map_or_else(
        || {
            json!({
                "code": wire.code,
                "severity": severity_word(wire.severity),
                "title": wire.title,
                "why": wire.why,
            })
        },
        |diagnostic| diagnostic_json(&diagnostic),
    )
}

/// Das Wort zu einer Stufe der Leitung.
fn severity_word(severity: i32) -> &'static str {
    match severity {
        1 => "info",
        2 => "warning",
        4 => "blocking",
        _ => "error",
    }
}

/// Die Regel mit dieser Id in der Antwort.
fn find<'a>(response: &'a v1::RulesResponse, id: &str) -> Option<&'a v1::Rule> {
    response.rules.iter().find(|rule| rule.rule_id == id)
}

/// Was `rules list` zeigt und was es verschweigt.
///
/// Der Aufbau ist eine reine Funktion, damit die Tests ihn ganz sehen und
/// nicht nur einen Teilschritt davon. `print_rules` schreibt danach nur noch,
/// was hier steht.
struct RulesView {
    /// Die Zeilen der Tabelle, schon gerendert. Leer heißt: keine Tabelle.
    rows: Vec<Vec<String>>,
    /// Die Zeilen unter der Tabelle, in dieser Reihenfolge.
    notes: Vec<String>,
}

/// Die verborgenen Regeln, gezählt nach dem, was sie noch tun.
///
/// Jede verborgene Regel fällt in genau einen Topf. Nur so stimmt die Summe
/// mit dem überein, was `--all` zusätzlich zeigt, und genau das prüft ein
/// Test: eine Fußzeile, die eine Regel doppelt zählt, nennt eine Zahl, die
/// niemand nachrechnen kann.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Hidden {
    /// Mitgeliefert, gültig, nicht abgeschaltet: entscheidet mit.
    bundled: usize,
    /// Die Durchreiche zum Sprachmodell, gültig und an.
    passthrough: usize,
    /// Vom Nutzer abgeschaltet (`disabled_bundled`): entscheidet nichts.
    switched_off: usize,
    /// Abgelaufen: entscheidet nichts mehr.
    expired: usize,
}

impl Hidden {
    /// Wie viele Regeln die Tabelle nicht zeigt.
    const fn total(self) -> usize {
        self.bundled + self.passthrough + self.switched_off + self.expired
    }

    /// Der Satz unter der Tabelle. `None`, wenn nichts fehlt.
    ///
    /// Mitgeliefert und Durchreiche stehen getrennt, weil sie Verschiedenes
    /// tun: die einen blocken und fragen, die andere ist der erklärte
    /// Seitenkanal zum Sprachmodell (BACKLOG.md 4.2). Was abgeschaltet oder
    /// abgelaufen ist, steht nicht unter „gilt auch": eine Zeile, die eine
    /// abgeschaltete Regel für wirksam erklärt, wäre derselbe Fehler, den
    /// diese Fußzeile beheben soll (`backlog/CONVENTIONS.md` 4.13).
    fn note(self) -> Option<String> {
        if self.total() == 0 {
            return None;
        }

        let mut applies = Vec::new();
        if self.bundled > 0 {
            applies.push(plural(self.bundled, "bundled"));
        }
        if self.passthrough > 0 {
            applies.push(plural(self.passthrough, "passthrough"));
        }

        let mut parts = Vec::new();
        if !applies.is_empty() {
            let verb = if self.bundled + self.passthrough == 1 {
                "applies"
            } else {
                "apply"
            };
            let list = join_and(&applies);
            parts.push(format!("{list} also {verb}"));
        }
        if self.switched_off > 0 {
            let verb = if self.switched_off == 1 { "is" } else { "are" };
            let count = plural(self.switched_off, "");
            parts.push(format!("{count} {verb} switched off"));
        }
        if self.expired > 0 {
            let verb = if self.expired == 1 { "has" } else { "have" };
            let count = plural(self.expired, "");
            parts.push(format!("{count} {verb} expired"));
        }
        let text = parts.join(", ");
        Some(format!("{text}; humanitl rules list --all shows them"))
    }
}

/// Die Tabelle der Regeln, gefiltert wie `--all` es sagt, samt Fußzeile.
///
/// Was der Filter wegnimmt, wird gezählt und darunter genannt. Die Hilfe des
/// Unterkommandos verspricht die Regeln „in the order in which they are
/// evaluated"; eine Tabelle mit einer Zeile, die über zehn mitgelieferte
/// Regeln und die Durchreiche zum Sprachmodell schweigt, hielte das nicht ein
/// (`backlog/CONVENTIONS.md` 4.13). Gezählt wird in derselben Antwort, die
/// schon da ist, also ohne zweiten Aufruf.
fn rules_view(rules: &[v1::Rule], all: bool, now: Timestamp) -> RulesView {
    let shown: Vec<&v1::Rule> = rules
        .iter()
        .filter(|rule| in_table(rule, all, now))
        .collect();
    let counts = hidden_counts(rules, all, now);

    let mut notes = Vec::new();
    if shown.is_empty() {
        notes.push(
            if all {
                "no rules"
            } else {
                "no rules of your own"
            }
            .to_owned(),
        );
    }
    notes.extend(counts.note());

    RulesView {
        rows: shown.iter().map(|rule| rule_row(rule, now)).collect(),
        notes,
    }
}

/// Steht die Regel in der Tabelle?
///
/// Die eine Stelle, die den Filter kennt. Weil [`hidden_counts`] dieselbe
/// Frage negiert stellt, kann keine Regel in beiden Töpfen landen und keine
/// in gar keinem.
fn in_table(rule: &v1::Rule, all: bool, now: Timestamp) -> bool {
    all || (!rule.bundled && !is_expired(rule, now))
}

/// Zählt, was die Tabelle nicht zeigt.
///
/// Die Reihenfolge der Prüfung ist festgelegt, damit jede verborgene Regel
/// genau einmal zählt: abgelaufen, dann abgeschaltet, dann Durchreiche, dann
/// mitgeliefert. Abgelaufen steht vorn, weil eine abgelaufene Regel auch dann
/// nichts mehr entscheidet, wenn jemand sie wieder anschaltet; abgeschaltet
/// vor den beiden letzten, weil `disabled` sagt, dass die Regel nicht gilt,
/// und nicht, was sie täte.
fn hidden_counts(rules: &[v1::Rule], all: bool, now: Timestamp) -> Hidden {
    let mut counts = Hidden::default();
    for rule in rules.iter().filter(|rule| !in_table(rule, all, now)) {
        if is_expired(rule, now) {
            counts.expired += 1;
        } else if rule.disabled {
            counts.switched_off += 1;
        } else if rule.passthrough_llm {
            counts.passthrough += 1;
        } else {
            counts.bundled += 1;
        }
    }
    counts
}

/// Schreibt, was [`rules_view`] aufgebaut hat.
fn print_rules(ctx: &Context, rules: &[v1::Rule], all: bool) {
    let view = rules_view(rules, all, Timestamp::now());
    if !view.rows.is_empty() {
        print!("{}", table(&HEADERS, &view.rows));
    }
    for note in &view.notes {
        ctx.render.note(note);
    }
}

/// `1 bundled rule`, `10 bundled rules`, mit leerem `what` `1 rule`.
fn plural(count: usize, what: &str) -> String {
    let kind = if what.is_empty() {
        String::new()
    } else {
        format!("{what} ")
    };
    if count == 1 {
        format!("1 {kind}rule")
    } else {
        format!("{count} {kind}rules")
    }
}

/// `a`, `a and b`, `a, b and c`.
fn join_and(parts: &[String]) -> String {
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, head)) => format!("{} and {last}", head.join(", ")),
    }
}

/// Eine Zeile der Regel-Tabelle.
///
/// Schema und Port stehen im Feld `HOST`, wie sie in einer URL stünden, und
/// ein `websocket`-Upgrade als `ws` hinter den Methoden: die acht Spalten der
/// Spezifikation dürfen nicht dazu führen, dass zwei verschiedene Regeln
/// gleich aussehen.
fn rule_row(rule: &v1::Rule, now: Timestamp) -> Vec<String> {
    let matcher = rule.matcher.clone().unwrap_or_default();
    vec![
        if rule.position == 0 {
            "-".to_owned()
        } else {
            rule.position.to_string()
        },
        action_name(rule.action).to_owned(),
        host_cell(&matcher),
        methods_cell(&matcher),
        path_cell(&matcher),
        expires_cell(rule, now),
        if rule.disabled {
            format!("{} (off)", origin(rule))
        } else {
            origin(rule).to_owned()
        },
        rule.rule_id.clone(),
    ]
}

/// Das Ziel einer Regel, wie es in einer URL stünde.
fn host_cell(matcher: &v1::RuleMatcher) -> String {
    let scheme = scheme_name(matcher.scheme);
    let head = if scheme.is_empty() {
        String::new()
    } else {
        format!("{scheme}://")
    };
    let tail = if matcher.port == 0 {
        String::new()
    } else {
        format!(":{}", matcher.port)
    };
    format!("{head}{}{tail}", matcher.host)
}

/// Der Pfad einer Regel, dahinter ihre Pfadpräfixe, wie `rules.yaml` sie
/// schreibt; `*` nur ohne beide. Eine Regel auf einen einzigen Pfad läse sich
/// sonst wie eine auf den ganzen Host (GitHub #360).
fn path_cell(matcher: &v1::RuleMatcher) -> String {
    let parts: Vec<&str> = std::iter::once(matcher.path.as_str())
        .filter(|path| !path.is_empty())
        .chain(matcher.path_prefixes.iter().map(String::as_str))
        .collect();
    if parts.is_empty() {
        "*".to_owned()
    } else {
        parts.join(",")
    }
}

/// Die Methoden einer Regel, mit dem Upgrade dahinter.
fn methods_cell(matcher: &v1::RuleMatcher) -> String {
    let mut cell = if matcher.methods.is_empty() {
        "*".to_owned()
    } else {
        method_names(&matcher.methods).join(",")
    };
    if matcher.upgrade == v1::Upgrade::Websocket as i32 {
        cell.push_str(" ws");
    }
    cell
}

/// Die Gültigkeit einer Regel, mit dem Vermerk, wenn sie vorbei ist.
fn expires_cell(rule: &v1::Rule, now: Timestamp) -> String {
    match expiry_of(rule) {
        None | Some(v1::rule_expiry::Expiry::Never(())) => "never".to_owned(),
        Some(v1::rule_expiry::Expiry::Session(())) => "session".to_owned(),
        Some(v1::rule_expiry::Expiry::At(at)) => {
            let text = local_time(at.seconds);
            if is_expired(rule, now) {
                format!("{text} (expired)")
            } else {
                text
            }
        }
    }
}

/// Ob die Regel abgelaufen ist. Ohne Zeitpunkt läuft sie nie ab.
fn is_expired(rule: &v1::Rule, now: Timestamp) -> bool {
    match expiry_of(rule) {
        Some(v1::rule_expiry::Expiry::At(at)) => at.seconds <= now.as_second(),
        _ => false,
    }
}

/// Ein Zeitpunkt als lokale Zeit, oder `-`.
fn local_time(seconds: i64) -> String {
    crate::render::local_time(seconds, "%Y-%m-%d %H:%M:%S")
}

/// Die Gültigkeit einer Regel, soweit sie eine trägt.
fn expiry_of(rule: &v1::Rule) -> Option<&v1::rule_expiry::Expiry> {
    rule.expires
        .as_ref()
        .and_then(|wrapper| wrapper.expiry.as_ref())
}

/// Aus welcher der drei Gruppen die Regel stammt.
///
/// Der Vertrag führt die Herkunft nicht als eigenes Feld: `bundled` und
/// `expires` sagen sie schon (`humanitl_ipc::convert::stored_rule_to_proto`).
fn origin(rule: &v1::Rule) -> &'static str {
    if rule.bundled {
        return "bundled";
    }
    match expiry_of(rule) {
        Some(v1::rule_expiry::Expiry::Session(())) => "session",
        _ => "user",
    }
}

/// Eine Regel als JSON, mit jedem Feld, das über die Leitung kam.
///
/// Der Host steht so da, wie die Regel ihn führt (A-Label bei einem
/// internationalisierten Namen); für Augen ist die Tabelle da.
pub(crate) fn rule_json(rule: &v1::Rule) -> Value {
    let matcher = rule.matcher.clone().unwrap_or_default();
    json!({
        "rule_id": rule.rule_id,
        "position": rule.position,
        "action": action_name(rule.action),
        "origin": origin(rule),
        "bundled": rule.bundled,
        "passthrough": rule.passthrough_llm,
        "host": matcher.host,
        "methods": method_names(&matcher.methods),
        "path": matcher.path,
        "scheme": scheme_name(matcher.scheme),
        "port": matcher.port,
        "upgrade": upgrade_name(matcher.upgrade),
        "expires": expires_json(rule),
        "expired": is_expired(rule, Timestamp::now()),
        "note": rule.note,
        "stream": rule.stream,
        "allow_private": rule.allow_private,
        "disabled": rule.disabled,
        "hit_count": rule.hit_count,
        "created_at": rule.created_at.as_ref().map(|at| at.seconds),
        "created_from_flow_id": rule.created_from_flow_id,
    })
}

/// Die Gültigkeit einer Regel als JSON.
fn expires_json(rule: &v1::Rule) -> Value {
    match expiry_of(rule) {
        None | Some(v1::rule_expiry::Expiry::Never(())) => json!({ "kind": "never" }),
        Some(v1::rule_expiry::Expiry::Session(())) => json!({ "kind": "session" }),
        Some(v1::rule_expiry::Expiry::At(at)) => json!({
            "kind": "at",
            "epoch_seconds": at.seconds,
        }),
    }
}

/// Der Name einer Aktion, klein geschrieben.
fn action_name(action: i32) -> &'static str {
    match v1::RuleAction::try_from(action).unwrap_or(v1::RuleAction::Unspecified) {
        v1::RuleAction::Allow => "allow",
        v1::RuleAction::Block => "block",
        v1::RuleAction::Ask => "ask",
        v1::RuleAction::Redact => "redact",
        v1::RuleAction::Unspecified => "-",
    }
}

/// Die Namen der Methoden einer Bedingung.
fn method_names(methods: &[i32]) -> Vec<String> {
    methods
        .iter()
        .map(|raw| {
            v1::Method::try_from(*raw)
                .unwrap_or(v1::Method::Unspecified)
                .as_str_name()
                .trim_start_matches("METHOD_")
                .to_owned()
        })
        .collect()
}

/// Der Name eines Schemas; leer, wenn die Regel keines verlangt.
fn scheme_name(scheme: i32) -> &'static str {
    match v1::Scheme::try_from(scheme).unwrap_or(v1::Scheme::Unspecified) {
        v1::Scheme::Http => "http",
        v1::Scheme::Https => "https",
        v1::Scheme::Ws => "ws",
        v1::Scheme::Wss => "wss",
        v1::Scheme::Unspecified => "",
    }
}

/// Der Name eines Upgrades.
fn upgrade_name(upgrade: i32) -> &'static str {
    match v1::Upgrade::try_from(upgrade).unwrap_or(v1::Upgrade::Unspecified) {
        v1::Upgrade::Websocket => "websocket",
        v1::Upgrade::None | v1::Upgrade::Unspecified => "none",
    }
}

/// Baut die Wire-Form einer Regel aus den Flags.
///
/// Mit `base` werden nur die genannten Felder ersetzt (`update`); ohne `base`
/// entsteht eine neue Regel, und `--action` und `--host` müssen dabei sein.
/// Geprüft wird hier nur, was die Wire-Form überhaupt tragen kann; ob das
/// Host-Muster gültig ist und ob der Pfad übersetzbar ist, sagt der Daemon.
pub(crate) fn rule_from_args(
    args: &RuleArgs,
    base: Option<&v1::Rule>,
) -> Result<v1::Rule, Failure> {
    let mut rule = base.cloned().unwrap_or_default();
    let mut matcher = rule.matcher.clone().unwrap_or_default();

    match args.action.as_deref() {
        Some(action) => rule.action = action_from_name(action)? as i32,
        None if base.is_none() => {
            return Err(missing("--action", "allow, block, ask or redact"));
        }
        None => {}
    }
    match args.host.as_deref() {
        Some(host) => host.clone_into(&mut matcher.host),
        None if base.is_none() => {
            return Err(missing(
                "--host",
                "a label glob such as **.github.com, or ip:ADDRESS or cidr:ADDRESS/LEN",
            ));
        }
        None => {}
    }

    if !args.method.is_empty() {
        let mut methods = Vec::with_capacity(args.method.len());
        for name in &args.method {
            methods.push(method_from_name(name)? as i32);
        }
        matcher.methods = methods;
    }
    if let Some(path) = args.path.as_deref() {
        path.clone_into(&mut matcher.path);
    }
    if let Some(scheme) = args.scheme.as_deref() {
        matcher.scheme = scheme_from_name(scheme)? as i32;
    }
    if let Some(port) = args.port {
        matcher.port = u32::from(port);
    }
    if let Some(upgrade) = args.upgrade.as_deref() {
        matcher.upgrade = upgrade_from_name(upgrade)? as i32;
    }
    if let Some(expires) = args.expires.as_deref() {
        rule.expires = Some(expiry_from_text(expires)?);
    }
    if let Some(note) = args.note.as_deref() {
        note.clone_into(&mut rule.note);
    }
    if let Some(allow_private) = args.allow_private {
        rule.allow_private = allow_private;
    }
    if let Some(position) = args.position {
        rule.position = position;
    }

    rule.matcher = Some(matcher);
    Ok(rule)
}

/// Die Aktion zu ihrem Namen.
fn action_from_name(name: &str) -> Result<v1::RuleAction, Failure> {
    match name {
        "allow" => Ok(v1::RuleAction::Allow),
        "block" => Ok(v1::RuleAction::Block),
        "ask" => Ok(v1::RuleAction::Ask),
        "redact" => Ok(v1::RuleAction::Redact),
        other => Err(bad_value("--action", other, "allow, block, ask or redact")),
    }
}

/// Die Methode zu ihrem Namen.
///
/// Groß- und Kleinschreibung ist gleich; `clap` lässt nur die neun Methoden
/// aus [`crate::cli::RULE_METHODS`] durch, und `METHOD_OTHER` ist keine davon.
fn method_from_name(name: &str) -> Result<v1::Method, Failure> {
    match name.to_ascii_uppercase().as_str() {
        "GET" => Ok(v1::Method::Get),
        "HEAD" => Ok(v1::Method::Head),
        "POST" => Ok(v1::Method::Post),
        "PUT" => Ok(v1::Method::Put),
        "PATCH" => Ok(v1::Method::Patch),
        "DELETE" => Ok(v1::Method::Delete),
        "OPTIONS" => Ok(v1::Method::Options),
        "CONNECT" => Ok(v1::Method::Connect),
        "TRACE" => Ok(v1::Method::Trace),
        other => Err(bad_value(
            "--method",
            other,
            &crate::cli::RULE_METHODS.join(", "),
        )),
    }
}

/// Das Schema zu seinem Namen.
fn scheme_from_name(name: &str) -> Result<v1::Scheme, Failure> {
    match name {
        "http" => Ok(v1::Scheme::Http),
        "https" => Ok(v1::Scheme::Https),
        "ws" => Ok(v1::Scheme::Ws),
        "wss" => Ok(v1::Scheme::Wss),
        other => Err(bad_value("--scheme", other, "http, https, ws or wss")),
    }
}

/// Das Upgrade zu seinem Namen.
fn upgrade_from_name(name: &str) -> Result<v1::Upgrade, Failure> {
    match name {
        "none" => Ok(v1::Upgrade::None),
        "websocket" => Ok(v1::Upgrade::Websocket),
        other => Err(bad_value("--upgrade", other, "none or websocket")),
    }
}

/// Die Gültigkeit zu ihrem Text: `never`, `session` oder ein Zeitpunkt.
fn expiry_from_text(text: &str) -> Result<v1::RuleExpiry, Failure> {
    let expiry = match text {
        "never" => v1::rule_expiry::Expiry::Never(()),
        "session" => v1::rule_expiry::Expiry::Session(()),
        other => {
            let at = humanitl_core::time::parse_rfc3339(other).map_err(|error| {
                Failure::new(
                    Diagnostic::builder(codes::CLI_004, Severity::Error)
                        .why(format!(
                            "--expires {other:?} is neither never nor session nor a point in \
                             time in RFC 3339: {error}"
                        ))
                        .fix(FixAction::CopyCommand(
                            "humanitl rules add --expires 2026-12-31T23:59:59Z".to_owned(),
                        ))
                        .build(),
                )
            })?;
            let (seconds, nanos) = humanitl_core::time::unix_parts(at);
            v1::rule_expiry::Expiry::At(prost_types::Timestamp {
                seconds,
                nanos: i32::try_from(nanos).unwrap_or(0),
            })
        }
    };
    Ok(v1::RuleExpiry {
        expiry: Some(expiry),
    })
}

/// Die vollständige Reihenfolge, in der die Regel an ihrem neuen Platz steht.
///
/// Eine Position zählt nur innerhalb der Gruppe der Regel (Sitzung, dauerhaft,
/// mitgeliefert; `proto/humanitl/v1/rules.proto`). Mitgelieferte Regeln stehen
/// nicht in der Liste: sie werden nicht sortiert.
fn order_with(rules: &[v1::Rule], target: &v1::Rule, position: u32) -> Vec<String> {
    let group = origin(target);
    let mut out = Vec::with_capacity(rules.len());
    for current in ["session", "user"] {
        let mut ids: Vec<String> = rules
            .iter()
            .filter(|rule| !rule.bundled && origin(rule) == current)
            .map(|rule| rule.rule_id.clone())
            .collect();
        if current == group {
            ids.retain(|id| id != &target.rule_id);
            let at = usize::try_from(position.saturating_sub(1))
                .unwrap_or(usize::MAX)
                .min(ids.len());
            ids.insert(at, target.rule_id.clone());
        }
        out.append(&mut ids);
    }
    out
}

/// Ein Flag, das für diesen Aufruf gebraucht wird und fehlt.
fn missing(flag: &str, expected: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Error)
            .why(format!("{flag} is missing; it takes {expected}"))
            .fix(FixAction::CopyCommand(
                "humanitl rules add --help".to_owned(),
            ))
            .build(),
    )
}

/// Ein Wert, den die Wire-Form nicht kennt.
fn bad_value(flag: &str, value: &str, expected: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Error)
            .why(format!("{flag} {value:?} is not one of {expected}"))
            .fix(FixAction::CopyCommand(
                "humanitl rules add --help".to_owned(),
            ))
            .build(),
    )
}

/// Eine Id, die der Regelsatz des Daemons nicht führt.
fn unknown_rule(id: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::IPC_005, Severity::Error)
            .why(format!(
                "the background service has no rule {id}; humanitl rules list --all shows the ids it has"
            ))
            .fix(FixAction::CopyCommand(
                "humanitl rules list --all".to_owned(),
            ))
            .build(),
    )
}

/// Eine mitgelieferte Regel, die sich nicht ändern lässt.
fn bundled_immutable(rule: &v1::Rule, what: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::RULES_010, Severity::Error)
            .why(format!(
                "the rule {} is bundled and cannot be {what}; add your own rule with the same \
                 matcher in front of it instead",
                rule.rule_id
            ))
            .fix(FixAction::CopyCommand(format!(
                "humanitl rules add --action ask --host {} --position 1",
                rule.matcher
                    .as_ref()
                    .map_or("HOST", |matcher| matcher.host.as_str())
            )))
            .build(),
    )
}

/// Eine Regel, die nach dem Löschen noch im Regelsatz steht.
fn still_there(rule: &v1::Rule) -> Failure {
    if rule.bundled {
        return bundled_immutable(rule, "removed");
    }
    Failure::new(
        Diagnostic::builder(codes::CLI_001, Severity::Error)
            .why(format!(
                "the background service still lists the rule {} after removing it",
                rule.rule_id
            ))
            .build(),
    )
}

/// Eine Regel, die der Daemon nach der Änderung nicht mehr nennt.
fn not_reported(id: &str, what: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_001, Severity::Error)
            .why(format!(
                "the background service answered {what} the rule {id} without listing it; nothing is claimed \
                 about it, humanitl rules list --all shows what there is"
            ))
            .fix(FixAction::CopyCommand(
                "humanitl rules list --all".to_owned(),
            ))
            .build(),
    )
}

/// Ein Befund der Leitung, dessen Code dieses Binary nicht kennt.
fn unknown_diagnostic(wire: &v1::Diagnostic) -> Diagnostic {
    Diagnostic::builder(codes::CLI_001, Severity::Error)
        .why(format!(
            "the background service reported {}: {}",
            wire.code,
            crate::render::one_line(&wire.why)
        ))
        .build()
}

/// `rules test URL [--method M] [--upgrade websocket]`.
///
/// Ausgewertet wird im Daemon, mit derselben Engine wie im Proxy-Pfad
/// (ADR-018): Eine zweite Auswertung in der Kommandozeile könnte anders
/// antworten als die, die wirklich entscheidet, und dann wäre dieses Kommando
/// genau dort falsch, wo es gebraucht wird.
///
/// Der Exit-Code trägt das Verdikt (CONVENTIONS 3.8), damit ein Skript ihn
/// lesen kann, ohne die Zeile zu zerlegen: `allow` 0, `block` 10, `ask` und
/// `redact` 11. Er läuft nicht über [`crate::cmd::exit_code`] -- der bildet
/// Befunde ab, und ein Verdikt ist keiner.
async fn test(
    ctx: &Context,
    url: &str,
    method: Option<&str>,
    upgrade: Option<&str>,
) -> Result<u8, Failure> {
    let probe = v1::rules_request::Test {
        // Ohne `--method` gilt `GET`: `METHOD_UNSPECIFIED` lehnt der Daemon
        // mit `IPC_005` ab, und eine Probe ohne Methode gibt es nicht.
        method: match method {
            Some(name) => method_from_name(name)? as i32,
            None => v1::Method::Get as i32,
        },
        // Roh, wie sie der Mensch geschrieben hat. Die Normalisierung -- Punycode,
        // Punkt am Ende, Groß- und Kleinschreibung -- gehört dem Daemon; eine
        // zweite hier antwortete früher oder später anders als die erste.
        url: probe_url(url)?.to_owned(),
        upgrade: match upgrade {
            Some(_) => v1::Upgrade::Websocket as i32,
            None => v1::Upgrade::Unspecified as i32,
        },
    };
    let response = call(ctx, v1::rules_request::Op::Test(probe)).await?;
    warnings(ctx, &response);
    let result = response.test.clone().ok_or_else(no_verdict)?;

    let verdict = action_name(result.action);
    // Gesucht wird nur, wenn getroffen wurde: Sonst trüge `--json` Herkunft und
    // Position einer Regel, während die Zeile daneben `rule: none` sagt.
    let rule = result
        .matched
        .then(|| {
            response
                .rules
                .iter()
                .find(|rule| !result.rule_id.is_empty() && rule.rule_id == result.rule_id)
        })
        .flatten();
    let exit = verdict_exit(result.action)?;

    if ctx.render.is_json() {
        ctx.render.value(&json!({
            "verdict": verdict,
            "matched": result.matched,
            "rule_id": result.rule_id,
            "origin": rule.map(origin),
            "position": result.position,
            // `null`, wenn die Regel zur Antwort fehlt: Dasselbe „unbekannt",
            // das `origin` daneben schon sagt, und nicht das Wort `false`.
            "passthrough": rule.map(|rule| rule.passthrough_llm),
        }));
        return Ok(exit);
    }

    ctx.render.line(&format!("verdict: {verdict}"));
    ctx.render.line(&rule_line(&result, rule, verdict));
    Ok(exit)
}

/// Der Exit-Code zu einem Verdikt, oder ein Befund.
///
/// `allow` 0, `block` 10, `ask` und `redact` 11 (CONVENTIONS 3.8); `redact`
/// wird heute gehalten wie ein `ask` (`daemon/crates/proxy/src/pipeline.rs`),
/// also endet es wie eines.
///
/// Eine Aktion, die dieses Binary nicht kennt -- ein neuerer Daemon, oder gar
/// keine --, ist kein Verdikt. Mit `EXIT_ASK` hieße sie „wird gehalten", und
/// ein Skript handelte danach; sie bekommt deshalb den Weg der Befunde.
fn verdict_exit(action: i32) -> Result<u8, Failure> {
    match v1::RuleAction::try_from(action) {
        Ok(v1::RuleAction::Allow) => Ok(EXIT_OK),
        Ok(v1::RuleAction::Block) => Ok(EXIT_BLOCK),
        Ok(v1::RuleAction::Ask | v1::RuleAction::Redact) => Ok(EXIT_ASK),
        Ok(v1::RuleAction::Unspecified) | Err(_) => Err(unknown_action(action)),
    }
}

/// Die zweite Zeile: welche Regel entschieden hat, oder dass keine es tat.
///
/// Ob getroffen wurde, sagt `matched` und nicht die Frage, ob zu der Id eine
/// Regel in der Antwort steht. Andersherum zeigte die lesbare Zeile einen
/// Treffer, während `--json` daneben `"matched": false` sagt.
///
/// Die Durchreiche zum Sprachmodell steht in der Gruppe der mitgelieferten
/// Regeln und trägt ihren Rang an sich (`daemon/crates/proxy/src/rules_store.rs`,
/// `backlog/CONVENTIONS.md` 4.5); wer sie hier für eine gewöhnliche
/// mitgelieferte Regel hielte, suchte sie in `rules/default.yaml` statt in
/// `llm.endpoint`.
fn rule_line(result: &v1::RuleTest, rule: Option<&v1::Rule>, verdict: &str) -> String {
    if !result.matched {
        return format!("rule: none (default {verdict})");
    }
    let position = result.position;
    match rule {
        Some(rule) => {
            let mark = if rule.passthrough_llm {
                ", passthrough_llm"
            } else {
                ""
            };
            format!(
                "rule: {} ({}, position {position}{mark})",
                result.rule_id,
                origin(rule)
            )
        }
        // Ein Treffer, dessen Regel nicht in der Antwort steht: die Id ist das
        // einzige, was belegt ist, und mehr behauptet die Zeile dann nicht.
        None if !result.rule_id.is_empty() => {
            format!("rule: {} (position {position})", result.rule_id)
        }
        // Ein Treffer ohne Id: auch das wird gesagt und nicht als „keine
        // Regel" gezeigt, denn geblockt oder gehalten wird trotzdem.
        None => format!("rule: unnamed (position {position})"),
    }
}

/// Die URL, wie sie zum Daemon geht, oder `CLI_004`.
///
/// Geprüft wird nur, was ohne Regelsatz feststeht: ein fehlendes Schema und
/// ein Fragment. Beides erreicht den Daemon sonst als `IPC_005`, und das ist
/// die Sprache des Vertrags und nicht die des Aufrufers. Alles Weitere --
/// Host, Port, Normalisierung -- entscheidet der Daemon.
fn probe_url(url: &str) -> Result<&str, Failure> {
    // `contains("://")` allein ließe `://host/x` durch: das Schema wäre leer,
    // und der Daemon antwortete mit `IPC_005` -- der Sprache des Vertrags
    // statt der des Aufrufers.
    if url
        .split_once("://")
        .is_none_or(|(scheme, _)| scheme.is_empty())
    {
        return Err(bad_url(
            url,
            "a full url with a scheme, for example https://example.com/path",
        ));
    }
    if url.contains('#') {
        return Err(bad_url(
            url,
            "a request target without a fragment; a server never sees the part after #",
        ));
    }
    Ok(url)
}

/// Der Befund zu einer URL, die dieses Kommando nicht abschickt.
fn bad_url(url: &str, expected: &str) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_004, Severity::Error)
            .why(format!("{url:?} is not a request url; it takes {expected}"))
            .fix(FixAction::CopyCommand(
                "humanitl rules test --help".to_owned(),
            ))
            .build(),
    )
}

/// Eine Aktion, die dieses Binary nicht kennt.
///
/// Der Vertrag darf wachsen; was dieses Binary dann nicht abbilden kann, sagt
/// es, statt die nächstliegende Zahl zu nehmen. `humanitl` ist der Client,
/// nicht die Instanz, die entscheidet.
fn unknown_action(action: i32) -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_001, Severity::Error)
            .why(format!(
                "the background service answered the rule probe with action {action}, which this command \
                 line does not know; update humanitl to the version of the background service"
            ))
            .build(),
    )
}

/// Eine Antwort auf `test` ohne Ergebnis.
///
/// Der Vertrag setzt `RulesResponse.test` bei dieser Operation; fehlt es ohne
/// einen Befund daneben, ist die Antwort nicht die auf diese Frage. Ein
/// erfundenes `ask` an dieser Stelle sähe aus wie eine Auswertung.
fn no_verdict() -> Failure {
    Failure::new(
        Diagnostic::builder(codes::CLI_001, Severity::Error)
            .why(
                "the background service answered the rule probe without a verdict; nothing here says what \
                 would happen to this request"
                    .to_owned(),
            )
            .build(),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_ipc::v1;

    use super::{
        expires_cell, hidden_counts, order_with, origin, probe_url, rule_from_args, rule_json,
        rule_line, rule_row, rules_view, verdict_exit,
    };
    use crate::cli::RuleArgs;
    use crate::cmd::EXIT_USER;

    /// Die Flags eines Aufrufs, alle leer.
    fn args() -> RuleArgs {
        RuleArgs {
            action: None,
            host: None,
            method: Vec::new(),
            path: None,
            scheme: None,
            port: None,
            upgrade: None,
            expires: None,
            note: None,
            position: None,
            allow_private: None,
        }
    }

    /// Eine Regel, wie der Daemon sie meldet.
    fn rule(id: &str, expiry: Option<v1::rule_expiry::Expiry>, bundled: bool) -> v1::Rule {
        v1::Rule {
            rule_id: id.to_owned(),
            action: v1::RuleAction::Allow as i32,
            matcher: Some(v1::RuleMatcher {
                host: "api.github.com".to_owned(),
                ..v1::RuleMatcher::default()
            }),
            expires: expiry.map(|expiry| v1::RuleExpiry {
                expiry: Some(expiry),
            }),
            bundled,
            position: 1,
            ..v1::Rule::default()
        }
    }

    #[test]
    fn a_new_rule_needs_an_action_and_a_host() {
        let failure = rule_from_args(&args(), None).expect_err("without --action");
        assert_eq!(failure.diagnostic.code.as_str(), "CLI_004");
        assert!(failure.diagnostic.why.contains("--action"));

        let mut only_action = args();
        only_action.action = Some("allow".to_owned());
        let failure = rule_from_args(&only_action, None).expect_err("without --host");
        assert!(failure.diagnostic.why.contains("--host"));
    }

    #[test]
    fn an_update_keeps_what_the_flags_do_not_name() {
        let base = rule(
            "018f0001-0000-7000-8000-000000000001",
            Some(v1::rule_expiry::Expiry::Session(())),
            false,
        );
        let mut change = args();
        change.action = Some("block".to_owned());

        let updated = rule_from_args(&change, Some(&base)).expect("the change is readable");
        assert_eq!(updated.action, v1::RuleAction::Block as i32);
        assert_eq!(updated.rule_id, base.rule_id);
        assert_eq!(
            updated
                .matcher
                .as_ref()
                .map(|matcher| matcher.host.as_str()),
            Some("api.github.com")
        );
        assert_eq!(origin(&updated), "session");
    }

    #[test]
    fn every_field_of_the_wire_form_comes_from_a_flag() {
        let mut full = args();
        full.action = Some("redact".to_owned());
        full.host = Some("**.github.com".to_owned());
        full.method = vec!["get".to_owned(), "POST".to_owned()];
        full.path = Some("/repos/**".to_owned());
        full.scheme = Some("https".to_owned());
        full.port = Some(8443);
        full.upgrade = Some("websocket".to_owned());
        full.expires = Some("2026-12-31T23:59:59Z".to_owned());
        full.note = Some("only for the release".to_owned());
        full.position = Some(2);
        full.allow_private = Some(true);

        let built = rule_from_args(&full, None).expect("the rule is readable");
        let matcher = built.matcher.clone().expect("a matcher");
        assert_eq!(built.action, v1::RuleAction::Redact as i32);
        assert_eq!(matcher.host, "**.github.com");
        assert_eq!(
            matcher.methods,
            vec![v1::Method::Get as i32, v1::Method::Post as i32]
        );
        assert_eq!(matcher.path, "/repos/**");
        assert_eq!(matcher.scheme, v1::Scheme::Https as i32);
        assert_eq!(matcher.port, 8443);
        assert_eq!(matcher.upgrade, v1::Upgrade::Websocket as i32);
        assert_eq!(built.position, 2);
        assert!(built.allow_private);
        let value = rule_json(&built);
        assert_eq!(value["expires"]["kind"], "at");
        assert_eq!(value["expires"]["epoch_seconds"], 1_798_761_599_i64);
    }

    #[test]
    fn a_time_that_is_no_time_is_cli_004() {
        let mut broken = args();
        broken.action = Some("allow".to_owned());
        broken.host = Some("api.github.com".to_owned());
        broken.expires = Some("tomorrow".to_owned());

        let failure = rule_from_args(&broken, None).expect_err("tomorrow is not RFC 3339");
        assert_eq!(failure.diagnostic.code.as_str(), "CLI_004");
        assert_eq!(failure.exit, EXIT_USER);
    }

    #[test]
    fn the_origin_comes_from_bundled_and_the_expiry() {
        assert_eq!(
            origin(&rule("a", Some(v1::rule_expiry::Expiry::Never(())), true)),
            "bundled"
        );
        assert_eq!(
            origin(&rule(
                "b",
                Some(v1::rule_expiry::Expiry::Session(())),
                false
            )),
            "session"
        );
        assert_eq!(
            origin(&rule("c", Some(v1::rule_expiry::Expiry::Never(())), false)),
            "user"
        );
        // Ohne Angabe gilt `never`, wie im Vertrag.
        assert_eq!(origin(&rule("d", None, false)), "user");
    }

    #[test]
    fn an_expired_rule_says_so_and_a_row_shows_every_column() {
        let now = jiff::Timestamp::now();
        let mut expired = rule("e", None, false);
        expired.expires = Some(v1::RuleExpiry {
            expiry: Some(v1::rule_expiry::Expiry::At(prost_types::Timestamp {
                seconds: now.as_second() - 60,
                nanos: 0,
            })),
        });

        assert!(expires_cell(&expired, now).ends_with("(expired)"));

        let mut matcher = expired.matcher.clone().expect("a matcher");
        matcher.scheme = v1::Scheme::Https as i32;
        matcher.port = 8443;
        matcher.upgrade = v1::Upgrade::Websocket as i32;
        matcher.methods = vec![v1::Method::Get as i32];
        expired.matcher = Some(matcher);

        let row = rule_row(&expired, now);
        assert_eq!(row.len(), super::HEADERS.len());
        assert_eq!(row[0], "1", "POS");
        assert_eq!(row[1], "allow", "ACTION");
        assert_eq!(
            row[2], "https://api.github.com:8443",
            "scheme and port belong to the target"
        );
        assert_eq!(row[3], "GET ws", "the upgrade belongs to the methods");
        assert_eq!(row[4], "*", "a rule without a path matches every path");
        if let Some(matcher) = expired.matcher.as_mut() {
            matcher.path_prefixes = vec!["/api/hello??".to_owned()];
        }
        assert_eq!(
            rule_row(&expired, now)[4],
            "/api/hello??",
            "a rule on one path does not read like one on the whole host"
        );
        assert_eq!(row[6], "user", "ORIGIN");
        assert_eq!(row[7], "e", "the whole id, because remove needs it");
    }

    #[test]
    fn a_position_counts_inside_the_group_of_the_rule() {
        let session_first = rule("s1", Some(v1::rule_expiry::Expiry::Session(())), false);
        let session_second = rule("s2", Some(v1::rule_expiry::Expiry::Session(())), false);
        let user = rule("u1", Some(v1::rule_expiry::Expiry::Never(())), false);
        let bundled = rule("b1", Some(v1::rule_expiry::Expiry::Never(())), true);
        let rules = vec![session_first, session_second.clone(), user.clone(), bundled];

        // Die zweite Sitzungsregel nach vorn: die dauerhafte bleibt dahinter,
        // die mitgelieferte steht gar nicht in der Liste.
        assert_eq!(order_with(&rules, &session_second, 1), ["s2", "s1", "u1"]);
        // Eine Position hinter dem Ende landet am Ende der eigenen Gruppe.
        assert_eq!(order_with(&rules, &user, 99), ["s1", "s2", "u1"]);
    }

    /// Ein Ergebnis der Probe, so wie der Dienst es schickt.
    fn verdict_of(action: v1::RuleAction, matched: bool, rule_id: &str) -> v1::RuleTest {
        v1::RuleTest {
            action: action as i32,
            matched,
            rule_id: rule_id.to_owned(),
            position: 1,
        }
    }

    /// Der Exit-Code traegt das Verdikt, und was keines ist, bekommt keinen.
    #[test]
    fn only_a_known_verdict_becomes_an_exit_code() {
        assert_eq!(
            verdict_exit(v1::RuleAction::Allow as i32).expect("allow"),
            0
        );
        assert_eq!(
            verdict_exit(v1::RuleAction::Block as i32).expect("block"),
            10
        );
        assert_eq!(verdict_exit(v1::RuleAction::Ask as i32).expect("ask"), 11);
        // `redact` wird gehalten, endet also wie ein `ask`.
        assert_eq!(
            verdict_exit(v1::RuleAction::Redact as i32).expect("redact"),
            11
        );

        // Keine Aktion und eine, die es hier noch nicht gibt: beides ist kein
        // Verdikt. Mit 11 hiesse es „wird gehalten", und ein Skript handelte
        // danach.
        for action in [v1::RuleAction::Unspecified as i32, 99] {
            let failure = verdict_exit(action).expect_err("a diagnostic");
            assert_eq!(failure.diagnostic.code.as_str(), "CLI_001", "{action}");
            assert_eq!(failure.exit, EXIT_USER, "{action}");
            assert!(
                failure.diagnostic.why.contains(&action.to_string()),
                "{action}: {}",
                failure.diagnostic.why
            );
        }
    }

    /// Die Zeile ueber die Regel sagt dasselbe wie `--json`, in jeder Lage --
    /// und die Durchreiche ist keine gewoehnliche mitgelieferte Regel: Wer sie
    /// fuer eine hielte, suchte sie in `rules/default.yaml` statt in
    /// `llm.endpoint`.
    #[test]
    fn the_line_about_the_rule_follows_matched_and_names_the_passthrough() {
        let bundled = rule("018f0001-0000-7000-8000-000000000001", None, true);
        let hit = verdict_of(
            v1::RuleAction::Block,
            true,
            "018f0001-0000-7000-8000-000000000001",
        );
        assert_eq!(
            rule_line(&hit, Some(&bundled), "block"),
            "rule: 018f0001-0000-7000-8000-000000000001 (bundled, position 1)"
        );
        assert_eq!(rule_json(&bundled)["passthrough"], serde_json::json!(false));

        let mut passthrough = bundled.clone();
        passthrough.passthrough_llm = true;
        assert_eq!(
            rule_line(&hit, Some(&passthrough), "block"),
            "rule: 018f0001-0000-7000-8000-000000000001 (bundled, position 1, passthrough_llm)"
        );
        assert_eq!(
            rule_json(&passthrough)["passthrough"],
            serde_json::json!(true)
        );

        // Kein Treffer: die Voreinstellung, auch wenn zu der Id eine Regel in
        // der Antwort steht. Sonst zeigte die Zeile einen Treffer, waehrend
        // `--json` daneben `"matched": false` sagt.
        let missed = verdict_of(
            v1::RuleAction::Ask,
            false,
            "018f0001-0000-7000-8000-000000000001",
        );
        assert_eq!(
            rule_line(&missed, Some(&bundled), "ask"),
            "rule: none (default ask)"
        );

        // Ein Treffer, dessen Regel die Antwort nicht fuehrt: die Id ist das
        // einzige, was belegt ist. Und einer ganz ohne Id wird als Treffer
        // gezeigt und nicht als „keine Regel".
        assert_eq!(
            rule_line(&hit, None, "block"),
            "rule: 018f0001-0000-7000-8000-000000000001 (position 1)"
        );
        assert_eq!(
            rule_line(&verdict_of(v1::RuleAction::Block, true, ""), None, "block"),
            "rule: unnamed (position 1)"
        );
    }

    /// Was die Kommandozeile ablehnt, bevor jemand gefragt wird, und was sie
    /// durchlaesst, weil es dem Daemon gehoert.
    #[test]
    fn a_url_without_a_scheme_or_with_a_fragment_never_reaches_the_daemon() {
        for bad in [
            "evil.example",
            "//evil.example/x",
            // Ein leeres Schema erfuellt `contains("://")` und ist trotzdem
            // keine Adresse.
            "://evil.example/x",
            "https://a.example/x#top",
        ] {
            let failure = probe_url(bad).expect_err("a diagnostic");
            assert_eq!(failure.diagnostic.code.as_str(), "CLI_004", "{bad}");
            assert!(failure.diagnostic.why.contains(bad), "{bad}");
        }
        // Grosschreibung, Punkt am Ende und Punycode gehen roh hinaus: Die
        // Normalisierung gehoert dem Daemon, und eine zweite hier antwortete
        // frueher oder spaeter anders als die erste.
        for good in [
            "https://EVIL.example./x",
            "https://xn--bcher-kva.example/x?q=1",
            "http://[::1]:8080/x",
        ] {
            assert_eq!(probe_url(good).expect("a url"), good);
        }
    }

    // --- Die Fußzeile unter der Tabelle (HUM-038) --------------------------

    /// Ein fester Zeitpunkt, damit „abgelaufen" nicht von der Uhr abhängt.
    fn now() -> jiff::Timestamp {
        jiff::Timestamp::from_second(1_800_000_000).expect("a valid instant")
    }

    /// Eine mitgelieferte Regel, gültig für immer.
    fn bundled_rule(n: usize) -> v1::Rule {
        let mut rule = rule(
            &format!("01920000-0000-7000-8000-00000000000{n}"),
            None,
            true,
        );
        rule.expires = Some(v1::RuleExpiry {
            expiry: Some(v1::rule_expiry::Expiry::Never(())),
        });
        rule
    }

    /// Eine Regel, deren Frist vor [`now`] lag.
    fn expired_rule(id: &str, bundled: bool) -> v1::Rule {
        rule(
            id,
            Some(v1::rule_expiry::Expiry::At(prost_types::Timestamp {
                seconds: 1_000,
                nanos: 0,
            })),
            bundled,
        )
    }

    /// Die Fußzeile eines Aufrufs, oder `None`, wenn keine kommt.
    fn footer(rules: &[v1::Rule], all: bool) -> Option<String> {
        rules_view(rules, all, now())
            .notes
            .into_iter()
            .find(|note| note.contains("--all"))
    }

    /// Die Tabelle schweigt sonst über Regeln, die mitentscheiden.
    ///
    /// Ohne diese Zeile zeigte `humanitl rules list` bei einer eigenen Regel
    /// eine Tabelle mit einer Zeile, während elf weitere Regeln entscheiden —
    /// und die Hilfe verspricht die Regeln „in the order in which they are
    /// evaluated" (CONVENTIONS 4.13).
    #[test]
    fn the_footer_counts_what_the_table_does_not_show() {
        let mut rules: Vec<v1::Rule> = (0..10).map(bundled_rule).collect();
        let mut passthrough = bundled_rule(10);
        passthrough.rule_id = "01920000-0000-7000-8000-0000000000ff".to_owned();
        passthrough.passthrough_llm = true;
        rules.push(passthrough);
        rules.push(rule("018f0001-0000-7000-8000-000000000001", None, false));

        let view = rules_view(&rules, false, now());
        assert_eq!(view.rows.len(), 1, "only the rule of the person is shown");
        assert_eq!(
            view.notes,
            vec![
                "10 bundled rules and 1 passthrough rule also apply; \
                 humanitl rules list --all shows them"
            ]
        );
    }

    /// Eine abgeschaltete mitgelieferte Regel entscheidet nichts.
    ///
    /// Sie unter „also apply" zu zählen wäre dieselbe Falschaussage, die die
    /// Fußzeile beheben soll: `RULES_010` gibt es, damit „aus" wirklich aus
    /// heißt.
    #[test]
    fn a_switched_off_bundled_rule_does_not_apply() {
        let mut rules: Vec<v1::Rule> = (0..3).map(bundled_rule).collect();
        rules[0].disabled = true;
        rules[1].disabled = true;

        assert_eq!(
            footer(&rules, false),
            Some(
                "1 bundled rule also applies, 2 rules are switched off; \
                 humanitl rules list --all shows them"
                    .to_owned()
            )
        );
    }

    /// Auch eine abgeschaltete Durchreiche zählt nicht als wirksam.
    #[test]
    fn a_switched_off_passthrough_does_not_apply_either() {
        let mut passthrough = bundled_rule(0);
        passthrough.passthrough_llm = true;
        passthrough.disabled = true;

        let note = footer(&[passthrough], false).expect("one hidden rule");
        assert!(!note.contains("passthrough"), "{note}");
        assert!(note.starts_with("1 rule is switched off;"), "{note}");
    }

    /// Eine abgelaufene mitgelieferte Regel steht bei den abgelaufenen.
    ///
    /// Der frühere Zähler sah nur die nicht-mitgelieferten an und hätte sie
    /// als wirksam gemeldet.
    #[test]
    fn an_expired_bundled_rule_does_not_apply() {
        let rules = [
            bundled_rule(0),
            expired_rule("01920000-0000-7000-8000-00000000000a", true),
        ];

        assert_eq!(
            footer(&rules, false),
            Some(
                "1 bundled rule also applies, 1 rule has expired; \
                 humanitl rules list --all shows them"
                    .to_owned()
            )
        );
    }

    /// Jede verborgene Regel zählt genau einmal, und die Summe stimmt.
    ///
    /// Der Fall, der das früher brach: eine abgelaufene Regel mit
    /// `passthrough_llm` und `bundled: false` wurde einmal als Durchreiche und
    /// einmal als abgelaufen gezählt. Geprüft wird die Aussage, die wirklich
    /// gilt: was die Tabelle zeigt plus was die Fußzeile zählt ist das, was
    /// `--all` zeigt.
    #[test]
    fn every_hidden_rule_is_counted_exactly_once() {
        let mut expired_passthrough = expired_rule("018f0001-0000-7000-8000-0000000000fe", false);
        expired_passthrough.passthrough_llm = true;

        let mut switched_off = bundled_rule(1);
        switched_off.disabled = true;

        let mut passthrough = bundled_rule(2);
        passthrough.passthrough_llm = true;

        let rules = [
            rule("018f0001-0000-7000-8000-000000000001", None, false),
            bundled_rule(0),
            switched_off,
            passthrough,
            expired_passthrough,
            expired_rule("018f0001-0000-7000-8000-000000000002", false),
        ];

        let plain = rules_view(&rules, false, now());
        let all = rules_view(&rules, true, now());
        let hidden = hidden_counts(&rules, false, now());
        assert_eq!(
            plain.rows.len() + hidden.total(),
            all.rows.len(),
            "the footer counts exactly what --all adds: {hidden:?}"
        );
        assert_eq!(hidden.bundled, 1);
        assert_eq!(hidden.passthrough, 1);
        assert_eq!(hidden.switched_off, 1);
        assert_eq!(hidden.expired, 2);
    }

    /// `--all` zeigt alles, also gibt es nichts zu melden.
    #[test]
    fn all_shows_everything_and_says_nothing_underneath() {
        let rules: Vec<v1::Rule> = (0..3).map(bundled_rule).collect();

        let view = rules_view(&rules, true, now());
        assert_eq!(view.rows.len(), 3);
        assert_eq!(hidden_counts(&rules, true, now()).total(), 0);
        assert_eq!(view.notes, Vec::<String>::new());
    }

    /// Ohne `llm.endpoint` gibt es keine Durchreiche, und die Zeile erfindet
    /// keine.
    #[test]
    fn without_an_endpoint_the_footer_names_no_passthrough() {
        let rules: Vec<v1::Rule> = (0..10).map(bundled_rule).collect();

        let note = footer(&rules, false).expect("ten hidden rules");
        assert_eq!(
            note,
            "10 bundled rules also apply; humanitl rules list --all shows them"
        );
    }

    /// Ohne eigene Regel steht der Hinweis über der Fußzeile, nicht statt ihr.
    #[test]
    fn an_empty_table_still_names_what_decides() {
        let rules: Vec<v1::Rule> = (0..2).map(bundled_rule).collect();

        let view = rules_view(&rules, false, now());
        assert!(view.rows.is_empty());
        assert_eq!(
            view.notes,
            vec![
                "no rules of your own".to_owned(),
                "2 bundled rules also apply; humanitl rules list --all shows them".to_owned(),
            ]
        );
    }
}
