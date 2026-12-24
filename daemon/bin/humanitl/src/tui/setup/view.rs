//! Wie der Bildschirm von `humanitl setup` aussieht (GitHub #240).
//!
//! Je Schritt eine Überschrift, ein Satz, die Auswahl und darunter, was der
//! Daemon abgelehnt hat. Ohne Farbe bleibt alles unterscheidbar: Fokus und
//! Markierung sind umgekehrt, eine nicht wählbare Stufe trägt ein `×`, ein
//! genommener Agent `[x]`. Jeder Satz über eine Stufe oder einen Agenten,
//! der ein Wert ist (Gründe, Beschreibung, Fortschritt), kommt vom Daemon.

use humanitl_config::isolation_levels::level_words;
use humanitl_ipc::v1;
use ratatui::Frame;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::plan::{self, DEPOT, HOST};
use super::{Progress, Row, SetupScreen, Step};
use crate::tui::first_start::view::Body;
use crate::tui::frame::{Key, ScreenFrame, Theme};
use crate::tui::settings::model::clean;
use crate::tui::settings::view::{fix_text, proto_fix_text};

/// Der linke Rand des Inhalts.
const MARGIN: usize = 1;

const WELCOME_KEYS: &[Key<'static>] = &[
    Key {
        key: "Enter",
        action: "choose",
    },
    Key {
        key: "←→",
        action: "switch",
    },
    Key {
        key: "s",
        action: "skip",
    },
    Key {
        key: "Esc",
        action: "end",
    },
];

const LEVEL_KEYS: &[Key<'static>] = &[
    Key {
        key: "↑↓",
        action: "level",
    },
    Key {
        key: "Enter",
        action: "choose",
    },
    Key {
        key: "b",
        action: "back",
    },
    Key {
        key: "Esc",
        action: "end",
    },
];

const AGENT_KEYS: &[Key<'static>] = &[
    Key {
        key: "↑↓",
        action: "agent",
    },
    Key {
        key: "Space",
        action: "use",
    },
    Key {
        key: "←→",
        action: "source",
    },
    Key {
        key: "Enter",
        action: "continue",
    },
    Key {
        key: "Esc",
        action: "end",
    },
];

const INSTALL_KEYS: &[Key<'static>] = &[
    Key {
        key: "↑↓",
        action: "agent",
    },
    Key {
        key: "Enter",
        action: "sign in",
    },
    Key {
        key: "l",
        action: "later",
    },
    Key {
        key: "r",
        action: "try again",
    },
    Key {
        key: "s",
        action: "skip agent",
    },
    Key {
        key: "f",
        action: "finish",
    },
    Key {
        key: "Esc",
        action: "end",
    },
];

const TYPING_KEYS: &[Key<'static>] = &[
    Key {
        key: "Enter",
        action: "store",
    },
    Key {
        key: "Esc",
        action: "cancel",
    },
];

/// Die Quelle in Worten.
#[must_use]
pub fn source_words(source: &str) -> &'static str {
    if source == DEPOT {
        "install a separate copy in isolation"
    } else {
        "use the one on this computer"
    }
}

/// Zeichnet den Bildschirm.
pub fn draw(screen: &SetupScreen, frame: &mut Frame<'_>, theme: Theme) {
    let typing = screen.step == Step::Install
        && screen
            .install_row()
            .is_some_and(|index| screen.rows[index].progress == Progress::Typing);
    let (context, keys) = match screen.step {
        Step::Welcome => ("1 of 4", WELCOME_KEYS),
        Step::Level => ("2 of 4", LEVEL_KEYS),
        Step::Agents => ("3 of 4", AGENT_KEYS),
        Step::Install if typing => ("4 of 4", TYPING_KEYS),
        Step::Install => ("4 of 4", INSTALL_KEYS),
    };
    let area = ScreenFrame {
        title: "Set up Humanitl",
        context,
        keys,
        search: None,
        status: None,
    }
    .render(frame, theme);
    let mut body = Body::new(usize::from(area.width).saturating_sub(MARGIN + 1));
    body.blank();
    match screen.step {
        Step::Welcome => welcome(screen, &mut body, theme),
        Step::Level => levels(screen, &mut body, theme),
        Step::Agents => agents(screen, &mut body, theme),
        Step::Install => install(screen, &mut body, theme),
    }
    if let Some(notice) = &screen.notice {
        body.blank();
        body.text(&clean(notice), theme.key(), MARGIN);
    }
    let offset = body.offset(usize::from(area.height));
    let shown: Vec<Line<'static>> = body.lines.into_iter().skip(offset).collect();
    frame.render_widget(Paragraph::new(shown), area);
}

