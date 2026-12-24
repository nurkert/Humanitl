//! Die Wartungssitzung des Agent-Depots (HUM-563, ADR-0023 Punkt 5).
//!
//! `Agents.install` und `Agents.update` starten hier einen Wartungslauf: eine
//! Sandbox wie jede andere dieses Dienstes, mit Terminal, den drei Garantien
//! und dem Proxy, aber ohne Projekt. Den Lauf bereitet
//! [`humanitl_sandbox::agent::depot::maintenance`] vor; dieses Modul gibt ihm
//! die Sitzung:
//!
//! - **Kein `/work`.** Der Arbeitsordner des Laufs steht an der Stelle des
//!   Projekts, aber unter [`MAINTENANCE_HOME_DST`], und ist sein `HOME`. Das
//!   Sandbox-Profil der Konfiguration gilt ohne seine Erweiterungen
//!   (`mounts.extra_ro`, `mounts.extra_rw`): Der Lauf sieht nichts vom Host
//!   außer dem, was jede Sitzung sieht. Die Host-Installationen des Agenten
//!   sind verdeckt, damit der Lauf kein Programm des Hosts übernimmt. Der
//!   Wächter des Depots prüft diese Form in jedem Backend
//!   ([`humanitl_sandbox::agent::depot::guard`]).
//! - **Die Regeln des Laufs.** Die `allow`-Regeln für die Hosts des Rezepts
//!   gehen als Sitzungsregeln (`Expiry::Session`) in den Regelspeicher und
//!   nach dem Ende wieder hinaus; die gespeicherten Regeln berührt der Lauf
//!   nie. Die mitgelieferte Gruppe ist für die Dauer des Laufs nur
//!   `rules/default.yaml`, ohne Durchreiche zum Sprachmodell und ohne Regeln
//!   eines Profils: Ohne Halt gehen nur die Hosts des Rezepts hinaus (und was
//!   der Mensch selbst als Regel hinterlegt hat).
//! - **Kein Briefing, kein Adapter.** Das Kommando ist `/bin/sh -c` mit dem
//!   Skript des Rezepts; kein Agent-Adapter trägt etwas bei.
//! - **Vor dem Start** sucht der Daemon die Programme des Hosts, die das
//!   Rezept nennt, so wie der Lauf sie finden wird (GitHub #188,
//!   [`humanitl_sandbox::agent::depot::host_programs`]). Fehlt eines, steht
//!   `AGENT_021` als Ablehnung im Plan: Sie kommt nach den Ablehnungen des
//!   Backends (`AGENT_015` unter macOS bleibt die erste), und keine Sandbox
//!   startet.
//! - **Nach dem Ende** übernimmt `MaintenanceRun::commit` das Ergebnis, nur
//!   wenn der Lauf mit 0 endete und die Garantien grün waren. Das Ergebnis
//!   steht danach in [`Inner::maintenance`] und in `Agents.status`.
//! - **Die Ursache eines Fehlschlags.** Für Installation und Update liest ein
//!   Faden zwischen Lauf und Terminal mit und behält das Ende der Ausgabe
//!   ([`keep_run_output`], ein begrenzter Puffer). Endet der Lauf mit einem
//!   Fehler, nennt `AGENT_011` den Exit-Status und die letzten Zeilen,
//!   bereinigt, maskiert und begrenzt
//!   ([`humanitl_sandbox::agent::depot::run_output`]). Anmeldung und
//!   Konfiguration bekommen keinen solchen Faden: Ihre Ausgabe steht in
//!   keinem Befund und in keiner Log-Zeile. Lässt sich der Faden nicht
//!   anlegen, läuft die Installation trotzdem, ihre Ausgabe geht ungelesen
//!   ans Terminal, und der Befund sagt, dass sie nicht gelesen werden konnte
//!   ([`KeptOutput::Unread`]).
//!
//! Der Dienst hält eine Sandbox: Ein Lauf braucht den Anspruch auf den Start
//! wie jede Sitzung und wird abgelehnt, solange eine andere läuft.
//!
//! Anmeldung und Konfigurationslauf (HUM-520) sind Wartungsläufe derselben
//! Art, die statt eines Rezepts das Programm des Depots starten; was für sie
//! anders ist, steht in [`super::account`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use humanitl_config::{Config, SandboxMode, WorkMode};
use humanitl_core::diagnostics::codes;
use humanitl_core::ids::RuleId;
use humanitl_core::{Diagnostic, SecretMasks, Severity};
use humanitl_sandbox::agent::depot::host_programs::HostSearch;
use humanitl_sandbox::agent::depot::maintenance::{
    self as depot_maintenance, MAINTENANCE_HOME_DST,
};
use humanitl_sandbox::agent::depot::node_gate::{self, Look, NodeGate};
use humanitl_sandbox::agent::depot::{
    Committed, DepotSession, KnownAgent, Maintenance, MaintenanceRequest, MaintenanceRun,
    MaintenanceTask, ReservedAgent, RunEnd, RunStep, RunTail,
};
use humanitl_sandbox::{LaunchOptions, MountPolicy, OutputChunk, SandboxProfile, SessionContext};
use tokio::sync::mpsc;

use super::{
    BackendPick, CA_BUNDLE_FILE, ENV_SESSION, EVENT_BUFFER, Inner, LevelSource, Prepared,
    SandboxService, SessionState, StartClaim, already_running, joined_failed, leaving_daemon, lock,
    shim_path,
};
use crate::session::{SessionRequest, bundled_rules};
use crate::{convert, v1};

/// `running`: der Lauf geht.
pub const STATE_RUNNING: &str = "running";
/// `done`: das Ergebnis ist übernommen, `current` nennt die Version.
pub const STATE_DONE: &str = "done";
/// `failed`: nichts übernommen, das Depot ist wie vorher.
pub const STATE_FAILED: &str = "failed";
/// `confirm`: ein Konfigurationslauf wartet auf die Bestätigung (HUM-520).
pub const STATE_CONFIRM: &str = "confirm";
/// `cancelled`: ein Mensch hat den laufenden Lauf abgebrochen (GitHub #236);
/// nichts wurde übernommen, das Depot ist wie vorher, und kein Befund steht
/// an ihm.
pub const STATE_CANCELLED: &str = "cancelled";
/// `deferred`: ein automatisches Update wich dem Start eines Menschen
/// (GitHub #203); nichts wurde übernommen, die nächste Runde versucht es
/// wieder. Nur die Antwort an den Aufrufer, nie ein Eintrag des Status.
pub const STATE_DEFERRED: &str = "deferred";

/// Wie lange ein Start auf das Ende eines abgebrochenen automatischen
/// Updates wartet (GitHub #203).
const PREEMPT_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Wo ein laufender Wartungslauf zwischen Sandbox und Übernahme steht
/// (GitHub #236). Geändert nur unter dem Schloss von `Inner::maintenance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunPhase {
    /// Ein Mensch hat abgebrochen; die Übernahme übernimmt nichts.
    Cancelled,
    /// Die Übernahme hat begonnen; ein Abbruch kommt zu spät.
    TakingOver,
}

/// Was ein Abbruch unter dem Schloss vorfand (GitHub #236).
#[derive(Debug, Clone, PartialEq, Eq)]
enum CancelClaim {
    /// Kein laufender Lauf dieses Agenten.
    NothingRuns,
    /// Die Übernahme hat schon begonnen; der Lauf endet mit ihrem Ergebnis.
    TooLate,
    /// Der Abbruch gilt; die Sandbox mit dieser Kennung endet.
    Claimed(String),
}

/// Nimmt die Phase der Übernahme eines Laufs wieder heraus, sobald ihr
/// Ergebnis steht (GitHub #236).
struct TakeoverPhase {
    inner: Arc<Inner>,
    agent: &'static str,
}

impl Drop for TakeoverPhase {
    fn drop(&mut self) {
        let _runs = lock(&self.inner.maintenance);
        let mut phases = lock(&self.inner.run_phases);
        if phases.get(self.agent) == Some(&RunPhase::TakingOver) {
            phases.remove(self.agent);
        }
    }
}

/// Wie oft ein laufender Lauf gefragt wird, ob seine Version auf dem Node.js
/// einer Sitzung läuft (GitHub #307).
const NODE_GATE_POLL: std::time::Duration = std::time::Duration::from_millis(250);

/// Wie lange ein Abbruch auf das Ende des Laufs wartet, bevor er antwortet
/// (GitHub #236): Danach nennt die Antwort `cancelled` statt `running`.
const CANCEL_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Das automatische Update, das gerade den Anspruch auf den Start hält
/// (GitHub #203).
#[derive(Debug)]
pub(crate) struct AutoUpdateRun {
    /// Der Agent.
    agent: String,
    /// Gesetzt, sobald ein Start es abbricht.
    deferred: Arc<AtomicBool>,
}

/// Hält die Anmeldung eines automatischen Updates, solange sein Anspruch
/// lebt, und nimmt sie beim Ende wieder heraus.
struct AutomaticGuard {
    inner: Arc<Inner>,
}

impl AutoUpdateRun {
    /// Die Anmeldung eines automatischen Updates von `agent`, für Tests.
    #[cfg(test)]
    pub(crate) fn new(agent: &str, deferred: Arc<AtomicBool>) -> Self {
        Self {
            agent: agent.to_owned(),
            deferred,
        }
    }
}

impl Drop for AutomaticGuard {
    fn drop(&mut self) {
        lock(&self.inner.automatic).take();
    }
}

impl SandboxService {
    /// Startet eine Installation oder ein Update von `agent` (HUM-563).
    ///
    /// Die Antwort kommt, sobald der Lauf steht (`state = running` mit der
    /// Kennung seiner Sandbox), oder sofort, wenn keiner nötig ist: Die
    /// verlangte Version liegt schon im Depot (`done`, ohne Sandbox).
    ///
    /// # Errors
    ///
    /// `AGENT_015` für einen Agenten ohne Rezept oder ein Backend, das keinen
    /// Lauf trägt; `CLI_005`, solange eine Sitzung läuft; `IPC_006`, wenn der
    /// Daemon endet; die Befunde von `prepare` (`AGENT_008`, `AGENT_011` mit
    /// dem Schritt `pin`, `AGENT_013`) und des Starts.
    pub async fn maintain(
        &self,
        agent: &str,
        task: MaintenanceTask,
        version: Option<String>,
    ) -> Result<v1::AgentMaintenance, Diagnostic> {
        Arc::clone(&self.inner)
            .maintain(agent, task, version, None)
            .await
    }

