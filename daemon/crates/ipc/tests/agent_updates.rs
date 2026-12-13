//! Agents installed in isolation kept up to date (GitHub #203), against a
//! stand-in vendor on the loopback.
//!
//! No test reaches the internet, none downloads or starts a vendor's
//! program. The stand-in is a small HTTP/1.1 server on `127.0.0.1` that
//! counts every request and names version `2.0.0` for every agent; the
//! background service asks it over its own connection stack, the same as
//! for the vendors (`IpcServer::with_update_source`,
//! `with_agent_update_stand_ins`). Claude Code lies in the depot as version
//! `1.0.0`, put there by hand. The maintenance run of an automatic update is
//! a stand-in too: it records the call and answers as the sandbox service
//! would, after a successful takeover or after a failed run; the run itself
//! with its checks is the one of `agents update` (tests of
//! `depot_maintenance.rs` and of the sandbox crate).
//!
//! Proved here:
//!
//! 1. With the default `agents.auto_update = "off"` no request leaves, not
//!    in a round of the background service and not in a status, until a
//!    person asks (`Status.check_versions`).
//! 2. `notify` asks once and shows the newer version; nothing is installed.
//! 3. At most one request per agent per day, also over several rounds.
//! 4. `install` updates only while no session holds the agent; afterwards
//!    the status says so in one line.
//! 5. A failed automatic update leaves the old version usable, shows the
//!    cause, offers the manual update, and is not retried every round.
//! 6. A redirect to a host the recipe does not name is refused.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use humanitl_config::{Config, Paths};
use humanitl_core::SessionId;
use humanitl_ipc::agent_updates::{Pending, Runner};
use humanitl_ipc::server::IpcServer;
use humanitl_ipc::v1;
use humanitl_ipc::v1::humanitl_server::Humanitl as _;
use humanitl_sandbox::agent::depot::{Depot, KnownAgent};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tonic::Request;
use url::Url;

/// What the stand-in vendor answers.
#[derive(Clone, Copy)]
enum Answer {
    /// `2.0.0` for every agent.
    Version,
    /// A redirect to a host no recipe names.
    Elsewhere,
}

/// A stand-in vendor that counts every request.
async fn vendor(answer: Answer) -> (u16, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0_u8; 4096];
                let _ = stream.read(&mut buf).await;
                let reply = match answer {
                    Answer::Version => {
                        "HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: close\r\n\r\n2.0.0\n"
                            .to_owned()
                    }
                    Answer::Elsewhere => {
                        "HTTP/1.1 302 Found\r\nlocation: https://elsewhere.invalid/x\r\n\
                         content-length: 0\r\nconnection: close\r\n\r\n"
                            .to_owned()
                    }
                };
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (port, hits)
}

/// What the stand-in of the maintenance run does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    /// Takes `2.0.0` over as `agents update` would.
    Succeeds,
    /// Ends with an error; nothing is taken over.
    Fails,
    /// Gives way to a person's start, as the sandbox service answers then.
    GivesWay,
}

/// A stand-in of the maintenance run that records each call.
/// The calls a stand-in run saw: agent and version.
type Calls = Arc<Mutex<Vec<(String, String)>>>;

fn runner(paths: &Paths, run: Run) -> (Runner, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    let paths = paths.clone();
    let runner: Runner = Arc::new(move |agent: &'static KnownAgent, version: String| {
        seen.lock()
            .unwrap()
            .push((agent.id.to_owned(), version.clone()));
        let paths = paths.clone();
        Box::pin(async move {
            if run == Run::GivesWay {
                return Ok(v1::AgentMaintenance {
                    task: "update".to_owned(),
                    state: "deferred".to_owned(),
                    ..v1::AgentMaintenance::default()
                });
            }
            if run == Run::Fails {
                return Ok(v1::AgentMaintenance {
                    task: "update".to_owned(),
                    state: "failed".to_owned(),
                    diagnostics: vec![v1::Diagnostic {
                        code: "AGENT_011".to_owned(),
                        why: "the maintenance run ended with exit status 22: curl: (22) The \
                              requested URL returned error: 503"
                            .to_owned(),
                        ..v1::Diagnostic::default()
                    }],
                    ..v1::AgentMaintenance::default()
                });
            }
            put_version(&paths, &version);
            std::fs::remove_file(Depot::of(&paths, "claude").root().join("current")).unwrap();
            std::os::unix::fs::symlink(
                format!("program/{version}"),
                Depot::of(&paths, "claude").root().join("current"),
            )
            .unwrap();
            Ok(v1::AgentMaintenance {
                task: "update".to_owned(),
                state: "done".to_owned(),
                version,
                previous: "1.0.0".to_owned(),
                ..v1::AgentMaintenance::default()
            })
        }) as Pending<v1::AgentMaintenance>
    });
    (runner, calls)
}

