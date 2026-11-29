//! `Sessions{follow: true}`: neu bauen, zusammenfassen, nur das Neueste
//! halten (ADR-0026 Punkt 1).
//!
//! Je Abonnent läuft eine Aufgabe, die den Stand neu baut, sobald ein
//! Ereignis kommt, und sonst im Takt von [`POLL_EVERY`] (Terminals, Zählung
//! der Schichten, Zustand der Sandbox melden sich nicht als Ereignis). Was
//! sich nicht geändert hat, geht nicht hinaus; ein Countdown ist keine
//! Änderung, denn die Frist steht fest.
//!
//! **Zusammenfassen.** Je Sitzung höchstens ein Schnappschuss je
//! [`MIN_GAP`] (vier je Sekunde). Ändert sich der Stand früher, wird er zum
//! Ende der Lücke neu gebaut und dann geschickt, vollständig und so neu wie
//! möglich.
//!
//! **Nur das Neueste.** Zwischen Aufgabe und Strom liegt je Sitzung ein Platz
//! (`Mailbox`), kein Puffer: Ein neuer Schnappschuss ersetzt den, den der
//! Client noch nicht gelesen hat. Ein Client, der zwei Sekunden nicht liest,
//! bekommt danach den neuesten Stand und keinen Rückstand, und ein `Lagged`
//! gibt es hier nicht.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::{Notify, oneshot};
use tokio::time::Instant;
use tokio_stream::Stream;

use super::snapshot::content_of;
use super::{StatusService, StatusSource};
use crate::server_stub::BoxStream;
use crate::v1;

/// Höchstens ein Schnappschuss je Sitzung in dieser Spanne.
pub const MIN_GAP: Duration = Duration::from_millis(250);

/// So oft wird ohne Ereignis neu gebaut.
pub const POLL_EVERY: Duration = Duration::from_secs(1);

/// Der Schlüssel des Hintergrunddiensts unter den Plätzen; keine Sitzung
/// heißt so.
const DAEMON_KEY: &str = "";

/// So viele ungelesene Enden hält ein Abonnent höchstens; das älteste fällt
/// zuerst.
pub const ENDED_MAX: usize = 64;

/// Der neueste ungelesene Stand einer Sitzung: ein Schnappschuss oder ihr
/// Ende. Was später kommt, ersetzt, was früher kam, in beide Richtungen.
#[derive(Debug)]
enum Latest {
    Snapshot(Box<v1::SessionStatus>),
    Ended,
}

/// Die Plätze eines Abonnenten: je Sitzung genau ein Stand, dazu der
/// Hintergrunddienst.
#[derive(Debug, Default)]
struct Slots {
    sessions: BTreeMap<String, Latest>,
    /// Die Sitzungen mit einem ungelesenen Ende, das älteste zuerst.
    ended: std::collections::VecDeque<String>,
    daemon: Option<v1::DaemonStatus>,
}

/// Was zwischen der Aufgabe und dem Strom eines Abonnenten liegt.
#[derive(Debug, Default)]
struct Mailbox {
    slots: Mutex<Slots>,
    notify: Arc<Notify>,
    /// Die Aufgabe ist beendet; nach dem letzten Ereignis endet der Strom.
    closed: std::sync::atomic::AtomicBool,
}

impl Mailbox {
    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Legt einen Schnappschuss ab; ein ungelesener derselben Sitzung fällt
    /// weg.
    fn put(&self, status: v1::SessionStatus) {
        let mut slots = self.slots();
        let id = status.session_id.clone();
        slots.ended.retain(|ended| *ended != id);
        slots
            .sessions
            .insert(id, Latest::Snapshot(Box::new(status)));
        drop(slots);
        self.notify.notify_one();
    }

    fn put_daemon(&self, daemon: v1::DaemonStatus) {
        self.slots().daemon = Some(daemon);
        self.notify.notify_one();
    }

    /// Die Sitzung ist beendet; ein ungelesener Schnappschuss von ihr fällt
    /// weg.
    fn put_ended(&self, session_id: String) {
        let mut slots = self.slots();
        slots.ended.retain(|ended| *ended != session_id);
        slots.ended.push_back(session_id.clone());
        slots.sessions.insert(session_id, Latest::Ended);
        while slots.ended.len() > ENDED_MAX {
            if let Some(oldest) = slots.ended.pop_front() {
                slots.sessions.remove(&oldest);
            }
        }
        drop(slots);
        self.notify.notify_one();
    }

