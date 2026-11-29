//! Der Stand jeder Sitzung: die RPC `Sessions` (ADR-0026 Punkt 1, GitHub
//! #144).
//!
//! Ein Aufruf beantwortet, was eine Sitzung gerade tut: wie viele Anfragen
//! warten und bis wann, welcher Agent mit welchem Modellserver auf welcher
//! Isolationsstufe läuft, wie der Ordner liegt, wer eine Anfrage ohne Regel
//! entscheidet, welche Änderungen warten, was zuletzt nicht zugestellt wurde
//! und wie viele Fristen abliefen. Kein Client faltet dafür Ereignisse selbst
//! (ADR-0018).
//!
//! Aufbau:
//!
//! - [`snapshot`] baut einen Schnappschuss aus Werten, rein und ohne
//!   Laufzeit;
//! - [`changes`] zählt die Einträge einer Schicht, abseits der Laufzeit;
//! - [`follow`] hält je Abonnent und Sitzung nur den neuesten Schnappschuss
//!   und schickt höchstens vier je Sekunde und Sitzung;
//! - dieser Modul verbindet beides mit der Quelle ([`StatusSource`]), die
//!   der Daemon und der Fake je auf ihre Weise füllen.
//!
//! `revision` gehört dem Dienst, nicht dem Strom: Sie steigt um eins, sobald
//! sich der Inhalt eines Schnappschusses einer Sitzung ändert, für jeden
//! Abonnenten gleich. Ein Client, der neu verbindet, sieht so nie eine
//! kleinere Zahl für einen neueren Stand.

pub mod changes;
pub mod follow;
pub mod outcomes;
pub mod snapshot;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use humanitl_core::{Diagnostic, FlowEvent};
use tokio::sync::broadcast;

use self::changes::LayerCounter;
use self::snapshot::{Holding, Inputs, SessionFacts, build, content_of, daemon_status};
use crate::server_stub::BoxStream;
use crate::v1;

/// Die Fähigkeit in `Info.capabilities`.
pub const CAPABILITY: &str = "sessions.status";

/// Woher der Stand kommt: der Daemon aus Sandbox, Warteschlange und
/// Registry, der Fake aus seinem Szenario.
pub trait StatusSource: Send + Sync + 'static {
    /// Jede laufende Sitzung. Darf blockieren; der Dienst ruft es abseits
    /// der Laufzeit.
    fn sessions(&self) -> Vec<SessionFacts>;
    /// Die Warteschlange aller Sitzungen.
    fn holding(&self) -> Holding;
    /// Was die Anfragen von `session_id` ergaben: abgelaufene Fristen, die
    /// letzte nicht zugestellte Anfrage, die letzte Adresse der Durchreiche.
    /// `detached` ist der Beginn des Abschnitts ohne Terminal, dessen
    /// Zähler `Outcomes::since_detach` trägt; `None`, solange eines hängt.
    fn outcomes(&self, session_id: &str, detached: Option<SystemTime>) -> self::outcomes::Outcomes;
    /// Ob das Abfangen pausiert ist (HUM-407).
    fn paused(&self) -> bool;
    /// Was den Hintergrunddienst weniger als ganz arbeiten lässt.
    fn problems(&self) -> Vec<Diagnostic>;
    /// Die Fassung des Hintergrunddiensts.
    fn version(&self) -> String;
    /// Der Strom, auf dessen Ereignisse hin neu gebaut wird.
    fn wakes(&self) -> Wakes;
}

/// Worauf ein Abonnent hört, um neu zu bauen.
#[derive(Debug)]
pub enum Wakes {
    /// Die Ereignisse des Daemons.
    Core(broadcast::Receiver<FlowEvent>),
    /// Die Ereignisse des Fakes, schon in der Wire-Form.
    Wire(broadcast::Receiver<v1::FlowEvent>),
    /// Keine; gebaut wird nur im Takt.
    None,
}

impl Wakes {
    /// Wartet auf das nächste Ereignis; `false`, wenn der Strom endet. Ein
    /// verpasstes Ereignis weckt ebenso: Gebaut wird ohnehin der ganze
    /// Stand.
    pub async fn next(&mut self) -> bool {
        match self {
            Self::Core(events) => !matches!(
                events.recv().await,
                Err(broadcast::error::RecvError::Closed)
            ),
            Self::Wire(events) => !matches!(
                events.recv().await,
                Err(broadcast::error::RecvError::Closed)
            ),
            Self::None => std::future::pending().await,
        }
    }

    /// Nimmt, was schon wartet, ohne zu warten.
    pub fn drain(&mut self) {
        match self {
            Self::Core(events) => {
                while !matches!(
                    events.try_recv(),
                    Err(broadcast::error::TryRecvError::Empty
                        | broadcast::error::TryRecvError::Closed)
                ) {}
            }
            Self::Wire(events) => {
                while !matches!(
                    events.try_recv(),
                    Err(broadcast::error::TryRecvError::Empty
                        | broadcast::error::TryRecvError::Closed)
                ) {}
            }
            Self::None => {}
        }
    }
}