fn paths_in(dir: &Path) -> Paths {
    Paths::new(humanitl_config::Env::from_pairs([
        ("HOME", dir.display().to_string()),
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        ("XDG_DATA_HOME", dir.join("data").display().to_string()),
        ("XDG_RUNTIME_DIR", dir.join("run").display().to_string()),
    ]))
}

/// `program/<version>/` of Claude Code with its manifest.
fn put_version(paths: &Paths, version: &str) {
    let depot = Depot::of(paths, "claude");
    let dir = depot.program_dir().join(version);
    for dir in [
        depot.root().parent().unwrap().to_path_buf(),
        depot.root().to_path_buf(),
        depot.program_dir(),
        dir.clone(),
        depot.config_dir(),
        depot.credentials_dir(),
    ] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let program = dir.join("claude");
    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let manifest = dir.join("manifest.json");
    std::fs::write(
        &manifest,
        format!(
            r#"{{"version":"{version}","source":"https://example.invalid/","signature":"unsigned"}}"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// Claude Code `1.0.0` in the depot, as after an install.
fn install_claude(paths: &Paths) -> Depot {
    put_version(paths, "1.0.0");
    let depot = Depot::of(paths, "claude");
    std::os::unix::fs::symlink("program/1.0.0", depot.root().join("current")).unwrap();
    assert_eq!(depot.installed().unwrap().version, "1.0.0");
    depot
}

/// A background service over throwaway paths whose version checks ask the
/// stand-in, with `config_toml` as its configuration.
fn server(dir: &Path, port: u16, config_toml: &str, runner: Option<Runner>) -> IpcServer {
    let config = Config::default();
    let paths = paths_in(dir);
    std::fs::create_dir_all(dir.join("config/humanitl")).unwrap();
    std::fs::write(dir.join("config/humanitl/config.toml"), config_toml).unwrap();
    IpcServer::over_the_recording(&config, Some(SessionId::new()))
        .with_paths(paths)
        .with_update_source(
            &config,
            // Humanitl's own update check is not under test; nothing asks it.
            Url::parse(&format!("http://127.0.0.1:{port}/humanitl-latest")).unwrap(),
            format!("http://127.0.0.1:{port}/releases/download/"),
            [1_u8; 32],
            dir.join("exe"),
            dir.join("root"),
        )
        .unwrap()
        .with_agent_update_stand_ins(
            Url::parse(&format!("http://127.0.0.1:{port}/latest/")).unwrap(),
            runner,
        )
}

async fn status(server: &IpcServer, check_versions: bool) -> v1::AgentDepot {
    status_for(server, check_versions, "").await
}

/// The status, asking only `agent`'s vendor when it names one.
async fn status_for(server: &IpcServer, check_versions: bool, agent: &str) -> v1::AgentDepot {
    let all = server
        .agents(Request::new(v1::AgentsRequest {
            op: Some(v1::agents_request::Op::Status(v1::agents_request::Status {
                check_versions,
                agent: agent.to_owned(),
            })),
        }))
        .await
        .unwrap()
        .into_inner();
    all.agents
        .into_iter()
        .find(|entry| entry.agent == "claude")
        .unwrap()
}

#[tokio::test]
async fn with_the_default_off_no_request_leaves_until_the_person_asks() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    install_claude(&paths);
    let (port, hits) = vendor(Answer::Version).await;
    let (runner, calls) = runner(&paths, Run::Succeeds);
    // No `agents.auto_update` at all: the default.
    let server = server(dir.path(), port, "", Some(runner));
    for _ in 0..3 {
        assert!(server.agent_update_tick().await.is_empty());
    }
    let shown = status(&server, false).await;
    assert_eq!(hits.load(Ordering::SeqCst), 0, "off asked on its own");
    let check = shown.version_check.unwrap();
    assert_eq!(check.mode, "off");
    assert!(check.available);
    assert!(check.checked_at.is_empty());
    assert!(!check.newer);
    // A person asks: one request, the installed agent only.
    let shown = status(&server, true).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let check = shown.version_check.unwrap();
    assert_eq!(check.latest, "2.0.0");
    assert!(check.newer);
    assert!(!check.checked_at.is_empty());
    // Asked or not, `off` installs nothing.
    assert!(server.agent_update_tick().await.is_empty());
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn notify_shows_the_newer_version_and_installs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let depot = install_claude(&paths);
    let (port, hits) = vendor(Answer::Version).await;
    let (runner, calls) = runner(&paths, Run::Succeeds);
    let server = server(
        dir.path(),
        port,
        "[agents]\nauto_update = \"notify\"\n",
        Some(runner),
    );
    assert!(server.agent_update_tick().await.is_empty());
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let shown = status(&server, false).await;
    assert_eq!(shown.version, "1.0.0");
    let check = shown.version_check.unwrap();
    assert_eq!(check.mode, "notify");
    assert_eq!(check.latest, "2.0.0");
    assert!(check.newer);
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(depot.installed().unwrap().version, "1.0.0");
    assert!(shown.auto_update.is_none());
}

#[tokio::test]
async fn the_check_asks_at_most_once_a_day_per_agent() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    install_claude(&paths);
    let (port, hits) = vendor(Answer::Version).await;
    // `install` for Claude Code only through its own key; nothing else is
    // installed, so no other vendor is asked.
    let server = server(
        dir.path(),
        port,
        "[agents.claude]\nauto_update = \"notify\"\n",
        None,
    );
    for _ in 0..5 {
        server.agent_update_tick().await;
        let _ = status(&server, false).await;
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "more than one request a day"
    );
    // A restarted background service remembers the day.
    let again = self::server(
        dir.path(),
        port,
        "[agents.claude]\nauto_update = \"notify\"\n",
        None,
    );
    again.agent_update_tick().await;
    assert_eq!(hits.load(Ordering::SeqCst), 1, "a restart asked again");
}

#[tokio::test]
async fn install_waits_while_a_session_holds_the_agent_and_then_updates() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let depot = install_claude(&paths);
    let (port, hits) = vendor(Answer::Version).await;
    let (runner, calls) = runner(&paths, Run::Succeeds);
    let server = server(
        dir.path(),
        port,
        "[agents]\nauto_update = \"install\"\n",
        Some(runner),
    );
    // A session holds Claude Code's installation (a sandbox of this
    // service or a local `humanitl sandbox run`).
    let session = depot.reserve_for_session().unwrap();
    assert!(server.agent_update_tick().await.is_empty());
    assert!(server.agent_update_tick().await.is_empty());
    assert!(calls.lock().unwrap().is_empty(), "updated during a session");
    assert_eq!(depot.installed().unwrap().version, "1.0.0");
    let shown = status(&server, false).await;
    assert!(shown.version_check.unwrap().newer);
    drop(session);
    // No session: the next round updates, without asking the vendor again.
    assert_eq!(server.agent_update_tick().await, vec!["claude"]);
    assert_eq!(
        *calls.lock().unwrap(),
        vec![("claude".to_owned(), "2.0.0".to_owned())]
    );
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let shown = status(&server, false).await;
    assert_eq!(shown.version, "2.0.0");
    assert!(!shown.version_check.unwrap().newer);
    let last = shown.auto_update.expect("the finished update is shown");
    assert_eq!(last.state, "done");
    assert_eq!(last.version, "2.0.0");
    assert_eq!(last.previous, "1.0.0");
    assert!(last.diagnostics.is_empty());
    // The previous version stays for `agents update --version`.
    assert!(shown.versions.contains(&"1.0.0".to_owned()));
    // Up to date: nothing more to do.
    assert!(server.agent_update_tick().await.is_empty());
}