fn focused() -> Style {
    Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
}

fn welcome(screen: &SetupScreen, body: &mut Body, _theme: Theme) {
    body.text(
        "Humanitl holds every request of an AI agent until you decide. This walk chooses how \
         strictly the agent is isolated and gets one or more agents ready.",
        Style::new(),
        MARGIN,
    );
    body.blank();
    body.mark_focus();
    let (setup, skip) = if screen.skip_focused {
        (Style::new(), focused())
    } else {
        (focused(), Style::new())
    };
    body.spans(
        vec![
            Span::styled("[ Set up ]", setup),
            Span::styled("[ Skip, use the strict defaults ]", skip),
        ],
        MARGIN,
        "  ",
    );
}

fn levels(screen: &SetupScreen, body: &mut Body, theme: Theme) {
    body.text("ISOLATION LEVEL", theme.hint(), MARGIN);
    body.text(
        "How strictly a session is separated from this computer. A level only ever raises your \
         settings.",
        Style::new(),
        MARGIN,
    );
    body.blank();
    let recommended = plan::recommended(&screen.status);
    for (index, choice) in screen.levels.iter().enumerate() {
        let words = level_words(choice.level);
        let marker = if choice.available { " " } else { "×" };
        let mut label = format!("{marker} {}", words.name);
        if Some(choice.level) == recommended {
            label.push_str("  (recommended)");
        }
        let style = if index == screen.level_cursor {
            body.mark_focus();
            focused()
        } else if choice.available {
            Style::new()
        } else {
            theme.hint()
        };
        body.spans(vec![Span::styled(label, style)], MARGIN, " ");
        if choice.available {
            body.text(words.sentence, theme.hint(), MARGIN + 4);
        } else {
            body.text(&clean(&choice.reason), theme.hint(), MARGIN + 4);
        }
    }
    if screen.measuring {
        body.blank();
        body.text("Reading the agents for this level…", theme.hint(), MARGIN);
    }
    if plan::level_blocked(&screen.status) {
        if let Some(found) = &screen.status.removed_level {
            blocked(found, body, theme);
        }
    } else if let Some(refusal) = &screen.level_refusal {
        let found = &refusal.found;
        body.blank();
        body.text(found.code.as_str(), theme.key(), MARGIN);
        body.text(
            &format!("why: {}", clean(&found.why)),
            Style::new(),
            MARGIN + 2,
        );
        if let Some(fix) = found.fix.as_ref().map(fix_text) {
            body.text(&format!("fix: {}", clean(&fix)), Style::new(), MARGIN + 2);
        }
        body.text(
            if refusal.early {
                "No isolation setting was changed. Choose another level; Enter goes on."
            } else {
                "No isolation setting was changed. Choose another level; Enter finishes."
            },
            theme.hint(),
            MARGIN,
        );
    }
}

/// Die entfallene Stufe an einer Stelle, die keine Wahl hier ersetzt (GitHub
/// #297): der Befund mit seinem Schritt, und wie es danach weitergeht.
fn blocked(found: &v1::Diagnostic, body: &mut Body, theme: Theme) {
    body.blank();
    body.mark_focus();
    body.text(&clean(&found.code), theme.key(), MARGIN);
    body.text(
        &format!("why: {}", clean(&found.why)),
        Style::new(),
        MARGIN + 2,
    );
    if let Some(fix) = found.fix.as_ref().and_then(proto_fix_text) {
        body.text(&format!("fix: {}", clean(&fix)), Style::new(), MARGIN + 2);
    }
    body.text(
        "No level can be chosen here before that. Change it where the background service gets \
         it, restart the service, then run humanitl setup again.",
        theme.hint(),
        MARGIN,
    );
}

