//! Woher die Statuszeile ihren Stand bekommt (GitHub #147): das Abonnement
//! von `Sessions` und was ein Anschluss vor dem `Open` davon braucht.

use std::time::{Duration, SystemTime};

use humanitl_ipc::client::Client;
use humanitl_ipc::v1;

use super::{Board, Chosen, Kind, READY_WAIT, fits, outer_size, session_size};
use crate::status_text::Style;

/// Abonniert den Status aller Sitzungen (`Sessions`, `follow`). `None`, wenn
/// der Hintergrunddienst es nicht kann (ein älterer antwortet
/// `UNIMPLEMENTED`) oder es scheitert: Dann bleibt der Anschluss, wie er
/// vor GitHub #147 war, ohne Zeile und ohne Hinweis.
///
/// Gefragt wird nach allen Sitzungen und nicht nach der Kennung der eigenen:
/// Die kennt der Client vor dem `Open` nicht. Ein Daemon führt eine Sitzung
/// (ADR-0024 Punkt 12); [`Board`] behält die, deren Sandbox angeschlossen
/// ist, oder die erste.
pub async fn subscribe(client: &mut Client) -> Option<tonic::Streaming<v1::SessionsEvent>> {
    client
        .sessions(v1::SessionsRequest {
            session_ids: Vec::new(),
            follow: true,
        })
        .await
        .ok()
        .map(tonic::Response::into_inner)
}

/// Das nächste Ereignis des Abonnements; `None`, wenn es endet oder
/// scheitert. Ohne Abonnement nie.
pub async fn next(
    stream: &mut Option<tonic::Streaming<v1::SessionsEvent>>,
) -> Option<v1::sessions_event::Event> {
    match stream {
        Some(stream) => loop {
            match stream.message().await {
                Ok(Some(v1::SessionsEvent { event: Some(event) })) => return Some(event),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        },
        None => std::future::pending().await,
    }
}

/// Wartet höchstens `limit`, bis `board` den ersten Stand hat. Endet das
/// Abonnement dabei, ist es danach `None`.
///
/// Der Hintergrunddienst meldet sich nach den Schnappschüssen aller
/// Sitzungen: Kommt er ohne die eigene, gibt es sie noch nicht (ein neues
/// `humanitl go`), und das Warten endet sofort statt nach `limit`.
pub async fn wait_ready(
    stream: &mut Option<tonic::Streaming<v1::SessionsEvent>>,
    board: &mut Board,
    limit: Duration,
) {
    let _ = tokio::time::timeout(limit, async {
        while !board.ready() && !board.knows_daemon() {
            let Some(event) = next(stream).await else {
                *stream = None;
                return;
            };
            board.apply(event, SystemTime::now());
        }
    })
    .await;
}

/// Zeichensatz und Farbe der Zeile: UTF-8 nach dem Gebietsschema, Farbe
/// nur an einem Terminal und ohne `NO_COLOR` oder `TERM=dumb`; die Zeile
/// wird auch ohne Farbe neu gezeichnet.
#[must_use]
pub fn style(env: &humanitl_config::Env, terminal: bool) -> Style {
    Style {
        utf8: crate::cmd::sessions::watch::utf8_locale(
            env.get("LC_ALL"),
            env.get("LC_CTYPE"),
            env.get("LANG"),
        ),
        colour: crate::render::colour_allowed(env.get("NO_COLOR"), env.get("TERM"), terminal),
    }
}

/// Der Status eines Anschlusses, bevor er beginnt: das Abonnement, ob die
/// Zeile frei gehalten wird, die Größe des Terminals und der erste Stand.
#[derive(Debug)]
pub struct Setup {
    /// Die Art.
    pub kind: Kind,
    /// `Sessions`, wenn der Hintergrunddienst es liefert.
    pub status: Option<tonic::Streaming<v1::SessionsEvent>>,
    /// Ob die Zeile frei gehalten wird: `row` und ein Abonnement.
    pub reserve: bool,
    /// Die Größe des eigenen Terminals beim Anschluss.
    pub outer: (u32, u32),
    /// Der Stand.
    pub board: Board,
}

impl Setup {
    /// Abonniert den Status vor dem `Open`: Nur ein Hintergrunddienst, der
    /// ihn liefert, bekommt die Sitzung eine Zeile kleiner. `plain` wartet
    /// kurz auf den ersten Stand, damit die Zeile vor dem Anschluss etwas
    /// sagt.
    pub async fn open(client: &mut Client, kind: Kind, sandbox: &str, chosen: Chosen) -> Self {
        let mut status = if kind == Kind::Off {
            None
        } else {
            subscribe(client).await
        };
        let mut board = Board::new(sandbox, chosen);
        if kind == Kind::Plain {
            wait_ready(&mut status, &mut board, READY_WAIT).await;
        }
        Self {
            kind,
            reserve: kind == Kind::Row && status.is_some(),
            status,
            outer: outer_size(),
            board,
        }
    }

    /// Die Größe, mit der die Sitzung geöffnet wird.
    #[must_use]
    pub fn session_size(&self) -> (u32, u32) {
        session_size(self.reserve, self.outer)
    }

    /// Ob der Hinweis auf ein zu kleines Terminal fällig ist: nur an einem,
    /// das seine Größe nennt.
    #[must_use]
    pub fn too_small(&self) -> bool {
        self.reserve && self.outer != (0, 0) && !fits(self.outer)
    }

    /// In `plain` die Zeilen, bevor der Schirm dem Agenten gehört; sonst
    /// keine.
    pub fn plain_before(&mut self, columns: usize, utf8: bool) -> Vec<String> {
        if self.kind == Kind::Plain {
            self.board.plain_lines(columns, SystemTime::now(), utf8)
        } else {
            Vec::new()
        }
    }
}