    /// Das nächste Ereignis: der Stand jeder Sitzung in der Folge ihrer
    /// Kennungen, dann der Dienst.
    fn take(&self) -> Option<v1::SessionsEvent> {
        let mut slots = self.slots();
        let event = if let Some((id, latest)) = slots.sessions.pop_first() {
            match latest {
                Latest::Snapshot(status) => v1::sessions_event::Event::Snapshot(*status),
                Latest::Ended => {
                    slots.ended.retain(|ended| *ended != id);
                    v1::sessions_event::Event::EndedSessionId(id)
                }
            }
        } else {
            v1::sessions_event::Event::Daemon(slots.daemon.take()?)
        };
        Some(v1::SessionsEvent { event: Some(event) })
    }
}

/// Der Strom eines Abonnenten. Fällt er weg, endet seine Aufgabe.
struct Follow {
    mailbox: Arc<Mailbox>,
    waiting: Option<Pin<Box<tokio::sync::futures::OwnedNotified>>>,
    /// Hält die Aufgabe am Leben; fällt mit dem Strom.
    _alive: oneshot::Sender<()>,
}

impl Stream for Follow {
    type Item = v1::SessionsEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            if let Some(event) = self.mailbox.take() {
                self.waiting = None;
                return Poll::Ready(Some(event));
            }
            if self
                .mailbox
                .closed
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                return Poll::Ready(None);
            }
            let mailbox = Arc::clone(&self.mailbox);
            let waiting = self
                .waiting
                .get_or_insert_with(|| Box::pin(Arc::clone(&mailbox.notify).notified_owned()));
            match waiting.as_mut().poll(cx) {
                Poll::Ready(()) => self.waiting = None,
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// Der Strom von `Sessions{follow: true}`.
pub fn stream(
    service: StatusService,
    source: Arc<dyn StatusSource>,
    filter: Vec<String>,
) -> BoxStream<v1::SessionsEvent> {
    let mailbox = Arc::new(Mailbox::default());
    let (alive, gone) = oneshot::channel();
    let task = Arc::clone(&mailbox);
    tokio::spawn(async move {
        run(service, source, filter, Arc::clone(&task), gone).await;
        // Endet die Aufgabe (ein Bau, der nicht zurückkam), endet auch der
        // Strom, statt für immer zu warten.
        task.closed.store(true, std::sync::atomic::Ordering::SeqCst);
        task.notify.notify_one();
    });
    Box::pin(Follow {
        mailbox,
        waiting: None,
        _alive: alive,
    })
}

/// Was die Aufgabe je Sitzung zuletzt geschickt hat.
#[derive(Debug)]
struct Sent {
    content: Sendable,
    at: Instant,
}

#[derive(Debug, PartialEq)]
enum Sendable {
    Session(Box<v1::SessionStatus>),
    Daemon(v1::DaemonStatus),
}

/// Die Aufgabe eines Abonnenten; siehe Modulbeschreibung.
async fn run(
    service: StatusService,
    source: Arc<dyn StatusSource>,
    filter: Vec<String>,
    mailbox: Arc<Mailbox>,
    mut gone: oneshot::Receiver<()>,
) {
    let mut wakes = source.wakes();
    let mut tick = tokio::time::interval(POLL_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut sent: HashMap<String, Sent> = HashMap::new();
    let mut known: BTreeSet<String> = BTreeSet::new();
    let mut due: Option<Instant> = None;
    let mut dirty = true;
    loop {
        if dirty && due.is_none_or(|due| Instant::now() >= due) {
            let built = {
                let service = service.clone();
                let source = Arc::clone(&source);
                let filter = filter.clone();
                tokio::task::spawn_blocking(move || service.build(source.as_ref(), &filter)).await
            };
            let Ok(built) = built else {
                return;
            };
            let now = Instant::now();
            due = None;
            let mut seen = BTreeSet::new();
            let mut offers: Vec<(String, Sendable)> = built
                .sessions
                .into_iter()
                .map(|status| {
                    seen.insert(status.session_id.clone());
                    (
                        status.session_id.clone(),
                        Sendable::Session(Box::new(status)),
                    )
                })
                .collect();
            offers.push((DAEMON_KEY.to_owned(), Sendable::Daemon(built.daemon)));
            for (key, offer) in offers {
                let unchanged = sent
                    .get(&key)
                    .is_some_and(|last| same(&last.content, &offer));
                if unchanged {
                    continue;
                }
                if let Some(last) = sent.get(&key) {
                    let next = last.at + MIN_GAP;
                    if now < next {
                        due = Some(due.map_or(next, |due| due.min(next)));
                        continue;
                    }
                }
                match &offer {
                    Sendable::Session(status) => {
                        let mut status = status.as_ref().clone();
                        service.stamp(&mut status);
                        mailbox.put(status);
                    }
                    Sendable::Daemon(daemon) => mailbox.put_daemon(daemon.clone()),
                }
                sent.insert(
                    key,
                    Sent {
                        content: offer,
                        at: now,
                    },
                );
            }
            for ended in known.difference(&seen) {
                sent.remove(ended);
                mailbox.put_ended(ended.clone());
            }
            known = seen;
            dirty = due.is_some();
        }
        let sleep = due.map(tokio::time::sleep_until);
        tokio::select! {
            _ = &mut gone => return,
            awake = wakes.next() => {
                if !awake {
                    wakes = super::Wakes::None;
                }
                wakes.drain();
                dirty = true;
            }
            _ = tick.tick() => dirty = true,
            () = async { if let Some(sleep) = sleep { sleep.await } else { std::future::pending().await } } => {}
        }
    }
}

/// Ob zwei Stände gleich sind, ohne `revision` und `server_time`.
fn same(last: &Sendable, offer: &Sendable) -> bool {
    match (last, offer) {
        (Sendable::Session(last), Sendable::Session(offer)) => {
            content_of(last) == content_of(offer)
        }
        (Sendable::Daemon(last), Sendable::Daemon(offer)) => last == offer,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{ENDED_MAX, Mailbox};
    use crate::v1;

    fn snapshot(id: &str, revision: u64) -> v1::SessionStatus {
        v1::SessionStatus {
            session_id: id.to_owned(),
            revision,
            ..v1::SessionStatus::default()
        }
    }

    fn drain(mailbox: &Mailbox) -> Vec<v1::sessions_event::Event> {
        std::iter::from_fn(|| mailbox.take().and_then(|event| event.event)).collect()
    }

    /// Je Sitzung gilt nur der neueste Stand: Ein neuer Schnappschuss
    /// ersetzt ein ungelesenes Ende derselben Sitzung, ein Ende einen
    /// ungelesenen Schnappschuss. Mutationsbeweis: Enden in einer eigenen
    /// Warteschlange neben den Schnappschüssen liefern nach dem neuen
    /// Schnappschuss noch das alte Ende und machen diesen Test rot.
    #[test]
    fn a_new_snapshot_replaces_a_queued_end_and_the_other_way_round() {
        let mailbox = Mailbox::default();
        mailbox.put(snapshot("a", 1));
        mailbox.put_ended("a".to_owned());
        mailbox.put(snapshot("a", 2));
        let events = drain(&mailbox);
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(
            matches!(&events[0], v1::sessions_event::Event::Snapshot(status) if status.revision == 2)
        );

        mailbox.put(snapshot("b", 3));
        mailbox.put_ended("b".to_owned());
        let events = drain(&mailbox);
        assert_eq!(
            events,
            [v1::sessions_event::Event::EndedSessionId("b".to_owned())]
        );
    }

    /// Ungelesene Enden sind begrenzt; die ältesten fallen zuerst.
    #[test]
    fn unread_ends_are_bounded() {
        let mailbox = Mailbox::default();
        for index in 0..(ENDED_MAX + 10) {
            mailbox.put_ended(format!("s{index:04}"));
        }
        let events = drain(&mailbox);
        assert_eq!(events.len(), ENDED_MAX);
        assert!(!events.contains(&v1::sessions_event::Event::EndedSessionId(
            "s0000".to_owned()
        )));
        assert!(
            events.contains(&v1::sessions_event::Event::EndedSessionId(format!(
                "s{:04}",
                ENDED_MAX + 9
            )))
        );
    }
}