#[tokio::test]
async fn a_failed_automatic_update_keeps_the_old_version_and_names_the_cause() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let depot = install_claude(&paths);
    let (port, _hits) = vendor(Answer::Version).await;
    let (runner, calls) = runner(&paths, Run::Fails);
    let server = server(
        dir.path(),
        port,
        "[agents]\nauto_update = \"install\"\n",
        Some(runner),
    );
    assert_eq!(server.agent_update_tick().await, vec!["claude"]);
    let shown = status(&server, false).await;
    // The old version is the one sessions start, and it is usable.
    assert_eq!(shown.version, "1.0.0");
    assert_eq!(depot.installed().unwrap().version, "1.0.0");
    let last = shown.auto_update.expect("the failure is shown");
    assert_eq!(last.state, "failed");
    assert_eq!(last.version, "2.0.0");
    assert_eq!(last.previous, "1.0.0");
    assert_eq!(last.diagnostics[0].code, "AGENT_011");
    assert!(last.diagnostics[0].why.contains("503"), "{last:?}");
    // Nothing of the failed run stays in the depot; "Try again" is a
    // manual update, which a service with a sandbox offers
    // (`actions.update`; this one runs without).
    assert_eq!(shown.versions, vec!["1.0.0".to_owned()]);
    // A notice, not an error of the agent: nothing in its findings.
    assert!(
        shown
            .diagnostics
            .iter()
            .all(|found| found.code != "AGENT_011"),
        "{:?}",
        shown.diagnostics
    );
    // Not again every round: the next attempt waits for the next check.
    assert!(server.agent_update_tick().await.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 1);
    // "Try again" by hand took 2.0.0 over: the notice has nothing left to say.
    put_version(&paths, "2.0.0");
    std::fs::remove_file(depot.root().join("current")).unwrap();
    std::os::unix::fs::symlink("program/2.0.0", depot.root().join("current")).unwrap();
    let shown = status(&server, false).await;
    assert_eq!(shown.version, "2.0.0");
    assert!(shown.auto_update.is_none(), "{:?}", shown.auto_update);
}