fn agents(screen: &SetupScreen, body: &mut Body, theme: Theme) {
    body.text("AGENTS", theme.hint(), MARGIN);
    body.text(
        "Space takes an agent, ←→ chooses where it comes from. Nothing is written before Enter.",
        Style::new(),
        MARGIN,
    );
    body.blank();
    for (index, row) in screen.rows.iter().enumerate() {
        let mark = if row.source.is_none() {
            "[×]"
        } else if row.used {
            "[x]"
        } else {
            "[ ]"
        };
        let found = if plan::in_depot(&row.agent) {
            "  installed in isolation"
        } else if plan::on_host(&row.agent) {
            "  found on this computer"
        } else {
            ""
        };
        let style = if index == screen.cursor {
            body.mark_focus();
            focused()
        } else if row.source.is_none() {
            theme.hint()
        } else {
            Style::new()
        };
        body.spans(
            vec![
                Span::styled(format!("{mark} {}", clean(&row.agent.display_name)), style),
                Span::styled(found.to_owned(), theme.key()),
            ],
            MARGIN,
            "",
        );
        if !row.agent.about.is_empty() {
            body.text(&clean(&row.agent.about), theme.hint(), MARGIN + 4);
        }
        if let Some(source) = row.source {
            let other = plan::sources(&row.agent).len() > 1;
            let text = if other {
                format!("‹ {} ›", source_words(source))
            } else {
                source_words(source).to_owned()
            };
            body.text(&text, Style::new(), MARGIN + 4);
            if source == HOST
                && let Some(found) = &row.agent.isolation_unavailable
            {
                body.text(&clean(&found.why), theme.hint(), MARGIN + 4);
            }
        } else {
            let why = row.agent.isolation_unavailable.as_ref().map_or_else(
                || "not found on this computer".to_owned(),
                |found| found.why.clone(),
            );
            body.text(&clean(&why), theme.hint(), MARGIN + 4);
        }
        refusal(row, body, theme);
    }
    if screen.pending_sources > 0 {
        body.blank();
        body.text("Writing where the agents come from…", theme.hint(), MARGIN);
    }
}

fn install(screen: &SetupScreen, body: &mut Body, theme: Theme) {
    body.text("INSTALL AND SIGN IN", theme.hint(), MARGIN);
    body.text(
        "The installs run one after another in a sandbox without your project. A sign-in page \
         is printed, never opened.",
        Style::new(),
        MARGIN,
    );
    body.blank();
    let chosen = screen.chosen_indices();
    if chosen.is_empty() {
        body.text(
            "No agent chosen; Finish sets the level.",
            Style::new(),
            MARGIN,
        );
    }
    for (place, index) in chosen.iter().enumerate() {
        let row = &screen.rows[*index];
        let style = if place == screen.cursor {
            body.mark_focus();
            focused()
        } else {
            Style::new()
        };
        body.spans(
            vec![
                Span::styled(clean(&row.agent.display_name), style),
                Span::styled(format!("  {}", state_word(row)), theme.key()),
            ],
            MARGIN,
            "",
        );
        match row.progress {
            Progress::Installing if !row.line.is_empty() => {
                body.text(&clean(&row.line), theme.hint(), MARGIN + 4);
            }
            Progress::Failed => {
                if let Some(found) = &row.refusal {
                    body.text(&clean(&found.why), Style::new(), MARGIN + 4);
                    if let Some(fix) = &found.fix {
                        let fix = crate::tui::settings::view::fix_text(fix);
                        body.text(&clean(&fix), theme.key(), MARGIN + 4);
                    }
                }
                body.text(
                    "r: Try again   s: Skip this agent",
                    theme.hint(),
                    MARGIN + 4,
                );
            }
            Progress::Storing => {
                body.text(
                    &crate::tui::keyring::keyring_window_hint(),
                    theme.hint(),
                    MARGIN + 4,
                );
            }
            Progress::Ready => {
                for found in &row.notes {
                    body.text(&clean(&found.why), Style::new(), MARGIN + 4);
                    if let Some(fix) = &found.fix {
                        let fix = crate::tui::settings::view::fix_text(fix);
                        body.text(&clean(&fix), theme.key(), MARGIN + 4);
                    }
                }
            }
            Progress::SignIn => {
                body.text(&sign_in_hint(row), theme.hint(), MARGIN + 4);
                if let Some(rejection) = &row.rejection {
                    body.text(&rejection_text(rejection), theme.key(), MARGIN + 4);
                } else {
                    refusal(row, body, theme);
                }
            }
            Progress::Typing => {
                let dots = "•".repeat(screen.secret.chars().count());
                body.text(
                    &format!("Access key (hidden): {dots}▏"),
                    Style::new(),
                    MARGIN + 4,
                );
            }
            _ => {}
        }
    }
    body.blank();
    let finish = if chosen.len() == screen.cursor {
        body.mark_focus();
        focused()
    } else {
        Style::new()
    };
    let finish = if screen.can_finish() {
        finish
    } else {
        finish.patch(theme.hint())
    };
    body.spans(vec![Span::styled("[ Finish ]", finish)], MARGIN, " ");
}