    /// Ein automatisches Update von `agent` auf `version` (GitHub #203):
    /// derselbe Lauf wie [`SandboxService::maintain`], aber ein Start eines
    /// Menschen bricht ihn ab, solange er den Anspruch hält. Dann setzt der
    /// Dienst `deferred`, übernimmt nichts, vergisst den Lauf und antwortet
    /// mit dem Zustand `deferred`, wenn der Abbruch vor dem Start kam.
    ///
    /// # Errors
    ///
    /// Wie [`SandboxService::maintain`].
    pub async fn maintain_automatic(
        &self,
        agent: &str,
        version: String,
        deferred: Arc<AtomicBool>,
    ) -> Result<v1::AgentMaintenance, Diagnostic> {
        Arc::clone(&self.inner)
            .maintain(
                agent,
                MaintenanceTask::Update,
                Some(version),
                Some(deferred),
            )
            .await
    }

    /// Der letzte Wartungslauf je Agent in diesem Daemon; ein laufender
    /// trägt seine letzte Zeile als Fortschritt (GitHub #231) und eine
    /// laufende Anmeldung ihren Gerätecode (GitHub #236), beide bereinigt
    /// und mit jedem Geheimnis maskiert, das der Daemon kennt. Eine laufende
    /// Installation oder ein laufendes Update nennt dazu seinen Schritt
    /// (GitHub #247); die Zeile ist dann die des Schritts
    /// ([`RunStep::line`]).
    #[must_use]
    pub fn maintenance_runs(&self) -> std::collections::BTreeMap<String, v1::AgentMaintenance> {
        let mut runs = lock(&self.inner.maintenance).clone();
        let tails = lock(&self.inner.run_tails).clone();
        let steps = lock(&self.inner.run_steps).clone();
        let masks = self
            .inner
            .recorder
            .as_ref()
            .map(humanitl_recorder::Recorder::masks)
            .unwrap_or_default();
        for (agent, run) in &mut runs {
            if run.state != STATE_RUNNING {
                // A code is good only while its run goes.
                run.device_code = None;
                continue;
            }
            if let Some(code) = run.device_code.as_mut() {
                mask_device_code(code, &masks);
            }
            let line = tails.get(agent).map(|tail| lock(tail).last_line(&masks));
            if let Some(step) = steps.get(agent) {
                run.progress = step.line(line.flatten());
                run.step = Some(step_to_proto(step));
            } else if let Some(line) = line {
                run.progress = line.unwrap_or_default();
            }
        }
        runs
    }

    /// Bricht den laufenden Wartungslauf von `agent` ab (GitHub #236): Seine
    /// Sandbox endet, nichts wird übernommen, und der Lauf steht danach auf
    /// `cancelled`. Die Antwort kommt, sobald der Lauf nicht mehr geht,
    /// höchstens nach 30 s.
    ///
    /// Ohne laufenden Lauf dieses Agenten, auch beim zweiten Abbruch,
    /// ändert sich nichts, und die Antwort ist `Ok`: Ein Abbruch, der zu spät
    /// kommt, ist kein Fehler. Den Lauf eines anderen Agenten berührt er nie.
    ///
    /// # Errors
    ///
    /// `AGENT_015` für einen Agenten, den die isolierte Installation nicht
    /// kennt.
    pub async fn cancel_maintenance(&self, agent: &str) -> Result<(), Diagnostic> {
        Arc::clone(&self.inner).cancel_maintenance(agent).await
    }
}

/// Der Schritt eines Laufs, wie der Vertrag ihn nennt (GitHub #247).
fn step_to_proto(step: &RunStep) -> v1::AgentRunStep {
    v1::AgentRunStep {
        key: step.key().to_owned(),
        values: step
            .values()
            .into_iter()
            .map(|(name, value)| v1::AgentRunStepValue {
                name: name.to_owned(),
                value: value.to_owned(),
            })
            .collect(),
    }
}

/// Bereinigt und maskiert den Gerätecode einer Anmeldung (GitHub #236) wie
/// jede Ausgabe eines Laufs: ohne Steuerzeichen, jedes bekannte Geheimnis
/// maskiert, im Code wie in seiner Adresse.
fn mask_device_code(code: &mut v1::AgentDeviceCode, masks: &SecretMasks) {
    let clean = |text: &str| {
        masks
            .apply(&humanitl_core::sanitize_text(text))
            .into_owned()
    };
    code.code = clean(&code.code);
    if let Some(address) = code.address.as_mut() {
        address.url = clean(&address.url);
    }
}

/// Was nach dem Ende eines Laufs übernommen wird.
pub(super) enum Job {
    /// Installation oder Update (HUM-563).
    Install(Box<MaintenanceRun>),
    /// Anmeldung oder Konfiguration (HUM-520).
    Agent(Box<humanitl_sandbox::agent::depot::account::AgentRun>),
}

impl Job {
    fn agent(&self) -> &'static KnownAgent {
        match self {
            Self::Install(run) => run.agent(),
            Self::Agent(run) => run.agent(),
        }
    }

    /// Was dieser Lauf tut.
    fn task(&self) -> MaintenanceTask {
        match self {
            Self::Install(run) => run.kind().task,
            Self::Agent(run) => run.task(),
        }
    }

    /// Der Puffer für das Ende der Ausgabe dieses Laufs (GitHub #188): einer
    /// für Installation und Update, keiner für Anmeldung und Konfiguration.
    /// Deren Ausgabe kann eine Anmelde-URL, einen eingefügten Code oder die
    /// Konfiguration des Agenten zeigen und wird nirgends behalten. Die
    /// Entscheidung fällt an genau einer Stelle, nach der Aufgabe
    /// ([`RunTail::for_task`]).
    fn output_tail(&self) -> Option<RunTail> {
        RunTail::for_task(self.task())
    }
}

/// Was aus der Ausgabe eines Laufs für seinen Befund wird (GitHub #188).
pub(super) enum KeptOutput {
    /// Nichts wird behalten: Anmeldung und Konfiguration.
    NotKept,
    /// Das Ende der Ausgabe, geteilt zwischen dem Faden, der mitliest, und
    /// der Übernahme.
    Kept(Arc<Mutex<RunTail>>),
    /// Das Ende sollte behalten werden, aber der Faden, der mitliest, ließ
    /// sich nicht anlegen. Die Ausgabe ging ungelesen ans Terminal.
    Unread,
}

impl KeptOutput {
    /// Wie der Lauf endete, mit dem, was von seiner Ausgabe bekannt ist:
    /// maskiert mit `masks`, bereinigt und begrenzt
    /// ([`humanitl_sandbox::agent::depot::run_output`]).
    fn run_end(&self, code: Option<i32>, check_failed: bool, masks: &SecretMasks) -> RunEnd {
        match self {
            Self::NotKept => RunEnd::new(code, check_failed, None, masks),
            Self::Kept(tail) => {
                let tail = lock(tail).clone();
                RunEnd::new(code, check_failed, Some(&tail), masks)
            }
            Self::Unread => RunEnd::unread(code, check_failed),
        }
    }
}

/// Was der Faden tut, der mitliest; an [`keep_run_output_with`] übergeben.
type Reader = Box<dyn FnOnce() + Send + 'static>;

/// Ein Leser zwischen Lauf und Terminal, der das Ende der Ausgabe behält
/// (GitHub #188). Zurück kommen der Sender für den Start und der Puffer.
///
/// Der Puffer ist begrenzt, während der Lauf geht
/// ([`humanitl_sandbox::agent::depot::run_output::TAIL_BYTES`]): Ein Lauf, der
/// endlos schreibt, füllt keinen Speicher. Jedes Stück steht im Puffer, bevor
/// es weitergeht; liest [`Inner::attend`] die Ausgabe zu Ende, ist der Puffer
/// deshalb vollständig. Für einen Lauf ohne Puffer ([`Job::output_tail`])
/// geht die Ausgabe unverändert durch, und niemand liest mit.
pub(super) fn keep_run_output(
    tail: Option<RunTail>,
    forward: std::sync::mpsc::Sender<OutputChunk>,
) -> (std::sync::mpsc::Sender<OutputChunk>, KeptOutput) {
    keep_run_output_with(tail, forward, |reader| {
        std::thread::Builder::new()
            .name("run-output".to_owned())
            .spawn(reader)
            .map(drop)
    })
}

/// Wie [`keep_run_output`]; `spawn` legt den Faden an, der mitliest.
///
/// Scheitert `spawn`, scheitert der Lauf deshalb nicht: Die Ausgabe geht
/// dann ohne Leser direkt an `forward`, eine Warnung steht im Log, und der
/// Befund eines Fehlschlags sagt, dass die Ausgabe nicht gelesen werden
/// konnte ([`KeptOutput::Unread`]), statt zu behaupten, der Lauf habe nichts
/// geschrieben.
fn keep_run_output_with(
    tail: Option<RunTail>,
    forward: std::sync::mpsc::Sender<OutputChunk>,
    spawn: impl FnOnce(Reader) -> std::io::Result<()>,
) -> (std::sync::mpsc::Sender<OutputChunk>, KeptOutput) {
    let Some(tail) = tail else {
        return (forward, KeptOutput::NotKept);
    };
    let kept = Arc::new(Mutex::new(tail));
    let into = Arc::clone(&kept);
    let (tx, rx) = std::sync::mpsc::channel::<OutputChunk>();
    // The reader owns its sender; this one stays for the case that no
    // reader starts.
    let direct = forward.clone();
    let reader: Reader = Box::new(move || {
        for chunk in rx {
            lock(&into).push(&chunk.bytes);
            if forward.send(chunk).is_err() {
                // Nobody reads the terminal any more; the end of the
                // output is still kept.
            }
        }
    });
    match spawn(reader) {
        Ok(()) => (tx, KeptOutput::Kept(kept)),
        Err(error) => {
            tracing::warn!(
                %error,
                "the reader of a maintenance run's output could not be started; the run goes on, \
                 and a finding about it will not carry its output"
            );
            (direct, KeptOutput::Unread)
        }
    }
}

/// Die Antwort auf ein automatisches Update, das einem Start wich
/// (GitHub #203).
fn deferred_outcome(task: MaintenanceTask) -> v1::AgentMaintenance {
    v1::AgentMaintenance {
        task: task.as_str().to_owned(),
        state: STATE_DEFERRED.to_owned(),
        ..v1::AgentMaintenance::default()
    }
}

/// Ob ein Start das automatische Update mit `deferred` abgebrochen hat.
fn gave_way(deferred: Option<&Arc<AtomicBool>>) -> bool {
    deferred.is_some_and(|deferred| deferred.load(Ordering::SeqCst))
}

impl Inner {
    /// Meldet ein automatisches Update von `agent` an, solange der
    /// zurückgegebene Wächter lebt (GitHub #203); `None` für ein Update von
    /// Hand.
    fn register_automatic(
        self: &Arc<Self>,
        agent: &str,
        deferred: Option<&Arc<AtomicBool>>,
    ) -> Option<AutomaticGuard> {
        let deferred = deferred?;
        *lock(&self.automatic) = Some(AutoUpdateRun {
            agent: agent.to_owned(),
            deferred: Arc::clone(deferred),
        });
        Some(AutomaticGuard {
            inner: Arc::clone(self),
        })
    }