#[tokio::test]
async fn a_redirect_to_a_host_the_recipe_does_not_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    install_claude(&paths);
    let (port, hits) = vendor(Answer::Elsewhere).await;
    let server = server(dir.path(), port, "", None);
    let shown = status(&server, true).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let check = shown.version_check.unwrap();
    assert!(check.latest.is_empty());
    assert!(!check.newer);
    assert_eq!(check.diagnostics[0].code, "AGENT_022");
    assert!(
        check.diagnostics[0]
            .why
            .contains("not a host of the agent's recipe"),
        "{:?}",
        check.diagnostics
    );
    assert_eq!(shown.version, "1.0.0");
}

/// Review of #203: `agents status <id> --check` asks only that agent's
/// vendor. Mutation proof: without the filter, Claude Code's vendor is
/// asked for a check of pi.
#[tokio::test]
async fn a_check_for_one_agent_asks_only_its_vendor() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    install_claude(&paths);
    let (port, hits) = vendor(Answer::Version).await;
    let server = server(dir.path(), port, "", None);
    let _ = status_for(&server, true, "pi").await;
    assert_eq!(hits.load(Ordering::SeqCst), 0, "pi is not installed");
    let shown = status_for(&server, true, "claude").await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(shown.version_check.unwrap().latest, "2.0.0");
}

/// Review of #203: once a day does not hang on the state file. With a file
/// that cannot be written, the attempt is kept in memory and the next
/// rounds ask nobody. Mutation proof: without the memory, every round asks.
#[tokio::test]
async fn once_a_day_holds_when_the_state_file_cannot_be_written() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    install_claude(&paths);
    // A directory where the file should be: neither written nor replaced.
    std::fs::create_dir_all(paths.data_dir().join("agent-updates.json/blocked")).unwrap();
    let (port, hits) = vendor(Answer::Version).await;
    let server = server(
        dir.path(),
        port,
        "[agents]\nauto_update = \"notify\"\n",
        None,
    );
    for _ in 0..4 {
        server.agent_update_tick().await;
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "a round asked again");
}

/// Review of #203: an automatic update that gave way to a person's start is
/// no failure: no notice, no wait of a day, the next round tries again with
/// the old version still installed. Mutation proof: counted as a failure,
/// the next round does not try again and a notice appears.
#[tokio::test]
async fn an_update_that_gave_way_to_a_start_is_tried_again_and_shows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    let depot = install_claude(&paths);
    let (port, _hits) = vendor(Answer::Version).await;
    let (runner, calls) = runner(&paths, Run::GivesWay);
    let server = server(
        dir.path(),
        port,
        "[agents]\nauto_update = \"install\"\n",
        Some(runner),
    );
    assert!(server.agent_update_tick().await.is_empty());
    let shown = status(&server, false).await;
    assert!(shown.auto_update.is_none(), "{:?}", shown.auto_update);
    assert_eq!(depot.installed().unwrap().version, "1.0.0");
    assert!(server.agent_update_tick().await.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 2, "the next round tries again");
}
