//! Was `humanitl setup` aus der Antwort von `Onboarding` und der Wahl des
//! Menschen macht (GitHub #240), ohne Terminal und ohne Leitung: welche
//! Stufen wählbar sind, welche Quelle je Agent geschrieben wird, welche
//! Agenten installiert werden und mit welcher Stufe `finish` geht.
//!
//! Alles, was hier entschieden wird, liest die Antwort des Daemons
//! (ADR-018): die Stufen und ihre Befunde, die empfohlene Stufe, wo ein
//! Agent liegt und ob er sich in Isolation installieren lässt. Der Daemon
//! entscheidet beim `finish` selbst noch einmal; eine Stufe, die er
//! ablehnt (`SANDBOX_056`, `SANDBOX_057`, `AGENT_010`), schreibt nichts.

use std::collections::BTreeMap;

use humanitl_config::MinIsolation;
use humanitl_core::diagnostics::codes;
use humanitl_core::{Diagnostic, FixAction, Severity};
use humanitl_ipc::onboarding::{level_of, level_to_proto};
use humanitl_ipc::v1;

/// `running`, solange ein Wartungslauf geht (`AgentMaintenance.state`).
pub const RUNNING: &str = "running";
/// `done` nach der Übernahme.
pub const DONE: &str = "done";

/// Die Quelle „auf diesem Rechner" (`agents.<id>.source`).
pub const HOST: &str = "host";
/// Die Quelle „in Isolation installiert".
pub const DEPOT: &str = "depot"; // terms: keep: the wire value of the source

/// Die drei Stufen, von stark nach schwach, wie der Bildschirm sie zeigt.
pub const LEVELS: [MinIsolation; 3] = [
    MinIsolation::Kernel,
    MinIsolation::Namespaces,
    MinIsolation::Policy,
];

/// Eine Stufe, wie der Schritt der Stufen sie zeigt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelChoice {
    /// Die Stufe.
    pub level: MinIsolation,
    /// Ob sie auf diesem Rechner startet.
    pub available: bool,
    /// Warum nicht, in einem Satz; leer, wenn sie startet.
    pub reason: String,
}

/// Ob ein Backend hier ohne weitere Einrichtung startet: verfügbar, oder
/// das Einzige, was gegen es spricht, ist die heutige Untergrenze
/// (`SANDBOX_035`), die `finish` mit seiner Stufe hebt oder hält. Dieselbe
/// Lesart wie die des Daemons in `Onboarding.finish`.
fn startable(backend: &v1::SandboxBackend) -> bool {
    backend.available
        || (!backend.diagnostics.is_empty()
            && backend
                .diagnostics
                .iter()
                .all(|found| found.code == codes::SANDBOX_035.as_str()))
}

/// Die Stufen, die die Liste der Backends kennt, stark zuerst: je Stufe, ob
/// ein Backend sie hier startet, sonst der Grund des ersten Befunds, der
/// nicht nur die Untergrenze ist.
#[must_use]
pub fn levels(status: &v1::OnboardingStatus) -> Vec<LevelChoice> {
    let backends = status
        .backends
        .as_ref()
        .map(|list| list.backends.as_slice())
        .unwrap_or_default();
    LEVELS
        .into_iter()
        .filter_map(|level| {
            let of_level: Vec<&v1::SandboxBackend> = backends
                .iter()
                .filter(|backend| level_of(backend.isolation_level) == Some(level))
                .collect();
            if of_level.is_empty() {
                return None;
            }
            let available = of_level.iter().any(|backend| startable(backend));
            let reason = if available {
                String::new()
            } else {
                of_level
                    .iter()
                    .flat_map(|backend| backend.diagnostics.iter())
                    .find(|found| found.code != codes::SANDBOX_035.as_str())
                    .map_or_else(
                        || "it does not start on this computer".to_owned(),
                        |found| found.why.clone(),
                    )
            };
            Some(LevelChoice {
                level,
                available,
                reason,
            })
        })
        .collect()
}

/// Die empfohlene Stufe der Antwort; `None`, wenn keine startet.
#[must_use]
pub fn recommended(status: &v1::OnboardingStatus) -> Option<MinIsolation> {
    level_of(status.recommended)
}