    /// Nach dem Ende eines Laufs: Hat ein Start das automatische Update
    /// abgebrochen und ist nichts übernommen, vergisst der Dienst den Lauf
    /// (kein Fehlschlag, kein Hinweis) und sagt `true` (GitHub #203).
    fn gave_way_to_a_start(&self, agent: &str, succeeded: bool) -> bool {
        let preempted = lock(&self.automatic)
            .as_ref()
            .is_some_and(|run| run.deferred.load(Ordering::SeqCst));
        if !preempted || succeeded {
            return false;
        }
        lock(&self.maintenance).remove(agent);
        tracing::info!(
            session = %self.session,
            agent,
            "an automatic update gave way to a start; nothing was taken over"
        );
        true
    }

    /// Bricht das automatische Update ab, das den Anspruch auf den Start
    /// hält, und nimmt den Anspruch, sobald der Lauf ihn freigibt
    /// (GitHub #203). `None`, wenn kein automatisches Update ihn hält oder
    /// er nicht binnen [`PREEMPT_WAIT`] frei wird: dann bleibt es beim
    /// `CLI_005` des Starts. Ein Update von Hand bricht nichts ab.
    pub(super) async fn preempt_automatic(self: &Arc<Self>) -> Option<StartClaim> {
        let agent = {
            let automatic = lock(&self.automatic);
            let run = automatic.as_ref()?;
            run.deferred.store(true, Ordering::SeqCst);
            run.agent.clone()
        };
        tracing::info!(
            session = %self.session,
            agent = %agent,
            "a start breaks off the automatic update; the installed version stays"
        );
        if self.running_handle().is_some() {
            let (tx, _rx) = mpsc::channel(EVENT_BUFFER);
            Arc::clone(self).stop(tx).await;
        }
        let until = tokio::time::Instant::now() + PREEMPT_WAIT;
        loop {
            if let Some(claim) = self.claim_start() {
                return Some(claim);
            }
            if tokio::time::Instant::now() >= until || self.is_leaving() {
                return None;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

impl Inner {
    /// Siehe [`SandboxService::cancel_maintenance`].
    async fn cancel_maintenance(self: Arc<Self>, agent: &str) -> Result<(), Diagnostic> {
        let agent = agent.trim();
        let entry = self
            .depot_agents
            .iter()
            .find(|known| known.id == agent)
            .ok_or_else(|| crate::agents::not_an_isolated_agent(agent))?;
        match self.claim_cancel(entry.id) {
            // Nothing goes: a second cancel, or one after the end.
            CancelClaim::NothingRuns => return Ok(()),
            // The takeover began first: its result stands, and the answer
            // is the state after it.
            CancelClaim::TooLate => {}
            CancelClaim::Claimed(sandbox) => {
                tracing::info!(
                    session = %self.session,
                    agent = entry.id,
                    "a person cancels a maintenance run of the agent depot"
                );
                self.end_run_sandbox(&sandbox).await;
            }
        }
        let until = tokio::time::Instant::now() + CANCEL_WAIT;
        while tokio::time::Instant::now() < until
            && lock(&self.maintenance)
                .get(entry.id)
                .is_some_and(|run| run.state == STATE_RUNNING)
        {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        self.drop_stale_cancel(entry.id);
        Ok(())
    }

    /// Ein Abbruch gilt nur dem Lauf, für den er kam (GitHub #236): Ein
    /// neuer Lauf beginnt ohne Phase.
    fn forget_run_phase(&self, agent: &str) {
        let _runs = lock(&self.maintenance);
        lock(&self.run_phases).remove(agent);
    }

    /// Trägt den laufenden Lauf ein, mit allem, was sein Leser schon fand:
    /// URLs (HUM-520), einen Gerätecode, der vor dem Eintrag kam
    /// (GitHub #236), und eine Ablehnung eines Codes (GitHub #268).
    fn enter_running(
        &self,
        agent: &str,
        outcome: &v1::AgentMaintenance,
        reading: Option<&super::account::LoginReading>,
    ) {
        let mut runs = lock(&self.maintenance);
        let mut entry_now = outcome.clone();
        if let Some(reading) = reading {
            entry_now.login_urls.clone_from(&lock(&reading.urls));
            entry_now
                .device_code
                .clone_from(&lock(&reading.device_code));
            entry_now
                .sign_in_rejection
                .clone_from(&lock(&reading.rejection));
        }
        runs.insert(agent.to_owned(), entry_now);
    }

    /// Der Abbruch unter dem Schloss der Läufe (GitHub #236): Er gilt nur
    /// für einen laufenden Lauf, dessen Übernahme noch nicht begann.
    fn claim_cancel(&self, agent: &str) -> CancelClaim {
        let runs = lock(&self.maintenance);
        let Some(run) = runs.get(agent).filter(|run| run.state == STATE_RUNNING) else {
            return CancelClaim::NothingRuns;
        };
        let mut phases = lock(&self.run_phases);
        if phases.get(agent) == Some(&RunPhase::TakingOver) {
            return CancelClaim::TooLate;
        }
        phases.insert(agent.to_owned(), RunPhase::Cancelled);
        CancelClaim::Claimed(run.sandbox_id.clone())
    }

    /// Beendet genau die Sandbox `sandbox`, wenn sie noch läuft; eine
    /// andere berührt der Abbruch nie (GitHub #236).
    async fn end_run_sandbox(&self, sandbox: &str) {
        let Some(handle) = self
            .running_handle()
            .filter(|handle| handle.id.to_string() == sandbox)
        else {
            return;
        };
        let ending = Arc::clone(&handle);
        let ended = tokio::task::spawn_blocking(move || super::farewell(&ending)).await;
        if let Err(error) = ended {
            tracing::warn!(%error, "the end of a cancelled maintenance run did not come back");
        }
        let mut running = lock(&self.running);
        if running
            .as_ref()
            .is_some_and(|running| Arc::ptr_eq(&running.handle, &handle))
        {
            *running = None;
            drop(running);
            self.bump_generation();
        }
    }

    /// Ein Abbruch, den keine Übernahme las, etwa weil der Lauf nicht binnen
    /// [`CANCEL_WAIT`] endete, bleibt nicht liegen (GitHub #236).
    fn drop_stale_cancel(&self, agent: &str) {
        let runs = lock(&self.maintenance);
        if runs
            .get(agent)
            .is_some_and(|run| run.state == STATE_RUNNING)
        {
            return;
        }
        let mut phases = lock(&self.run_phases);
        if phases.get(agent) == Some(&RunPhase::Cancelled) {
            phases.remove(agent);
        }
    }
}

/// Wo ein Lauf mit dieser Sitzung die Programme seines Skripts sucht
/// (GitHub #188): im Profil der Sitzung.
fn host_search(prepared: &Prepared) -> HostSearch {
    HostSearch::of_profile(&prepared.profile)
}

/// Ein vorbereiteter Lauf samt Sitzung, bereit zum Start.
pub(super) struct Staged {
    pub(super) job: Job,
    pub(super) prepared: Prepared,
    /// Die Sitzungsregeln des Laufs, schon im Regelspeicher.
    pub(super) rules: Vec<RuleId>,
    /// Gesetzt, bevor der Dienst die Sandbox des Laufs mit Absicht beendet
    /// ([`Inner::watch_node_gate`], GitHub #307).
    pub(super) ended_early: Arc<AtomicBool>,
}

impl Inner {
    /// Der erste Schritt eines Laufs (GitHub #247): `run_installer` für
    /// Installation und Update; ein Lauf ohne Schritte (Anmeldung,
    /// Konfiguration) lässt keinen Schritt eines früheren stehen.
    fn remember_first_step(&self, agent: &str, job: &Job) {
        let mut steps = lock(&self.run_steps);
        match job {
            Job::Install(run) => {
                steps.insert(agent.to_owned(), RunStep::run_installer(run.agent()));
            }
            Job::Agent(_) => {
                steps.remove(agent);
            }
        }
    }

    /// Was die Übernahme eines Laufs von `agent` mit jedem ihrer Schritte
    /// tut (GitHub #247): Er steht ab da im Status, bis der nächste kommt.
    fn step_reporter(
        self: &Arc<Self>,
        agent: &'static str,
    ) -> impl FnMut(RunStep) + Send + 'static {
        let inner = Arc::clone(self);
        move |step| {
            lock(&inner.run_steps).insert(agent.to_owned(), step);
        }
    }

    /// Its end is also the progress of the run while it goes (GitHub #231);
    /// a run that keeps none leaves no progress of an earlier one.
    fn remember_progress(&self, agent: &str, kept: &KeptOutput) {
        let mut tails = lock(&self.run_tails);
        match kept {
            KeptOutput::Kept(tail) => {
                tails.insert(agent.to_owned(), Arc::clone(tail));
            }
            KeptOutput::NotKept | KeptOutput::Unread => {
                tails.remove(agent);
            }
        }
    }

    async fn maintain(
        self: Arc<Self>,
        agent: &str,
        task: MaintenanceTask,
        version: Option<String>,
        automatic: Option<Arc<AtomicBool>>,
    ) -> Result<v1::AgentMaintenance, Diagnostic> {
        let entry = self
            .depot_agents
            .iter()
            .find(|known| known.id == agent.trim())
            .ok_or_else(|| {
                Diagnostic::builder(codes::AGENT_015, Severity::Error)
                    .why(format!(
                        "{agent:?} is no agent of the isolated installation"
                    ))
                    .build()
            })?;
        let Some(claim) = self.claim_start() else {
            return Err(if self.is_leaving() {
                leaving_daemon()
            } else {
                already_running(&self.running_facts())
            });
        };
        self.forget_run_phase(entry.id);
        // Ein automatisches Update meldet sich mit dem Anspruch an: Ab hier
        // darf ein Start es abbrechen (GitHub #203).
        let guard = self.register_automatic(entry.id, automatic.as_ref());
        let this = Arc::clone(&self);
        let staged = tokio::task::spawn_blocking(move || {
            if task.runs_agent() {
                this.stage_agent(entry, task).map(Ok)
            } else {
                this.stage(entry, task, version.as_deref())
            }
        })
        .await
        .map_err(|error| joined_failed(&error))??;
        let staged = match staged {
            Ok(staged) => staged,
            // No run: the version lay in the depot already.
            Err(outcome) => {
                lock(&self.maintenance).insert(entry.id.to_owned(), outcome.clone());
                return Ok(outcome);
            }
        };
        // Ein Start kam während der Vorbereitung: nichts starten.
        if gave_way(automatic.as_ref()) {
            self.unwind_rules(&staged);
            return Ok(deferred_outcome(task));
        }
        let (output_tx, output_rx) = std::sync::mpsc::channel();
        // A login's output passes the reader of its URLs on the way
        // (HUM-520).
        let (launch_tx, reading, callback_paste) = self.login_output(&staged, output_tx);
        // An install's or update's output passes the keeper of its end
        // (GitHub #188); a login's and a configuration's never does.
        let (launch_tx, kept) = keep_run_output(staged.job.output_tail(), launch_tx);
        self.remember_progress(entry.id, &kept);
        self.remember_first_step(entry.id, &staged.job);
        // A sign-in that ends in a token (GitHub #191): its catcher reads
        // first, so every later reader sees the token masked.
        let (launch_tx, caught) = self.catch_sign_in(&staged, launch_tx)?;
        let this = Arc::clone(&self);
        let launched = tokio::task::spawn_blocking(move || {
            let result = this.launch_with(
                &staged.prepared,
                &v1::sandbox_request::Plan::default(),
                None,
                None,
                Some(launch_tx),
            );
            (staged, result)
        })
        .await
        .map_err(|error| joined_failed(&error))?;
        let (staged, result) = launched;
        let (launched, _handle) = match result {
            Ok(launched) => launched,
            Err(diagnostic) => {
                self.unwind_rules(&staged);
                return Err(diagnostic);
            }
        };
        let outcome = v1::AgentMaintenance {
            sandbox_id: launched.sandbox.to_string(),
            task: task.as_str().to_owned(),
            state: STATE_RUNNING.to_owned(),
            callback_paste,
            ..v1::AgentMaintenance::default()
        };
        self.enter_running(entry.id, &outcome, reading.as_ref());
        self.watch_install(&outcome.sandbox_id, &staged);
        tracing::info!(
            session = %self.session,
            sandbox = %launched.sandbox,
            agent = entry.id,
            task = task.as_str(),
            "a maintenance run of the agent depot started"
        );
        let this = Arc::clone(&self);
        let warnings = launched.warnings;
        let answer = outcome.clone();
        tokio::spawn(async move {
            // The claim lives until the run is taken over: no other start
            // gets between the end and the takeover. The registration of an
            // automatic update goes before it (GitHub #203).
            let _claim = claim;
            let _automatic = guard;
            // On the heap: the run carries a plan and its session.
            Box::pin(this.accompany_run(staged, outcome, warnings, output_rx, kept, caught)).await;
        });
        Ok(answer)
    }

    /// Startet [`Inner::watch_node_gate`] für einen Lauf, dessen Version ein
    /// Node.js braucht.
    fn watch_install(self: &Arc<Self>, sandbox: &str, staged: &Staged) {
        if let Job::Install(run) = &staged.job
            && let Some(gate) = run.node_gate()
        {
            tokio::spawn(Arc::clone(self).watch_node_gate(
                staged.job.agent().id,
                sandbox.to_owned(),
                gate,
                Arc::clone(&staged.ended_early),
            ));
        }
    }

    /// Beendet die Sandbox eines Laufs, sobald feststeht, dass die Version
    /// auf dem Node.js einer Sitzung nicht läuft (GitHub #307): bevor npm sie
    /// geladen hat, nicht danach. Den Befund stellt die Übernahme selbst
    /// noch einmal fest; hier geht nur Wartezeit verloren oder nicht.
    async fn watch_node_gate(
        self: Arc<Self>,
        agent: &'static str,
        sandbox: String,
        gate: NodeGate,
        ended_early: Arc<AtomicBool>,
    ) {
        loop {
            let goes = lock(&self.maintenance)
                .get(agent)
                .is_some_and(|run| run.state == STATE_RUNNING && run.sandbox_id == sandbox);
            if !goes {
                return;
            }
            let looking = gate.clone();
            match tokio::task::spawn_blocking(move || looking.look()).await {
                Ok(Look::Waiting) => tokio::time::sleep(NODE_GATE_POLL).await,
                Ok(Look::Refused(_)) => {
                    tracing::info!(
                        session = %self.session,
                        agent,
                        "an install ends early: the release does not run on the Node.js of a session"
                    );
                    // Before the end, whose traces come at once; not for a
                    // run that has ended by itself.
                    if self
                        .running_handle()
                        .is_some_and(|handle| handle.id.to_string() == sandbox)
                    {
                        ended_early.store(true, Ordering::SeqCst);
                    }
                    self.end_run_sandbox(&sandbox).await;
                    return;
                }
                Ok(Look::Passed) | Err(_) => return,
            }
        }
    }

    /// Bereitet Lauf und Sitzung vor. `Err(outcome)` im inneren Ergebnis,
    /// wenn kein Lauf nötig war.
    fn stage(
        &self,
        entry: &'static KnownAgent,
        task: MaintenanceTask,
        version: Option<&str>,
    ) -> Result<Result<Staged, v1::AgentMaintenance>, Diagnostic> {
        // The configuration first: it chooses the install path
        // (`agents.<id>.install`, GitHub #202).
        let config = self
            .resolver
            .resolve(&SessionRequest::default())
            .map(|resolved| resolved.config)?;
        let request = MaintenanceRequest {
            paths: &self.paths,
            agent: entry.id,
            task,
            version,
            session: self.session,
            install: config.agents.install(entry.id),
        };
        let run = match depot_maintenance::prepare_known(&request, entry)? {
            Maintenance::Run(run) => run,
            Maintenance::Switch { version } => {
                // Eine behaltene Version, die auf dem Node.js einer Sitzung
                // nicht läuft, wird nicht wieder die aktuelle (GitHub #307).
                let kept = humanitl_sandbox::agent::depot::Depot::of(&self.paths, entry.id);
                if let Some(found) =
                    crate::agent_install::configured_session_search(&self.paths, &config).and_then(
                        |programs| node_gate::installed_finding(entry, &kept, &version, &programs),
                    )
                {
                    return Err(found);
                }
                let switched = depot_maintenance::switch(&self.paths, entry.id, &version)?;
                return Ok(Err(done(task, "", &switched)));
            }
            Maintenance::Current { version } => {
                return Ok(Err(v1::AgentMaintenance {
                    task: task.as_str().to_owned(),
                    state: STATE_DONE.to_owned(),
                    previous: version.clone(),
                    version,
                    ..v1::AgentMaintenance::default()
                }));
            }
        };
        // The Node.js a session would start the agent with (GitHub #307),
        // where the agent comes as an npm package.
        let run = match crate::agent_install::configured_session_search(&self.paths, &config) {
            Some(programs) => Box::new(run.with_session_node(&programs)),
            None => run,
        };
        let mut prepared = self.maintenance_session(&config, &run)?;
        // GitHub #188: a program of the host the run will not find refuses
        // the start. As the plan's refusal it comes after the backend's own
        // (`AGENT_015` on a backend that carries no run) and before anything
        // starts.
        prepared.refusal = run.check_host_programs(&host_search(&prepared)).err();
        let rules = self.apply_run_rules(&config, run.session_rules())?;
        Ok(Ok(Staged {
            job: Job::Install(run),
            prepared,
            rules,
            ended_early: Arc::default(),
        }))
    }

    /// Die Sitzung des Laufs: das Sandbox-Profil der Konfiguration ohne
    /// Erweiterungen, der Arbeitsordner an [`MAINTENANCE_HOME_DST`] statt
    /// eines Projekts, die Host-Installationen des Agenten verdeckt.
    fn maintenance_session(
        &self,
        config: &Config,
        run: &MaintenanceRun,
    ) -> Result<Prepared, Diagnostic> {
        self.run_session(
            config,
            &RunShape {
                home: run.home(),
                agent: run.agent(),
                command: run.command(),
                env: run.env(),
                mount: None,
            },
        )
    }

    /// Die Sitzung eines Laufs: das Sandbox-Profil der Konfiguration ohne
    /// Erweiterungen, der Arbeitsordner an [`MAINTENANCE_HOME_DST`] statt
    /// eines Projekts, die Host-Installationen des Agenten verdeckt; für
    /// Anmeldung und Konfiguration (HUM-520) dazu das Programm des Depots
    /// und die Kopie der Konfiguration.
    pub(super) fn run_session(
        &self,
        config: &Config,
        shape: &RunShape<'_>,
    ) -> Result<Prepared, Diagnostic> {
        let policy = MountPolicy::from_paths(&self.paths);
        let (profile_path, _) = self.profile_path(&config.sandbox.profile)?;
        let mut profile = SandboxProfile::load_validated(&profile_path, &policy)?;
        profile.mounts.work.dst = MAINTENANCE_HOME_DST.into();
        profile.mounts.work.mode = Some(WorkMode::Rw);
        profile.mounts.extra_ro.clear();
        profile.mounts.extra_rw.clear();
        let home = std::fs::canonicalize(shape.home).map_err(|err| {
            Diagnostic::builder(codes::AGENT_011, Severity::Error)
                .why(format!(
                    "its own working folder {} of the maintenance run cannot be resolved ({err})",
                    shape.home.display()
                ))
                .build()
        })?;
        let agent = shape.agent;
        let mut session_env = vec![(ENV_SESSION.to_owned(), self.session.to_string())];
        session_env.extend(shape.env.iter().cloned());
        let mut agent_depot = DepotSession {
            reserved: vec![ReservedAgent {
                agent: agent.id.to_owned(),
                program: agent.program.to_owned(),
                host_installs: agent.host_installs.iter().map(Into::into).collect(),
                locked_by: None,
            }],
            maintenance_home: Some(home.clone()),
            maintenance_program: shape.mount.as_ref().map(|mount| mount.agent.clone()),
            mount: shape.mount.clone(),
            ..DepotSession::default()
        };
        let source = LevelSource {
            folder: std::path::Path::new(""),
            origins: None,
        };
        let pick = BackendPick::Detect;
        agent_depot.own_kernel_way =
            self.own_kernel_way(config, &profile, source, &pick, &agent_depot);
        let session = SessionContext {
            session: self.session,
            work_src: home,
            work_mode: WorkMode::Rw,
            proxy_socket_src: self.paths.proxy_socket(),
            ca_cert_src: self.paths.ca_cert_path(),
            ca_bundle_src: self.paths.ca_dir().join(CA_BUNDLE_FILE),
            shim_src: shim_path(),
            session_env,
            command: shape.command.clone(),
            files: Vec::new(),
            agent_program: None,
            agent_depot,
        };
        let backend = self.pick_backend(config, &profile, source, &pick)?;
        Ok(Prepared {
            profile,
            session,
            backend,
            options: LaunchOptions {
                notices: self.sandbox_notices.clone(),
                ..LaunchOptions::default()
            },
            depot_scratch: std::sync::Mutex::new(None),
            env_origin: std::collections::BTreeMap::new(),
            warnings: Vec::new(),
            overlay_preview: None,
            wanted_mode: SandboxMode::Direct,
            // A maintenance run needs no model server (GitHub #112).
            refusal: None,
            fixed_terminal: None,
            plan_mode: humanitl_sandbox::ModeChoice {
                mode: SandboxMode::Direct,
                notice: None,
            },
        })
    }

    /// Die Regeln des Laufs gelten lassen: die Sitzungsregeln für die Hosts
    /// des Rezepts dazu, die mitgelieferte Gruppe nur `rules/default.yaml`,
    /// Frage-Modus und Frist aus der Konfiguration ohne Sprachmodell. Zurück
    /// kommen die Kennungen der Sitzungsregeln.
    ///
    /// Die mitgelieferte Gruppe bleibt nach dem Lauf so: Der Dienst hält eine
    /// Sandbox, und der nächste Start setzt die Gruppe seiner Sitzung
    /// (`Inner::apply_resolved`), bevor in ihr etwas läuft.
    pub(super) fn apply_run_rules(
        &self,
        config: &Config,
        session_rules: Vec<humanitl_core::rule::Rule>,
    ) -> Result<Vec<RuleId>, Diagnostic> {
        // A maintenance session keeps no bodies in the recording (GitHub
        // #281): the proxy reads the kind when it assigns a flow to the
        // session.
        if let Some(settings) = self.settings.as_ref() {
            settings.set(
                SessionState::for_config(config.hold.ask_mode, config.hold.timeout_secs, None)
                    .for_maintenance(),
            );
        }
        let Some(store) = self.rules.as_ref() else {
            return Ok(Vec::new());
        };
        let mut bare = config.clone();
        bare.llm = humanitl_config::LlmConfig {
            // Die Sperre gilt auch hier: Sonst reichte der Lauf die Inferenz
            // des Anbieters durch, die `llm.cloud = "block"` verbietet.
            cloud: config.llm.cloud,
            ..humanitl_config::LlmConfig::default()
        };
        let (bundled, _) = bundled_rules(&bare, &[], self.session);
        // Die Verbindungsprüfungen des Agenten gehören einer Sitzung zur API
        // selbst (GitHub #360). `bare` kennt weder das Gateway noch
        // `llm.cloud` der Konfiguration und nennte sie auch dort.
        let bundled = bundled.with_connection_checks(Vec::new());
        store.set_bundled(&bundled.all());
        let mut added = Vec::new();
        for rule in session_rules {
            match store.add(&rule, None) {
                Ok(rule) => added.push(rule.id),
                Err(found) => {
                    for id in added {
                        let _ = store.remove(id);
                    }
                    return Err(found);
                }
            }
        }
        Ok(added)
    }

    /// Nimmt die Regeln des Laufs wieder heraus.
    pub(super) fn unwind_rules(&self, staged: &Staged) {
        let Some(store) = self.rules.as_ref() else {
            return;
        };
        for id in &staged.rules {
            let _ = store.remove(*id);
        }
    }

    /// Der Übergang nach dem Ende der Sandbox (GitHub #236), unter dem
    /// Schloss der Läufe in einem Schritt: Hat ein Mensch abgebrochen, steht
    /// der Lauf danach auf `cancelled`, ohne Befund und ohne Version, und
    /// `true` kommt zurück. Sonst beginnt die Übernahme: Ab hier kommt jeder
    /// Abbruch zu spät, und kein Vermerk bleibt liegen.
    fn ended_by_cancel(&self, agent: &str, outcome: &v1::AgentMaintenance) -> bool {
        let mut runs = lock(&self.maintenance);
        let mut phases = lock(&self.run_phases);
        if phases.insert(agent.to_owned(), RunPhase::TakingOver) != Some(RunPhase::Cancelled) {
            return false;
        }
        phases.remove(agent);
        drop(phases);
        tracing::info!(
            session = %self.session,
            agent,
            task = %outcome.task,
            "a maintenance run of the agent depot was cancelled; nothing was taken over"
        );
        // A rejection of a pasted code stays with the cancelled sign-in
        // (GitHub #268): a terminal and the app still say why the code did
        // not do.
        let sign_in_rejection = runs
            .get(agent)
            .and_then(|current| current.sign_in_rejection.clone());
        let cancelled = v1::AgentMaintenance {
            sandbox_id: outcome.sandbox_id.clone(),
            task: outcome.task.clone(),
            state: STATE_CANCELLED.to_owned(),
            sign_in_rejection,
            ..v1::AgentMaintenance::default()
        };
        runs.insert(agent.to_owned(), cancelled);
        true
    }

    /// Begleitet den Lauf bis zum Ende und übernimmt dann sein Ergebnis.
    async fn accompany_run(
        self: Arc<Self>,
        staged: Staged,
        mut outcome: v1::AgentMaintenance,
        warnings: Vec<Diagnostic>,
        output: std::sync::mpsc::Receiver<OutputChunk>,
        kept: KeptOutput,
        caught: Option<super::account::CaughtSlot>,
    ) {
        let (tx, rx) = mpsc::channel::<v1::SandboxEvent>(EVENT_BUFFER);
        let collector = tokio::spawn(run_end_of(rx, Arc::clone(&staged.ended_early)));
        self.attend(
            &v1::sandbox_request::Plan::default(),
            None,
            output,
            None,
            &tx,
        )
        .await;
        drop(tx);
        let (code, mut found, failed) = collector.await.unwrap_or((None, Vec::new(), true));
        self.unwind_rules(&staged);
        // Cancelled (GitHub #236): nothing taken over, its folder goes with `staged`.
        if self.ended_by_cancel(staged.job.agent().id, &outcome) {
            return;
        }
        let _phase = TakeoverPhase {
            inner: Arc::clone(&self),
            agent: staged.job.agent().id,
        };
        // Green guarantees and status 0, or nothing is taken over.
        let succeeded = code == Some(0) && !failed;
        // An automatic update a start broke off (GitHub #203): nothing is
        // taken over, and no failure is shown; the next round tries again.
        if self.gave_way_to_a_start(staged.job.agent().id, succeeded) {
            return;
        }
        let own_loopback = staged.prepared.backend.own_loopback();
        let Staged { job, .. } = staged;
        let agent = job.agent().id;
        let run = match job {
            Job::Install(run) => run,
            Job::Agent(run) => {
                let outcome = self
                    .finish_agent_run(
                        *run,
                        succeeded,
                        own_loopback,
                        outcome,
                        &warnings,
                        found,
                        caught,
                    )
                    .await;
                lock(&self.maintenance).insert(agent.to_owned(), outcome);
                return;
            }
        };
        // How the run ended, with the end of its output (GitHub #188): masked
        // with every secret this daemon knows, cleaned and bounded there.
        let masks = self
            .recorder
            .as_ref()
            .map(humanitl_recorder::Recorder::masks)
            .unwrap_or_default();
        let end = kept.run_end(code, failed, &masks);
        // Each step of the takeover stands in the status before it begins
        // (GitHub #247).
        let mut report = self.step_reporter(agent);
        let committed =
            tokio::task::spawn_blocking(move || run.commit_reporting(&end, &mut report))
                .await
                .map_err(|error| joined_failed(&error))
                .and_then(|result| result);
        match committed {
            Ok(committed) => {
                let task = outcome.task.clone();
                outcome = v1::AgentMaintenance {
                    sandbox_id: outcome.sandbox_id,
                    diagnostics: warnings.iter().map(convert::diagnostic_to_proto).collect(),
                    ..done_with(&task, &committed)
                };
                tracing::info!(
                    session = %self.session,
                    agent,
                    version = %committed.version,
                    "a maintenance run of the agent depot was taken over"
                );
            }
            Err(refused) => {
                tracing::warn!(
                    session = %self.session,
                    agent,
                    code = ?code,
                    why = %refused.why,
                    "a maintenance run of the agent depot was not taken over"
                );
                found.insert(0, convert::diagnostic_to_proto(&refused));
                found.extend(warnings.iter().map(convert::diagnostic_to_proto));
                STATE_FAILED.clone_into(&mut outcome.state);
                outcome.diagnostics = found;
            }
        }
        lock(&self.maintenance).insert(agent.to_owned(), outcome);
    }
}

/// Wie ein Lauf endete, aus seinen Ereignissen: der Exit-Status, die Befunde
/// und ob die Sandbox scheiterte. Was die Sandbox meldet, nachdem der Dienst
/// sie mit Absicht beendet hat (`ended_early`, GitHub #307), ist die Folge
/// davon und kein eigener Befund; was sie vorher meldete, bleibt.
async fn run_end_of(
    mut rx: mpsc::Receiver<v1::SandboxEvent>,
    ended_early: Arc<AtomicBool>,
) -> (Option<i32>, Vec<v1::Diagnostic>, bool) {
    let mut code = None;
    let mut found = Vec::new();
    let mut failed = false;
    while let Some(event) = rx.recv().await {
        match event.event {
            Some(v1::sandbox_event::Event::Exit(exit)) => code = Some(exit.code),
            Some(v1::sandbox_event::Event::Diagnostic(diagnostic))
                if !ended_early.load(Ordering::SeqCst) =>
            {
                found.push(diagnostic);
            }
            Some(v1::sandbox_event::Event::Status(status))
                if status.state == v1::SandboxState::Failed as i32 =>
            {
                failed = true;
            }
            _ => {}
        }
    }
    (code, found, failed)
}

/// Was eine Sitzung eines Laufs braucht.
pub(super) struct RunShape<'a> {
    pub(super) home: &'a std::path::Path,
    pub(super) agent: &'static KnownAgent,
    pub(super) command: Vec<std::ffi::OsString>,
    pub(super) env: Vec<(String, String)>,
    pub(super) mount: Option<humanitl_sandbox::agent::depot::DepotMount>,
}

/// Der Agent, dessen Wartungslauf noch nicht übernommen ist: Er läuft oder
/// wird gerade übernommen. Sein Depot darf solange nicht gehen.
pub(super) fn running_agent(
    runs: &std::collections::BTreeMap<String, v1::AgentMaintenance>,
) -> Option<String> {
    runs.iter()
        .find(|(_, run)| run.state == STATE_RUNNING)
        .map(|(agent, _)| agent.clone())
}

/// Das Ergebnis einer Übernahme oder Umschaltung.
fn done(task: MaintenanceTask, sandbox: &str, committed: &Committed) -> v1::AgentMaintenance {
    v1::AgentMaintenance {
        sandbox_id: sandbox.to_owned(),
        ..done_with(task.as_str(), committed)
    }
}

fn done_with(task: &str, committed: &Committed) -> v1::AgentMaintenance {
    v1::AgentMaintenance {
        task: task.to_owned(),
        state: STATE_DONE.to_owned(),
        version: committed.version.clone(),
        previous: committed.previous.clone().unwrap_or_default(),
        ..v1::AgentMaintenance::default()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use humanitl_sandbox::agent::depot::run_output::RunOutput;

    use super::*;

    fn chunk(bytes: &[u8]) -> OutputChunk {
        OutputChunk {
            stream: humanitl_sandbox::OutputStream::Stdout,
            bytes: bytes.to_vec(),
        }
    }

    /// GitHub #307: Was die Sandbox meldet, bevor der Dienst sie mit Absicht
    /// beendet, bleibt ein Befund des Laufs; was danach kommt, ist die Folge
    /// des Endes. Endet sie von selbst, bleibt alles.
    ///
    /// Mutationsbeweis: Ohne den Blick auf `ended_early` bleibt auch die
    /// Folge stehen, und der Test ist rot.
    #[tokio::test]
    async fn only_the_traces_of_an_intended_end_are_dropped() {
        let finding = |code: &str| v1::SandboxEvent {
            event: Some(v1::sandbox_event::Event::Diagnostic(v1::Diagnostic {
                code: code.to_owned(),
                ..v1::Diagnostic::default()
            })),
        };
        for (intended, kept) in [
            (true, vec!["SANDBOX_010"]),
            (false, vec!["SANDBOX_010", "SANDBOX_011"]),
        ] {
            let ended_early = Arc::new(AtomicBool::new(false));
            // One place, so the reader has taken the first finding once the
            // third event is under way.
            let (tx, rx) = mpsc::channel(1);
            let reader = tokio::spawn(run_end_of(rx, Arc::clone(&ended_early)));
            tx.send(finding("SANDBOX_010")).await.unwrap();
            tx.send(v1::SandboxEvent::default()).await.unwrap();
            tx.send(v1::SandboxEvent::default()).await.unwrap();
            ended_early.store(intended, Ordering::SeqCst);
            tx.send(finding("SANDBOX_011")).await.unwrap();
            drop(tx);
            let (_, found, failed) = reader.await.unwrap();
            let codes: Vec<&str> = found.iter().map(|found| found.code.as_str()).collect();
            assert_eq!(codes, kept, "intended: {intended}");
            assert!(!failed);
        }
    }

    /// Der Leser behält das Ende der Ausgabe und reicht jedes Stück weiter.
    #[test]
    fn the_keeper_keeps_the_end_and_forwards_every_piece() {
        let (forward, terminal) = std::sync::mpsc::channel();
        let (tx, kept) = keep_run_output(Some(RunTail::new()), forward);
        tx.send(chunk(b"one\n")).unwrap();
        tx.send(chunk(b"sh: 1: curl: not found\n")).unwrap();
        drop(tx);
        let seen: Vec<u8> = terminal.iter().flat_map(|chunk| chunk.bytes).collect();
        assert_eq!(seen, b"one\nsh: 1: curl: not found\n");
        assert!(matches!(kept, KeptOutput::Kept(_)));
        let end = kept.run_end(Some(127), false, &SecretMasks::default());
        assert_eq!(
            end.cause(),
            "the maintenance run ended with exit status 127; its last output: one | sh: 1: curl: \
             not found"
        );
    }

    /// Review von GitHub #188: Lässt sich der Faden, der mitliest, nicht
    /// anlegen, geht der Lauf weiter. Seine Ausgabe erreicht das Terminal
    /// ohne Leser, und der Befund sagt, dass sie nicht gelesen werden konnte,
    /// statt zu behaupten, der Lauf habe nichts geschrieben.
    ///
    /// Mutationsbeweis: Gibt der Fehlerzweig den Sender des Lesers zurück
    /// statt des direkten, scheitert das Senden; gibt er `Kept` zurück, nennt
    /// der Befund einen stillen Lauf. Beides ist hier rot.
    #[test]
    fn a_reader_that_cannot_start_does_not_fail_the_run_and_the_cause_says_so() {
        let (forward, terminal) = std::sync::mpsc::channel();
        let (tx, kept) = keep_run_output_with(Some(RunTail::new()), forward, |_reader| {
            Err(std::io::Error::other("no thread left"))
        });
        assert!(matches!(kept, KeptOutput::Unread));
        tx.send(chunk(b"sh: 1: curl: not found\n"))
            .expect("the output still reaches the terminal");
        drop(tx);
        let seen: Vec<u8> = terminal.iter().flat_map(|chunk| chunk.bytes).collect();
        assert_eq!(seen, b"sh: 1: curl: not found\n");
        let end = kept.run_end(Some(127), false, &SecretMasks::default());
        assert_eq!(end.output, RunOutput::Unread);
        assert_eq!(
            end.cause(),
            "the maintenance run ended with exit status 127; its output could not be read"
        );
        assert!(!end.succeeded());
        // The status still decides: a run that ended with 0 is taken over.
        assert!(
            kept.run_end(Some(0), false, &SecretMasks::default())
                .succeeded()
        );
    }

    /// GitHub #236: Der Gerätecode einer Anmeldung wird wie jede Ausgabe
    /// eines Laufs bereinigt und maskiert, im Code wie in seiner Adresse.
    ///
    /// Mutationsbeweis: Lässt `mask_device_code` die Masken weg, steht das
    /// Geheimnis im Code, und der Test ist rot.
    #[test]
    fn a_device_code_is_cleaned_and_masked() {
        let masks = SecretMasks::default();
        masks.add("sekret-236-value");
        let mut code = v1::AgentDeviceCode {
            code: "AB\u{202e}CD-sekret-236-value".to_owned(),
            address: Some(v1::AgentLoginUrl {
                url: "https://login.example.invalid/d?k=sekret-236-value".to_owned(),
                openable: true,
            }),
        };
        mask_device_code(&mut code, &masks);
        assert!(!code.code.contains("sekret-236-value"), "{code:?}");
        assert!(!code.code.contains('\u{202e}'), "{code:?}");
        assert!(code.code.starts_with("ABCD-"), "{code:?}");
        let address = code.address.unwrap();
        assert!(!address.url.contains("sekret-236-value"), "{address:?}");
        assert!(address.openable);
    }

    /// A maintenance session names its kind to the proxy, and so keeps no
    /// bodies in the recording (GitHub #281); every run of the depot
    /// (install, update, sign-in, configuration) goes through
    /// `apply_run_rules`.
    ///
    /// Mutation proof: without `.for_maintenance()` there the settings
    /// keep `BodyRecording::Kept`, and this test is red.
    #[test]
    fn a_maintenance_session_keeps_no_bodies() {
        use humanitl_core::BodyRecording;

        let dir = tempfile::tempdir().unwrap();
        let settings = Arc::new(crate::sandbox::SessionSettings::default());
        let service = SandboxService::new(
            crate::session::SessionResolver::for_config(
                humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
                    "HOME",
                    dir.path().display().to_string(),
                )])),
                Config::default(),
            ),
            humanitl_core::SessionId::new(),
            crate::sandbox::SandboxPorts::none().with_settings(Arc::clone(&settings)),
        );
        assert_eq!(settings.bodies(), BodyRecording::Kept);
        service
            .inner
            .apply_run_rules(&Config::default(), Vec::new())
            .unwrap();
        assert_eq!(settings.bodies(), BodyRecording::Dropped);
    }