/// Das Wort zum Stand eines Agenten.
fn state_word(row: &Row) -> String {
    match row.progress {
        Progress::Waiting => "waiting".to_owned(),
        Progress::Installing => "installing…".to_owned(),
        Progress::Failed if row.agent.cannot_start.is_some() => "does not start".to_owned(),
        Progress::Failed => "install failed".to_owned(),
        Progress::Skipped => "skipped".to_owned(),
        Progress::SignIn | Progress::Typing => "sign in".to_owned(),
        Progress::Storing => "storing the key…".to_owned(),
        Progress::Later => format!(
            "sign in later: humanitl agents login {}",
            clean(&row.agent.agent)
        ),
        Progress::Ready => {
            let flow = v1_flow(row);
            if !plan::needs_no_sign_in(&row.agent)
                && row.source == Some(DEPOT)
                && flow == humanitl_ipc::v1::AgentLoginFlow::TerminalPrompt
            {
                "ready; it asks for its sign-in at its first start".to_owned()
            } else {
                "ready".to_owned()
            }
        }
    }
}

fn v1_flow(row: &Row) -> humanitl_ipc::v1::AgentLoginFlow {
    humanitl_ipc::v1::AgentLoginFlow::try_from(row.agent.login_flow)
        .unwrap_or(humanitl_ipc::v1::AgentLoginFlow::Unspecified)
}

/// Was `Enter` für eine wartende Anmeldung tut.
fn sign_in_hint(row: &Row) -> String {
    use humanitl_ipc::v1::AgentLoginFlow;
    match v1_flow(row) {
        AgentLoginFlow::ApiKey => "Enter: type its access key (hidden)   l: Later".to_owned(),
        AgentLoginFlow::DeviceCode => "Enter: sign in with a code shown in this terminal; the \
                                       page to enter it on is printed   l: Later"
            .to_owned(),
        _ => "Enter: sign in; the sign-in page is printed, paste the code it shows   l: Later"
            .to_owned(),
    }
}

/// Warum die letzte Anmeldung endete, nachdem der Agent den eingefügten
/// Code abwies, und was jetzt hilft (GitHub #268). Der Lauf ist vorbei,
/// also ist der Weg immer eine neue Anmeldung mit dem ganzen neuen Code.
fn rejection_text(rejection: &humanitl_ipc::v1::AgentSignInRejection) -> String {
    let why = match rejection.reason.as_str() {
        "incomplete" => "The agent said the pasted code was incomplete",
        "not_accepted" => "The agent did not accept the pasted code",
        _ => "The agent did not take the pasted code",
    };
    format!("{why}, and the sign-in ended. Enter starts a new one; copy the whole new code.")
}

/// Was der Daemon zu einer Zeile abgelehnt hat.
fn refusal(row: &Row, body: &mut Body, theme: Theme) {
    if row.progress == Progress::Failed {
        return;
    }
    if let Some(found) = &row.refusal {
        body.text(
            &format!("{}: {}", found.code.as_str(), clean(&found.why)),
            theme.key(),
            MARGIN + 4,
        );
    }
}