/// Ob die Konfiguration die entfallene Isolationsstufe an einer Stelle nennt,
/// die `finish` nicht schreibt (GitHub #297): Umgebung des Dienstes, Profil
/// oder Policy. Ihr Befund trägt dann keinen Einstellungswert als Schritt,
/// und `finish` lehnt jede hier gewählte Stufe ab.
#[must_use]
pub fn level_blocked(status: &v1::OnboardingStatus) -> bool {
    use v1::fix_action::Action;

    status.removed_level.as_ref().is_some_and(|found| {
        let action = found.fix.as_ref().and_then(|fix| fix.action.as_ref());
        !matches!(action, Some(Action::ChangeSetting(_)))
    })
}

/// Die Stufe, mit der ein Start heute läuft: die des gewählten Backends,
/// mindestens die Untergrenze. Mit ihr geht „Überspringen" an `finish`,
/// das damit nichts schwächt und höchstens die Untergrenze auf sie hebt.
#[must_use]
pub fn today(status: &v1::OnboardingStatus) -> MinIsolation {
    let Some(list) = status.backends.as_ref() else {
        return MinIsolation::Policy;
    };
    let minimum = level_of(list.min_isolation).unwrap_or(MinIsolation::Policy);
    list.backends
        .iter()
        .find(|backend| backend.selected)
        .and_then(|backend| level_of(backend.isolation_level))
        .map_or(minimum, |selected| selected.max(minimum))
}

/// Ob `level` unter der Stufe liegt, die die Einstellungen heute verlangen;
/// der Dienst lehnt sie dann in `finish` ab (GitHub #321). Nennen sie noch die
/// entfallene Stufe, ersetzt jede Wahl sie (GitHub #297).
#[must_use]
pub fn below_the_settings(status: &v1::OnboardingStatus, level: MinIsolation) -> bool {
    status.removed_level.is_none() && level < today(status)
}

/// `finish` mit `level`; `chosen`, wenn der Mensch diese Stufe gewählt hat und
/// nicht der Client die heutige oder die empfohlene nimmt (GitHub #297).
#[must_use]
pub fn finish_op(level: MinIsolation, chosen: bool) -> v1::onboarding_request::Op {
    v1::onboarding_request::Op::Finish(v1::onboarding_request::Finish {
        level: wire(level),
        level_chosen: chosen,
    })
}

/// Die Stufe für `finish` als Wert der Wire-Form.
#[must_use]
pub fn wire(level: MinIsolation) -> i32 {
    level_to_proto(level) as i32
}

/// Ob ein Agent auf diesem Rechner gefunden wurde.
#[must_use]
pub fn on_host(agent: &v1::OnboardingAgent) -> bool {
    agent.presence == v1::OnboardingPresence::Host as i32
}

/// Ob ein Agent schon in Isolation installiert ist.
#[must_use]
pub fn in_depot(agent: &v1::OnboardingAgent) -> bool {
    agent.presence == v1::OnboardingPresence::Depot as i32
}

/// Ob dem Agenten keine Anmeldung fehlt: eine ist gespeichert, oder er nutzt
/// den eingerichteten Modellserver oder einen hinterlegten Zugangsschlüssel.
/// Alles drei sagt der Dienst (GitHub #320).
#[must_use]
pub const fn needs_no_sign_in(agent: &v1::OnboardingAgent) -> bool {
    agent.signed_in || agent.uses_model_server || agent.uses_stored_key
}

/// Ob sich ein Agent an der gemessenen Stufe in Isolation installieren
/// lässt, oder schon dort liegt.
#[must_use]
pub fn depot_possible(agent: &v1::OnboardingAgent) -> bool {
    in_depot(agent) || agent.isolation_unavailable.is_none()
}

/// Die Quellen, die für einen Agenten in Frage kommen, in der Reihenfolge
/// der Vorgabe: ein gefundener bleibt zuerst auf diesem Rechner.
#[must_use]
pub fn sources(agent: &v1::OnboardingAgent) -> Vec<&'static str> {
    let mut sources = Vec::new();
    if on_host(agent) {
        sources.push(HOST);
    }
    if depot_possible(agent) {
        sources.push(DEPOT);
    }
    sources
}

/// Die Quelle, die ein Agent ohne Wahl bekommt: auf diesem Rechner, wenn er
/// dort gefunden wurde; in Isolation, wenn er schon dort liegt oder sich
/// installieren lässt; sonst keine.
#[must_use]
pub fn default_source(agent: &v1::OnboardingAgent) -> Option<&'static str> {
    if in_depot(agent) {
        return Some(DEPOT);
    }
    sources(agent).first().copied()
}

/// Was der Mensch für einen Agenten gewählt hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentChoice {
    /// Die Kennung, wie in `agents.<id>`.
    pub agent: String,
    /// `host` oder `depot`.
    pub source: String,
}