/// Ein Bau aller Sitzungen und des Hintergrunddiensts.
#[derive(Debug, Clone, Default)]
pub struct Built {
    /// Je Sitzung ein Schnappschuss mit `server_time`; `revision` vergibt
    /// erst [`StatusService::stamp`], wenn er hinausgeht.
    pub sessions: Vec<v1::SessionStatus>,
    /// Der Hintergrunddienst.
    pub daemon: v1::DaemonStatus,
}

/// Der Dienst hinter `Sessions`: das Gedächtnis von `revision` und der
/// Zählung der Schichten. Billig zu klonen.
#[derive(Debug, Clone, Default)]
pub struct StatusService {
    shared: Arc<Shared>,
}

#[derive(Debug, Default)]
struct Shared {
    /// Je Sitzung der letzte Inhalt und seine `revision`.
    revisions: Mutex<HashMap<String, (v1::SessionStatus, u64)>>,
    layers: LayerCounter,
}

impl StatusService {
    /// Ein Dienst ohne Gedächtnis.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Baut den Stand jeder Sitzung, die `filter` nennt (leer: jede), und
    /// den Stand des Hintergrunddiensts über alle. Blockiert: Die Quelle
    /// liest Profile, die Zählung läuft über die Platte.
    #[must_use]
    pub fn build(&self, source: &dyn StatusSource, filter: &[String]) -> Built {
        let now = SystemTime::now();
        let facts = source.sessions();
        let holding = source.holding();
        let paused = source.paused();
        let mut all = Vec::with_capacity(facts.len());
        for session in &facts {
            let counts = self.shared.layers.counts(&session.layers, now);
            let outcomes = source.outcomes(
                &session.sandbox.session_id,
                self::snapshot::detached_since(session),
            );
            all.push(build(&Inputs {
                facts: session,
                holding: &holding,
                outcomes: &outcomes,
                paused,
                layers: &counts,
                now,
            }));
        }
        let daemon = daemon_status(&source.version(), source.problems(), &all);
        let sessions = all
            .into_iter()
            .filter(|status| filter.is_empty() || filter.contains(&status.session_id))
            .collect();
        Built { sessions, daemon }
    }

    /// Setzt die `revision` eines Schnappschusses, der jetzt hinausgeht:
    /// dieselbe wie zuletzt, wenn sich nichts geändert hat, sonst eins mehr.
    /// Vergeben wird beim Senden und nicht beim Bauen, damit ein Stand, den
    /// das Zusammenfassen nie schickt, keine Nummer verbraucht.
    pub fn stamp(&self, status: &mut v1::SessionStatus) {
        status.revision = self.revision(status);
    }

    fn revision(&self, status: &v1::SessionStatus) -> u64 {
        let content = content_of(status);
        let mut revisions = self
            .shared
            .revisions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let entry = revisions
            .entry(status.session_id.clone())
            .or_insert_with(|| (content.clone(), 0));
        if entry.1 == 0 || entry.0 != content {
            entry.0 = content;
            entry.1 += 1;
        }
        entry.1
    }

    /// Die Antwort auf `Sessions`: ohne `follow` je Sitzung ein Schnappschuss
    /// und einmal der Hintergrunddienst, dann das Ende; mit `follow` danach
    /// jeder geänderte Stand ([`follow`]).
    #[must_use]
    pub fn answer(
        &self,
        source: Arc<dyn StatusSource>,
        request: v1::SessionsRequest,
    ) -> BoxStream<v1::SessionsEvent> {
        if request.follow {
            return follow::stream(self.clone(), source, request.session_ids);
        }
        let service = self.clone();
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        tokio::spawn(async move {
            let filter = request.session_ids;
            let builder = service.clone();
            let built =
                tokio::task::spawn_blocking(move || builder.build(source.as_ref(), &filter)).await;
            let Ok(built) = built else {
                return;
            };
            for event in events_of(&service, built) {
                if tx.send(event).await.is_err() {
                    return;
                }
            }
        });
        Box::pin(tokio_stream::wrappers::ReceiverStream::new(rx))
    }
}

/// Die Ereignisse eines Baus: erst die Sitzungen, dann der Dienst.
fn events_of(service: &StatusService, built: Built) -> Vec<v1::SessionsEvent> {
    built
        .sessions
        .into_iter()
        .map(|mut status| {
            service.stamp(&mut status);
            v1::SessionsEvent {
                event: Some(v1::sessions_event::Event::Snapshot(status)),
            }
        })
        .chain(std::iter::once(v1::SessionsEvent {
            event: Some(v1::sessions_event::Event::Daemon(built.daemon)),
        }))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