    /// A maintenance run gets no connection check of the agent, whatever
    /// gateway or cloud lock its configuration carries (GitHub #360): the
    /// run's own rules name its hosts.
    ///
    /// Mutation proof: without `with_connection_checks(Vec::new())` in
    /// `apply_run_rules` the two rules stand in the store.
    #[test]
    fn a_maintenance_run_has_no_connection_checks() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::sandbox::RulesStore::in_memory(
            humanitl_core::SessionId::new(),
        ));
        let mut config = Config::default();
        "claude".clone_into(&mut config.agent.adapter);
        config.llm.cloud = humanitl_config::LlmCloud::Block;
        let service = SandboxService::new(
            crate::session::SessionResolver::for_config(
                humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
                    "HOME",
                    dir.path().display().to_string(),
                )])),
                config.clone(),
            ),
            humanitl_core::SessionId::new(),
            crate::sandbox::SandboxPorts::none().with_rules(Arc::clone(&store)),
        );
        service.inner.apply_run_rules(&config, Vec::new()).unwrap();
        let held = store.list();
        assert!(!held.is_empty(), "the bundled rules are there");
        for check in humanitl_sandbox::agent::claude::connection_checks(&config.llm) {
            assert!(!held.iter().any(|stored| stored.rule.id == check.id));
        }
        // Mutation proof: `bare.llm = LlmConfig::default()` puts the
        // passthrough to the vendor's API back into the store.
        assert!(
            !held.iter().any(|stored| stored.rule.passthrough_llm),
            "the cloud lock holds for a maintenance run too"
        );
    }

    /// The start of a project after a maintenance session takes the kind
    /// back (GitHub #281): its resolution goes through `apply_resolved`,
    /// which installs a fresh `SessionState` of kind `Project`, and the
    /// project's flows record their bodies again.
    ///
    /// Mutation proof: `apply_resolved` with `.for_maintenance()` on its
    /// `SessionState`, and the last assertion is red.
    #[test]
    fn a_project_start_after_maintenance_records_bodies_again() {
        use humanitl_core::BodyRecording;

        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let settings = Arc::new(crate::sandbox::SessionSettings::default());
        let service = SandboxService::new(
            crate::session::SessionResolver::for_config(
                humanitl_config::Paths::new(humanitl_config::Env::from_pairs([(
                    "HOME",
                    dir.path().display().to_string(),
                )])),
                Config::default(),
            ),
            humanitl_core::SessionId::new(),
            crate::sandbox::SandboxPorts::none().with_settings(Arc::clone(&settings)),
        );
        service
            .inner
            .apply_run_rules(&Config::default(), Vec::new())
            .unwrap();
        assert_eq!(settings.bodies(), BodyRecording::Dropped);
        service
            .inner
            .apply_session(&crate::v1::sandbox_request::Start::default(), Some(project))
            .expect("the project start resolves");
        assert_eq!(settings.bodies(), BodyRecording::Kept);
    }

    /// Was eine vorbereitete Sitzung oder ein Depot auf der Platte braucht.
    /// Nur unter Linux: Unter macOS lehnt das Backend einen Wartungslauf ab
    /// (`AGENT_015`), und die Sitzung eines Laufs ist dort eine andere.
    #[cfg(target_os = "linux")]
    mod on_linux {
        use std::os::unix::fs::PermissionsExt as _;

        use humanitl_config::{Env, Paths};
        use humanitl_core::SessionId;
        use humanitl_sandbox::agent::depot::{Depot, account, known_agents};

        use super::*;
        use crate::sandbox::SandboxPorts;
        use crate::session::SessionResolver;

        /// Pfade unter `home`, ohne ein Programm im Suchpfad: Kein Backend
        /// findet hier sein Programm, und keines wird gestartet.
        fn paths_in(home: &std::path::Path) -> Paths {
            std::fs::create_dir_all(home.join("empty-bin")).unwrap();
            Paths::new(Env::from_pairs([
                ("HOME", home.display().to_string()),
                ("PATH", home.join("empty-bin").display().to_string()),
                ("XDG_RUNTIME_DIR", home.join("run").display().to_string()),
                ("XDG_CONFIG_HOME", home.join("config").display().to_string()),
                ("XDG_DATA_HOME", home.join("data").display().to_string()),
            ]))
        }

        /// Ein Depot wie nach einer Installation, von Hand: Version 1.0.0 mit
        /// einem Programm unter dem Namen des Rezepts.
        fn installed_by_hand(paths: &Paths, agent: &KnownAgent) {
            let depot = Depot::of(paths, agent.id);
            let version = depot.program_dir().join("1.0.0");
            for dir in [
                depot.root().parent().unwrap().to_path_buf(),
                depot.root().to_path_buf(),
                depot.program_dir(),
                version.clone(),
                depot.config_dir(),
                depot.credentials_dir(),
            ] {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            let program = version.join(agent.recipe.unwrap().program);
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(&program, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
            let manifest = version.join("manifest.json");
            std::fs::write(
                &manifest,
                r#"{"version":"1.0.0","source":"https://example.invalid/","signature":"unsigned"}"#,
            )
            .unwrap();
            std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o600)).unwrap();
            std::os::unix::fs::symlink("program/1.0.0", depot.root().join("current")).unwrap();
            depot.installed().expect("the depot by hand is installed");
        }

        /// Akzeptanzkriterium 4 (GitHub #188), am Puffer selbst: Der Lauf einer
        /// Anmeldung und der einer Konfiguration bekommen keinen Puffer, also
        /// liest auch niemand mit, und ihr Befund sagt nichts über die Ausgabe.
        /// Ein Puffer, den nur niemand ausliest, fiele hier auf.
        ///
        /// Mutationsbeweis: Gibt `Job::output_tail` für `Job::Agent` einen Puffer
        /// zurück, ist dieser Test rot.
        #[test]
        fn a_login_and_a_config_run_get_no_buffer() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let paths = paths_in(&home);
            // An agent of the register that has a login run and a configuration
            // run of its own.
            let agent = known_agents()
                .iter()
                .find(|agent| {
                    agent.recipe.is_some_and(|recipe| {
                        recipe.login_run.is_some()
                            && recipe.credential_format.is_some()
                            && recipe.credential_file.is_some()
                            && recipe.config_env.is_some()
                            && recipe.config_refused.is_none()
                    })
                })
                .expect("a known agent logs in and is configured in isolation");
            installed_by_hand(&paths, agent);
            for task in [MaintenanceTask::Login, MaintenanceTask::Config] {
                let run = account::prepare(&paths, agent, task, SessionId::new(), None)
                    .unwrap_or_else(|found| panic!("{task:?}: {found:?}"));
                let job = Job::Agent(Box::new(run));
                assert_eq!(job.task(), task);
                assert_eq!(job.output_tail(), None, "{task:?}");
                let (forward, terminal) = std::sync::mpsc::channel();
                let (tx, kept) = keep_run_output(job.output_tail(), forward);
                assert!(matches!(kept, KeptOutput::NotKept), "{task:?}");
                tx.send(chunk(b"pasted-code-4711\n")).unwrap();
                drop(tx);
                assert_eq!(terminal.recv().unwrap().bytes, b"pasted-code-4711\n");
                let end = kept.run_end(Some(3), false, &SecretMasks::default());
                assert_eq!(end.output, RunOutput::NotKept);
                assert_eq!(end.cause(), "the maintenance run ended with exit status 3");
            }
        }

        /// Review von GitHub #188: `HostSearch::of_profile` liest `[env].PATH`
        /// des Profils und nichts aus `sandbox.env`. Das gilt, weil die Sitzung
        /// eines Wartungslaufs `sandbox.env` nie bekommt, anders als eine
        /// gewöhnliche Sitzung; hier steht es fest. Der Suchpfad der Sitzung ist
        /// der, in dem die Suche vor dem Lauf sucht. Denselben Satz prüft
        /// `a_maintenance_run_gets_nothing_of_sandbox_env` an einem echten Lauf.
        ///
        /// Mutationsbeweis: Hängt [`Inner::run_session`] `config.sandbox.env` an
        /// die Umgebung der Sitzung an, ist der Test rot.
        #[test]
        fn a_maintenance_session_carries_nothing_of_sandbox_env() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let paths = paths_in(&home);
            let profiles = paths.profiles_dir().join("sandbox");
            std::fs::create_dir_all(&profiles).unwrap();
            std::fs::write(
                profiles.join("default.toml"),
                include_str!("../../../../../profiles/sandbox/default.toml"),
            )
            .unwrap();
            let run_home = home.join("run-home");
            std::fs::create_dir_all(&run_home).unwrap();

            let mut config = Config::default();
            for (name, value) in [
                ("PATH", "/opt/only-config-188/bin"),
                ("ONLY_CONFIG_188", "set"),
            ] {
                config.sandbox.env.insert(name.to_owned(), value.to_owned());
            }
            let service = SandboxService::new(
                SessionResolver::for_config(paths, config.clone()),
                SessionId::new(),
                SandboxPorts::none(),
            );
            let prepared = service
                .inner
                .run_session(
                    &config,
                    &RunShape {
                        home: &run_home,
                        agent: &known_agents()[0],
                        command: vec!["/bin/sh".into()],
                        env: vec![("HOME".to_owned(), MAINTENANCE_HOME_DST.to_owned())],
                        mount: None,
                    },
                )
                .unwrap_or_else(|found| panic!("the session is prepared: {found:?}"));
            let env = prepared.profile.effective_env(&prepared.session, None);
            let value = |name: &str| {
                env.iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
            };
            assert_eq!(value("ONLY_CONFIG_188"), None, "{env:?}");
            assert!(
                env.iter()
                    .all(|(_, value)| !value.contains("only-config-188")),
                "{env:?}"
            );
            assert_eq!(value("PATH"), Some(host_search(&prepared).path()));
            assert_eq!(value("PATH"), Some("/usr/local/bin:/usr/bin:/bin"));
            // The variables of the run itself do arrive.
            assert_eq!(value("HOME"), Some(MAINTENANCE_HOME_DST));
        }

        /// A service without ports, for the state of its runs.
        fn bare_service(home: &std::path::Path) -> SandboxService {
            SandboxService::new(
                SessionResolver::for_config(paths_in(home), Config::default()),
                SessionId::new(),
                SandboxPorts::none(),
            )
        }

        fn running_login(sandbox: &str) -> v1::AgentMaintenance {
            v1::AgentMaintenance {
                sandbox_id: sandbox.to_owned(),
                task: "login".to_owned(),
                state: STATE_RUNNING.to_owned(),
                ..v1::AgentMaintenance::default()
            }
        }

        /// Review von GitHub #236: Abbruch und Beginn der Übernahme
        /// entscheiden sich unter einem Schloss. Beginnt die Übernahme
        /// zuerst, kommt der Abbruch zu spät, beansprucht nichts und lässt
        /// keinen Vermerk liegen; kommt der Abbruch zuerst, endet der Lauf als
        /// `cancelled`, und ein zweiter Abbruch findet nichts mehr.
        ///
        /// Mutationsbeweis: Prüft `claim_cancel` die Phase `TakingOver` nicht,
        /// oder setzt `ended_by_cancel` sie nicht, beansprucht der späte
        /// Abbruch den Lauf, und der Test ist rot.
        #[test]
        fn a_cancel_and_the_takeover_never_cross() {
            let dir = tempfile::tempdir().unwrap();
            let service = bare_service(&dir.path().canonicalize().unwrap());
            let inner = &service.inner;
            let agent = known_agents()[0].id;

            // The takeover first: the cancel is too late.
            let run = running_login("s1");
            lock(&inner.maintenance).insert(agent.to_owned(), run.clone());
            assert!(!inner.ended_by_cancel(agent, &run));
            assert_eq!(inner.claim_cancel(agent), CancelClaim::TooLate);
            assert_eq!(
                lock(&inner.run_phases).get(agent),
                Some(&RunPhase::TakingOver)
            );
            drop(TakeoverPhase {
                inner: Arc::clone(inner),
                agent,
            });
            assert!(lock(&inner.run_phases).is_empty());

            // The cancel first: the run ends cancelled, nothing is left.
            let run = running_login("s2");
            lock(&inner.maintenance).insert(agent.to_owned(), run.clone());
            assert_eq!(
                inner.claim_cancel(agent),
                CancelClaim::Claimed("s2".to_owned())
            );
            assert!(inner.ended_by_cancel(agent, &run));
            let ended = lock(&inner.maintenance).get(agent).cloned().unwrap();
            assert_eq!(ended.state, STATE_CANCELLED);
            assert_eq!(ended.sandbox_id, "s2");
            assert!(ended.diagnostics.is_empty());
            assert!(lock(&inner.run_phases).is_empty());
            assert_eq!(inner.claim_cancel(agent), CancelClaim::NothingRuns);
        }

        /// Review von GitHub #236: Ein Abbruch, den keine Übernahme las,
        /// bleibt nicht liegen, sobald der Lauf nicht mehr geht; solange er
        /// geht, bleibt er.
        ///
        /// Mutationsbeweis: Ohne `drop_stale_cancel` bleibt der Vermerk, und
        /// der Test ist rot.
        #[test]
        fn a_cancel_nobody_read_is_not_left_behind() {
            let dir = tempfile::tempdir().unwrap();
            let service = bare_service(&dir.path().canonicalize().unwrap());
            let inner = &service.inner;
            let agent = known_agents()[0].id;
            lock(&inner.maintenance).insert(agent.to_owned(), running_login("s3"));
            assert!(matches!(inner.claim_cancel(agent), CancelClaim::Claimed(_)));
            inner.drop_stale_cancel(agent);
            assert_eq!(
                lock(&inner.run_phases).get(agent),
                Some(&RunPhase::Cancelled)
            );
            if let Some(run) = lock(&inner.maintenance).get_mut(agent) {
                STATE_FAILED.clone_into(&mut run.state);
            }
            inner.drop_stale_cancel(agent);
            assert!(lock(&inner.run_phases).is_empty());
        }

        /// GitHub #247: Eine laufende Installation nennt ihren Schritt mit
        /// Schlüssel und Werten neben der englischen Zeile. Solange das
        /// Installationsprogramm läuft, ist die Zeile seine letzte; in der
        /// Übernahme ist sie der Satz des Schritts. Ein Lauf ohne Schritt
        /// (Anmeldung) behält die Zeile wie bisher und nennt keinen, ein
        /// beendeter nennt keinen, und eine Anmeldung nimmt den Schritt
        /// eines früheren Laufs heraus.
        ///
        /// Der Schritt der Übernahme kommt über `step_reporter`, denselben
        /// Melder, den `accompany_run` an `commit_reporting` gibt. Dass
        /// `accompany_run` ihn wirklich übergibt, prüft dieser Test nicht
        /// (dafür bräuchte er einen ganzen Lauf in einer Sandbox); dass
        /// `commit_reporting` meldet, prüft
        /// `the_takeover_reports_its_steps` in der Sandbox-Crate.
        ///
        /// Mutationsbeweis: Setzt `maintenance_runs` `step` nicht, schreibt
        /// `step_reporter` nichts in `run_steps`, oder nimmt
        /// `remember_first_step` für eine Anmeldung nichts heraus, ist der
        /// Test rot.
        #[test]
        fn a_running_install_names_its_step() {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let service = bare_service(&home);
            let inner = &service.inner;
            let agent = known_agents()
                .iter()
                .find(|agent| {
                    agent.recipe.is_some_and(|recipe| {
                        recipe.login_run.is_some()
                            && recipe.credential_format.is_some()
                            && recipe.credential_file.is_some()
                    })
                })
                .expect("a known agent logs in in isolation");
            let id = agent.id;
            let name = agent.display_name;
            let mut tail = RunTail::new();
            tail.push(b"Downloading 18 of 42 MB\n");
            lock(&inner.run_tails).insert(id.to_owned(), Arc::new(Mutex::new(tail)));
            lock(&inner.maintenance).insert(
                id.to_owned(),
                v1::AgentMaintenance {
                    sandbox_id: "s7".to_owned(),
                    task: "install".to_owned(),
                    state: STATE_RUNNING.to_owned(),
                    ..v1::AgentMaintenance::default()
                },
            );
            lock(&inner.run_steps).insert(id.to_owned(), RunStep::run_installer(agent));
            let run = service.maintenance_runs().remove(id).unwrap();
            assert_eq!(run.progress, "Downloading 18 of 42 MB");
            let step = run.step.expect("a running install names its step");
            assert_eq!(step.key, "run_installer");
            assert_eq!(
                step.values,
                vec![v1::AgentRunStepValue {
                    name: "agent".to_owned(),
                    value: name.to_owned(),
                }]
            );

            // The takeover: its own sentence, not the installer's last line,
            // reported through the same reporter the takeover gets.
            let mut report = inner.step_reporter(id);
            report(RunStep::StoreVersion {
                agent: name.to_owned(),
                version: "1.2.3".to_owned(),
            });
            let run = service.maintenance_runs().remove(id).unwrap();
            assert_eq!(
                run.progress,
                format!("Storing {name} 1.2.3 in the isolated installation")
            );
            let step = run.step.unwrap();
            assert_eq!(step.key, "store_version");
            assert_eq!(step.values.len(), 2);

            // A finished run names no step.
            if let Some(run) = lock(&inner.maintenance).get_mut(id) {
                STATE_DONE.clone_into(&mut run.state);
            }
            assert_eq!(service.maintenance_runs()[id].step, None);

            // A sign-in takes the step of the install out.
            let paths = paths_in(&home);
            installed_by_hand(&paths, agent);
            let login = account::prepare(
                &paths,
                agent,
                MaintenanceTask::Login,
                SessionId::new(),
                None,
            )
            .unwrap_or_else(|found| panic!("{found:?}"));
            inner.remember_first_step(id, &Job::Agent(Box::new(login)));
            lock(&inner.maintenance).insert(id.to_owned(), running_login("s8"));
            let run = service.maintenance_runs().remove(id).unwrap();
            assert_eq!(run.step, None);
            assert_eq!(run.progress, "Downloading 18 of 42 MB");
        }

        /// Review von GitHub #236: Ein Code, den der Agent ausgibt, bevor
        /// der Eintrag seines Laufs steht, geht nicht verloren; der Leser
        /// hält ihn, und der Eintrag übernimmt ihn.
        ///
        /// Mutationsbeweis: Schreibt der Leser den Code nur in den Eintrag,
        /// bleibt der Platz leer, und der Test ist rot.
        #[test]
        fn a_device_code_before_the_entry_is_kept() {
            const LOGIN: humanitl_sandbox::agent::depot::LoginRecipe =
                humanitl_sandbox::agent::depot::LoginRecipe {
                    args: &["login"],
                    hosts: &[humanitl_sandbox::agent::depot::InstallHost {
                        host: "login.example.invalid",
                        evidence: "https://example.invalid/ (stand-in)",
                    }],
                    callback: None,
                    named: None,
                    device_flow_setting: None,
                    token: None,
                    device_code: Some(humanitl_sandbox::agent::depot::DeviceCodeForm {
                        after: "one-time code",
                        min_len: 4,
                        max_len: 32,
                        evidence: "https://example.invalid/ (stand-in)",
                    }),
                    export: None,
                    rejections: &[],
                };
            let dir = tempfile::tempdir().unwrap();
            let service = bare_service(&dir.path().canonicalize().unwrap());
            let (forward, terminal) = std::sync::mpsc::channel();
            let (tx, reading) = service.inner.read_login_urls(&LOGIN, forward);
            tx.send(chunk(
                b"Open https://login.example.invalid/device\nEnter this one-time code\n  QRST-7890\n",
            ))
            .unwrap();
            // The reader forwards a piece only after it read it.
            terminal
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the piece passes the reader");
            assert!(lock(&service.inner.maintenance).is_empty());
            let code = lock(&reading.device_code)
                .clone()
                .expect("the code is kept");
            assert_eq!(code.code, "QRST-7890");
            assert_eq!(
                code.address.map(|url| url.url).as_deref(),
                Some("https://login.example.invalid/device")
            );
            drop(tx);
        }

        /// GitHub #268: A line with which the agent rejects a pasted code
        /// reaches the running sign-in as reason, next step and count, and
        /// nothing of the output goes with it: neither the code the agent
        /// echoed nor the line. A second rejection counts on; unknown output
        /// leaves the entry as it was. A rejection before the entry stands is
        /// kept like a device code.
        ///
        /// Mutation proof: Without the reader writing the rejection into the
        /// entry, `sign_in_rejection` stays empty and the test is red; with
        /// the count not counting on, the second rejection is red; without
        /// `enter_running` taking the early one, the entry is red.
        #[test]
        fn a_rejected_code_reaches_the_run_without_the_code() {
            use prost::Message as _;
            const CODE: &str = "Zq7Wv3Ks9Lm2Np5Rt8Xy";
            let login = humanitl_sandbox::agent::depot::recipe::CLAUDE_SIGN_IN;
            let dir = tempfile::tempdir().unwrap();
            let service = bare_service(&dir.path().canonicalize().unwrap());
            let (forward, terminal) = std::sync::mpsc::channel();
            let (tx, reading) = service.inner.read_login_urls(&login, forward);
            let pass = |bytes: &[u8]| {
                tx.send(chunk(bytes)).unwrap();
                terminal
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .expect("the piece passes the reader");
            };
            // Before the entry: kept by the reader.
            pass(
                format!("> {CODE}\r\n \u{2718} That doesn't look like the full code.\r\n")
                    .as_bytes(),
            );
            assert!(lock(&service.inner.maintenance).is_empty());
            let early = lock(&reading.rejection).clone().expect("kept");
            assert_eq!(
                (early.reason.as_str(), early.next.as_str(), early.count),
                ("incomplete", "paste_again", 1)
            );

            // The entry takes what the reader found before it stood.
            service
                .inner
                .enter_running("claude", &running_login("s9"), Some(&reading));
            assert_eq!(
                service.maintenance_runs()["claude"].sign_in_rejection,
                Some(early.clone())
            );
            // Unknown output leaves it as it was.
            pass(b"Paste code here if prompted > ");
            assert_eq!(
                service.maintenance_runs()["claude"].sign_in_rejection,
                Some(early)
            );
            pass(
                format!(
                    "{CODE}#tail\r\n \u{2718} OAuth error: That code wasn't accepted. Sign in again.\r\n"
                )
                .as_bytes(),
            );
            let run = service.maintenance_runs().remove("claude").unwrap();
            assert_eq!(
                run.sign_in_rejection,
                Some(v1::AgentSignInRejection {
                    reason: "not_accepted".to_owned(),
                    next: "new_sign_in".to_owned(),
                    count: 2,
                })
            );
            // Nothing of the output in the state: not the code, not the line.
            let bytes = run.encode_to_vec();
            let wire = String::from_utf8_lossy(&bytes);
            assert!(!wire.contains(CODE), "{wire}");
            assert!(!wire.contains("OAuth"), "{wire}");
            assert!(!format!("{run:?}").contains(CODE));
            drop(tx);
        }

        /// GitHub #268: A sign-in cancelled after the agent rejected a
        /// pasted code keeps the rejection, so the terminal attached to it
        /// and the app still say why the code did not do; a run without one
        /// ends cancelled without one.
        ///
        /// Mutation proof: without the copy in `ended_by_cancel` the
        /// cancelled entry has no rejection, and the test is red.
        #[test]
        fn a_cancelled_sign_in_keeps_its_rejection() {
            let dir = tempfile::tempdir().unwrap();
            let service = bare_service(&dir.path().canonicalize().unwrap());
            let inner = &service.inner;
            let agent = known_agents()[0].id;
            let rejection = v1::AgentSignInRejection {
                reason: "not_accepted".to_owned(),
                next: "new_sign_in".to_owned(),
                count: 1,
            };
            let run = v1::AgentMaintenance {
                sign_in_rejection: Some(rejection.clone()),
                ..running_login("s1")
            };
            lock(&inner.maintenance).insert(agent.to_owned(), run.clone());
            assert_eq!(
                inner.claim_cancel(agent),
                CancelClaim::Claimed("s1".to_owned())
            );
            // The run as it started, without the rejection the reader wrote
            // into the entry later.
            assert!(inner.ended_by_cancel(agent, &running_login("s1")));
            let ended = lock(&inner.maintenance).get(agent).cloned().unwrap();
            assert_eq!(ended.state, STATE_CANCELLED);
            assert_eq!(ended.sign_in_rejection, Some(rejection));

            let run = running_login("s2");
            lock(&inner.maintenance).insert(agent.to_owned(), run.clone());
            inner.claim_cancel(agent);
            assert!(inner.ended_by_cancel(agent, &run));
            let ended = lock(&inner.maintenance).get(agent).cloned().unwrap();
            assert_eq!(ended.sign_in_rejection, None);
        }
    }
}