/// Was nach der Wahl geschieht.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Je Agent die Quelle, die `Agents.set_source` schreibt: nur, wo sie
    /// von der heutigen abweicht.
    pub sources: Vec<AgentChoice>,
    /// Die Agenten, die `Agents.install` installiert, der Reihe nach: in
    /// Isolation gewählt und dort noch nicht installiert.
    pub installs: Vec<String>,
}

/// Plant Quellen und Installationen der gewählten Agenten.
///
/// `current` ist die wirksame Quelle je Agent, wie `Agents.status` sie
/// nennt; ein Agent, den die Antwort nicht kennt, zählt als `host`, die
/// Vorgabe.
#[must_use]
pub fn plan(
    status: &v1::OnboardingStatus,
    current: &BTreeMap<String, String>,
    chosen: &[AgentChoice],
) -> Plan {
    let mut plan = Plan::default();
    for choice in chosen {
        let Some(agent) = status
            .agents
            .iter()
            .find(|entry| entry.agent == choice.agent)
        else {
            continue;
        };
        let today = current.get(&choice.agent).map_or(HOST, String::as_str);
        if today != choice.source {
            plan.sources.push(choice.clone());
        }
        if choice.source == DEPOT && !in_depot(agent) {
            plan.installs.push(choice.agent.clone());
        }
    }
    plan
}

/// Ob vor dem Lauf `reset` kommt: nur, wenn er schon einmal lief. `reset`
/// ändert keine Einstellung; es vergisst nur den Vermerk.
#[must_use]
pub const fn needs_reset(status: &v1::OnboardingStatus) -> bool {
    status.finished.is_some()
}

/// Ob ein Befund des Daemons zu `finish` den Schritt der Stufe wieder
/// zeigt: eine Stufe, die hier nicht startet (`SANDBOX_056`), eine
/// Firmenvorgabe, die einen der beiden Schlüssel sperrt (`AGENT_010`), oder
/// die entfallene Stufe, die nur eine Wahl ersetzt (`SANDBOX_057`). In jedem
/// Fall hat der Daemon nichts geschrieben.
#[must_use]
pub fn back_to_level(code: &str) -> bool {
    code == codes::SANDBOX_056.as_str()
        || code == codes::AGENT_010.as_str()
        || code == codes::SANDBOX_057.as_str()
}

/// Die Wahl ohne Terminal aus den Schaltern: je `--agent` die eigene
/// Quelle, sonst die für alle, sonst die Vorgabe des Agenten.
///
/// # Errors
///
/// `CONFIG_003` als Text, wenn ein Agent unbekannt ist oder die gewählte
/// Quelle für ihn nicht in Frage kommt.
pub fn choices_from_flags(
    status: &v1::OnboardingStatus,
    paired: &[(String, Option<String>)],
    for_all: Option<&str>,
) -> Result<Vec<AgentChoice>, String> {
    let mut chosen: Vec<AgentChoice> = Vec::new();
    for (id, own) in paired {
        let id = id.trim();
        let Some(agent) = status.agents.iter().find(|entry| entry.agent == id) else {
            let known: Vec<&str> = status
                .agents
                .iter()
                .map(|entry| entry.agent.as_str())
                .collect();
            return Err(format!(
                "{id:?} is no agent Humanitl knows; known are {}",
                known.join(", ")
            ));
        };
        let source = match own.as_deref().or(for_all) {
            Some(source) => {
                if !sources(agent).contains(&source) {
                    return Err(unavailable_source(agent, source));
                }
                source
            }
            None => default_source(agent).ok_or_else(|| unavailable_source(agent, DEPOT))?,
        };
        chosen.retain(|earlier| earlier.agent != id);
        chosen.push(AgentChoice {
            agent: id.to_owned(),
            source: source.to_owned(),
        });
    }
    Ok(chosen)
}

/// Warum eine Quelle für einen Agenten nicht geht.
fn unavailable_source(agent: &v1::OnboardingAgent, source: &str) -> String {
    if source == HOST {
        return format!(
            "{} was not found on this computer, so it cannot come from here",
            agent.display_name
        );
    }
    agent.isolation_unavailable.as_ref().map_or_else(
        || {
            format!(
                "{} cannot be installed in isolation here",
                agent.display_name
            )
        },
        |found| found.why.clone(),
    )
}

/// Ein Befund der Wire-Form als [`Diagnostic`] mit Code und Grund, dazu
/// der Fix, wo er ein Befehl oder eine Adresse ist: Mehr braucht dieser
/// Bildschirm nicht. Ein Code, den dieser Build nicht kennt, ergibt `None`.
#[must_use]
pub fn diagnostic(found: &v1::Diagnostic) -> Option<Diagnostic> {
    let info = humanitl_core::diagnostics::lookup_str(&found.code)?;
    let built = Diagnostic::builder(info.code, Severity::Error).why(found.why.clone());
    let action = found.fix.as_ref().and_then(|fix| fix.action.as_ref());
    let built = match action {
        Some(v1::fix_action::Action::CopyCommand(command)) => {
            built.fix(FixAction::CopyCommand(command.clone()))
        }
        Some(v1::fix_action::Action::OpenUrl(url)) => built.fix(FixAction::OpenUrl(url.clone())),
        _ => built,
    };
    Some(built.build())
}

/// Die Stufe als Wort von `sandbox.min_isolation`.
#[must_use]
pub const fn level_word(level: MinIsolation) -> &'static str {
    level.as_str()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn backend(name: &str, level: MinIsolation, available: bool, code: &str) -> v1::SandboxBackend {
        v1::SandboxBackend {
            name: name.to_owned(),
            isolation_level: wire(level),
            available,
            selected: false,
            diagnostics: if available {
                Vec::new()
            } else {
                vec![v1::Diagnostic {
                    code: code.to_owned(),
                    why: format!("{name} is missing"),
                    ..v1::Diagnostic::default()
                }]
            },
        }
    }

    fn agent(id: &str, presence: v1::OnboardingPresence, installable: bool) -> v1::OnboardingAgent {
        v1::OnboardingAgent {
            agent: id.to_owned(),
            display_name: id.to_uppercase(),
            presence: presence as i32,
            isolation_unavailable: (!installable).then(|| v1::Diagnostic {
                code: "AGENT_023".to_owned(),
                why: format!("{id} has no recipe"),
                ..v1::Diagnostic::default()
            }),
            ..v1::OnboardingAgent::default()
        }
    }

    fn status() -> v1::OnboardingStatus {
        let mut namespaces = backend("ns-backend", MinIsolation::Namespaces, true, "");
        namespaces.selected = true;
        v1::OnboardingStatus {
            backends: Some(v1::SandboxBackendList {
                backends: vec![
                    namespaces,
                    backend("vm", MinIsolation::Kernel, false, "SANDBOX_045"),
                ],
                min_isolation: wire(MinIsolation::Policy),
                auto_backend: "ns-backend".to_owned(),
            }),
            recommended: wire(MinIsolation::Namespaces),
            agents: vec![
                agent("claude", v1::OnboardingPresence::Host, true),
                agent("pi", v1::OnboardingPresence::None, true),
                agent("agy", v1::OnboardingPresence::None, false),
                agent("codex", v1::OnboardingPresence::Depot, true),
            ],
            finished: None,
            agent_updates: None,
            removed_level: None,
        }
    }

    fn choice(agent: &str, source: &str) -> AgentChoice {
        AgentChoice {
            agent: agent.to_owned(),
            source: source.to_owned(),
        }
    }

    /// Eine Stufe ohne Backend fehlt, eine, die nicht startet, trägt den
    /// Grund ihres Backends, und die heutige Untergrenze allein macht keine
    /// Stufe unwählbar.
    #[test]
    fn the_levels_name_why_one_does_not_start() {
        let mut asked = status();
        let list = asked.backends.as_mut().unwrap();
        list.backends.push(backend(
            "other-backend",
            MinIsolation::Namespaces,
            false,
            "SANDBOX_035",
        ));
        let shown = levels(&asked);
        assert_eq!(
            shown,
            vec![
                LevelChoice {
                    level: MinIsolation::Kernel,
                    available: false,
                    reason: "vm is missing".to_owned(),
                },
                LevelChoice {
                    level: MinIsolation::Namespaces,
                    available: true,
                    reason: String::new(),
                },
            ]
        );
        let below = backend("seatbelt", MinIsolation::Policy, false, "SANDBOX_035");
        asked.backends.as_mut().unwrap().backends = vec![below];
        assert!(levels(&asked)[0].available, "only below the minimum");
    }

    /// Installiert wird nur, was in Isolation gewählt und dort noch nicht
    /// ist; geschrieben wird nur eine Quelle, die von der heutigen abweicht.
    ///
    /// Mutation proof: dropping the `today != choice.source` check writes
    /// `claude = host` again and the first assertion fails; dropping
    /// `!in_depot(agent)` installs codex again.
    #[test]
    fn the_plan_installs_and_writes_only_what_changes() {
        let current = BTreeMap::from([
            ("claude".to_owned(), HOST.to_owned()),
            ("codex".to_owned(), DEPOT.to_owned()),
        ]);
        let planned = plan(
            &status(),
            &current,
            &[
                choice("claude", HOST),
                choice("pi", DEPOT),
                choice("codex", DEPOT),
            ],
        );
        assert_eq!(planned.sources, vec![choice("pi", DEPOT)]);
        assert_eq!(planned.installs, vec!["pi".to_owned()]);

        let planned = plan(&status(), &current, &[choice("claude", DEPOT)]);
        assert_eq!(planned.sources, vec![choice("claude", DEPOT)]);
        assert_eq!(planned.installs, vec!["claude".to_owned()]);
    }

    /// Ohne gewählten Agenten installiert und schreibt der Plan nichts.
    #[test]
    fn no_agent_no_install() {
        assert_eq!(plan(&status(), &BTreeMap::new(), &[]), Plan::default());
    }

    /// „Überspringen" geht mit der Stufe von heute an `finish`: die des
    /// gewählten Backends, mindestens die Untergrenze, nie die empfohlene
    /// oder eine schwächere.
    ///
    /// Mutation proof: returning `minimum` alone gives `Policy`, a level the
    /// daemon refuses on Linux with `SANDBOX_056`, and the first assertion
    /// fails.
    #[test]
    fn skip_finishes_with_the_level_of_today() {
        let mut asked = status();
        asked.recommended = wire(MinIsolation::Kernel);
        assert_eq!(today(&asked), MinIsolation::Namespaces);
        asked.backends.as_mut().unwrap().min_isolation = wire(MinIsolation::Kernel);
        assert_eq!(today(&asked), MinIsolation::Kernel, "the minimum wins");
        asked.backends.as_mut().unwrap().backends[0].selected = false;
        asked.backends.as_mut().unwrap().min_isolation = wire(MinIsolation::Policy);
        assert_eq!(today(&asked), MinIsolation::Policy, "nothing selected");
    }

    /// Eine abgelehnte Stufe zeigt den Schritt der Stufe wieder, jede andere
    /// Ablehnung nicht.
    #[test]
    fn a_refused_finish_goes_back_to_the_level() {
        assert!(back_to_level("SANDBOX_056"));
        assert!(back_to_level("AGENT_010"));
        assert!(back_to_level("SANDBOX_057"));
        assert!(!back_to_level("CONFIG_015"));
        assert!(!back_to_level("DAEMON_001"));
    }

    /// Ein zweiter Lauf vergisst zuerst den Vermerk; der erste nicht.
    #[test]
    fn a_second_run_resets_first() {
        let mut asked = status();
        assert!(!needs_reset(&asked));
        asked.finished = Some(v1::OnboardingFinished {
            at: "2026-12-17T00:00:00Z".to_owned(),
            level: wire(MinIsolation::Namespaces),
        });
        assert!(needs_reset(&asked));
    }

    /// Die Schalter: `--source` hinter einem `--agent` gilt ihm, eines vor
    /// allen allen; ohne eines die Vorgabe des Agenten. Ein Agent ohne
    /// Rezept geht nicht in Isolation, ein nicht gefundener nicht vom
    /// Rechner.
    #[test]
    fn the_flags_choose_per_agent_or_for_all() {
        let asked = status();
        let paired = vec![
            ("claude".to_owned(), None),
            ("pi".to_owned(), None),
            ("codex".to_owned(), Some(HOST.to_owned())),
        ];
        assert_eq!(
            choices_from_flags(&asked, &paired[..2], None),
            Ok(vec![choice("claude", HOST), choice("pi", DEPOT)])
        );
        assert_eq!(
            choices_from_flags(&asked, &paired[..2], Some(DEPOT)),
            Ok(vec![choice("claude", DEPOT), choice("pi", DEPOT)])
        );
        assert!(
            choices_from_flags(&asked, &paired, None)
                .unwrap_err()
                .contains("not found on this computer")
        );
        assert_eq!(
            choices_from_flags(&asked, &[("agy".to_owned(), None)], None),
            Err("agy has no recipe".to_owned())
        );
        assert!(
            choices_from_flags(&asked, &[("nope".to_owned(), None)], None)
                .unwrap_err()
                .contains("known are claude, pi, agy, codex")
        );
    }
}
