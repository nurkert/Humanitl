//! The check for a newer version of an agent installed in isolation, and
//! what the background service remembers of it (GitHub #203).
//!
//! Nothing here sends a request. The background service asks the address of
//! a recipe's [`LatestVersion`] itself and hands the answer to
//! [`read_answer`]; this module decides from data alone:
//!
//! - **whether to ask** ([`should_ask`]): on request always; on its own only
//!   with `agents.auto_update` `notify` or `install`, for an installed agent,
//!   and at most once a day per agent ([`CHECK_INTERVAL`], counted from the
//!   last attempt, an answer or not);
//! - **what the answer says** ([`read_answer`]): the version only, at the
//!   recipe's JSON pointer or the first line, without the vendor's prefix,
//!   and only in the form of a version directory's name;
//! - **whether it is newer** ([`newer`]) than the installed version;
//! - **what stays between runs** ([`UpdateStates`]): per agent the time of
//!   the last check, its answer or its failure, and the last automatic
//!   update, in `agent-updates.json` under the data directory of the
//!   background service. State, not configuration: `config.toml` holds only
//!   the switch.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use humanitl_config::{AutoUpdate, Paths};
use humanitl_core::diagnostics::codes::AGENT_022;
use humanitl_core::{Diagnostic, FixAction, Severity};
use serde::{Deserialize, Serialize};

use super::recipe::LatestVersion;
use super::store::version_name_ok;

/// At most this often the background service asks one vendor on its own.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// How long the last automatic update stays visible.
pub const NOTICE_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The file under the data directory.
pub const STATE_FILE: &str = "agent-updates.json";

/// The largest state file read; anything larger counts as empty.
const STATE_CAP: u64 = 256 * 1024;

/// What the background service remembers of one agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentUpdateState {
    /// The last attempt to ask the vendor, seconds since the Unix epoch;
    /// `0` for never.
    #[serde(default)]
    pub checked_at: u64,
    /// The version the vendor named then; empty after a failure.
    #[serde(default)]
    pub latest: String,
    /// Why the last attempt failed: the code and the sentence of the
    /// finding; empty after an answer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check_code: String,
    /// The sentence of that finding.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub check_why: String,
    /// The last automatic update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_update: Option<AutoUpdateRecord>,
}

/// One automatic update and how it ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoUpdateRecord {
    /// When it ended, seconds since the Unix epoch.
    pub at: u64,
    /// Whether the new version was taken over.
    pub ok: bool,
    /// The version it went to, or should have.
    pub version: String,
    /// The version before; it stays in the depot.
    #[serde(default)]
    pub previous: String,
    /// The code of the cause of a failure; empty when it went through.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// The sentence of the cause of a failure.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl AgentUpdateState {
    /// The failure of the last check as a finding, if it failed.
    #[must_use]
    pub fn check_failure(&self) -> Option<Diagnostic> {
        (!self.check_code.is_empty()).then(|| check_failed(self.check_why.clone()))
    }

    /// Notes an answer of the vendor at `now`.
    pub fn answered(&mut self, latest: String, now: u64) {
        self.checked_at = now;
        self.latest = latest;
        self.check_code.clear();
        self.check_why.clear();
    }

    /// Notes a failed attempt at `now`; the version known before is
    /// forgotten, so nothing is installed on an old answer.
    pub fn failed(&mut self, found: &Diagnostic, now: u64) {
        self.checked_at = now;
        self.latest.clear();
        found.code.as_str().clone_into(&mut self.check_code);
        self.check_why.clone_from(&found.why);
    }

    /// Whether an automatic update to `latest` failed within the last
    /// [`CHECK_INTERVAL`]: then the next attempt waits for the next check,
    /// instead of trying the same version again every hour.
    #[must_use]
    pub fn failed_recently(&self, latest: &str, now: u64) -> bool {
        self.last_update.as_ref().is_some_and(|last| {
            !last.ok
                && last.version == latest
                && now.saturating_sub(last.at) < CHECK_INTERVAL.as_secs()
        })
    }
}

/// Whether to ask the vendor of one agent now (GitHub #203).
///
/// Only for an installed agent: there is nothing to compare otherwise.
/// `asked` is a person's request in this moment (`agents status --check`,
/// "Check for updates"): then always. Otherwise only with `mode` other than
/// `off`, and once [`CHECK_INTERVAL`] has passed since the last attempt. A
/// last attempt in the future (a clock set back) counts as due, so a wrong
/// clock never stops the checks for good.
#[must_use]
pub fn should_ask(
    mode: AutoUpdate,
    asked: bool,
    installed: bool,
    state: &AgentUpdateState,
    now: u64,
) -> bool {
    if !installed {
        return false;
    }
    if asked {
        return true;
    }
    if !mode.checks() {
        return false;
    }
    state.checked_at == 0
        || now < state.checked_at
        || now - state.checked_at >= CHECK_INTERVAL.as_secs()
}

/// The version in a vendor's answer (GitHub #203): at the recipe's JSON
/// pointer, or the answer's first line, without the recipe's prefix.
///
/// # Errors
///
/// `AGENT_022` when the answer is not JSON where a pointer is declared, the
/// pointer names no string, or the result is not a version name.
pub fn read_answer(source: &LatestVersion, body: &[u8]) -> Result<String, Diagnostic> {
    let raw = match source.pointer {
        Some(pointer) => {
            let value: serde_json::Value = serde_json::from_slice(body).map_err(|err| {
                check_failed(format!("{} answered with no JSON ({err})", source.url))
            })?;
            value
                .pointer(pointer)
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| {
                    check_failed(format!(
                        "the answer of {} names no version at {pointer}",
                        source.url
                    ))
                })?
        }
        None => String::from_utf8_lossy(body)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    };
    let version = raw.trim();
    let version = version.strip_prefix(source.prefix).unwrap_or(version);
    if version_name_ok(version) && version.starts_with(|c: char| c.is_ascii_digit()) {
        Ok(version.to_owned())
    } else {
        Err(check_failed(format!(
            "the answer of {} is no version: {:?}",
            source.url,
            raw.chars().take(64).collect::<String>()
        )))
    }
}

/// Whether `latest` is newer than `installed`: part by part along `.`, `-`,
/// `_` and `+`, numbers as numbers. A different version that is not
/// recognisably older counts as newer only when its parts compare higher;
/// the same version is never newer.
#[must_use]
pub fn newer(installed: &str, latest: &str) -> bool {
    if installed.is_empty() || latest.is_empty() || installed == latest {
        return false;
    }
    let parts = |name: &str| -> Vec<String> {
        name.split(['.', '-', '_', '+'])
            .map(ToOwned::to_owned)
            .collect()
    };
    let (old, new) = (parts(installed), parts(latest));
    for (a, b) in old.iter().zip(new.iter()) {
        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            // A number is a release, a word a pre-release of it.
            (Ok(_), Err(_)) => std::cmp::Ordering::Greater,
            (Err(_), Ok(_)) => std::cmp::Ordering::Less,
            (Err(_), Err(_)) => a.cmp(b),
        };
        match order {
            std::cmp::Ordering::Less => return true,
            std::cmp::Ordering::Greater => return false,
            std::cmp::Ordering::Equal => {}
        }
    }
    // `1.2` before `1.2.1`: more numeric parts are newer; a trailing word
    // is a pre-release, older than the release without it (`2.0.0-beta`
    // before `2.0.0`).
    let numeric = |part: Option<&String>| part.is_some_and(|next| next.parse::<u64>().is_ok());
    if new.len() > old.len() {
        numeric(new.get(old.len()))
    } else {
        old.len() > new.len() && !numeric(old.get(new.len()))
    }
}

/// `AGENT_022` with `why`.
#[must_use]
pub fn check_failed(why: String) -> Diagnostic {
    Diagnostic::builder(AGENT_022, Severity::Warning)
        .why(why)
        .fix(FixAction::CopyCommand(
            "humanitl agents status --check".to_owned(),
        ))
        .build()
}

/// The state of every agent, in one file under the data directory.
#[derive(Debug, Clone)]
pub struct UpdateStates {
    path: PathBuf,
}

impl UpdateStates {
    /// The file of the background service with `paths`.
    #[must_use]
    pub fn of(paths: &Paths) -> Self {
        Self::at(paths.data_dir().join(STATE_FILE))
    }

    /// The file at `path`, for tests.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every agent's state; an absent, unreadable or broken file is empty:
    /// at worst the next check comes a little earlier.
    #[must_use]
    pub fn load(&self) -> BTreeMap<String, AgentUpdateState> {
        let Ok(meta) = std::fs::symlink_metadata(&self.path) else {
            return BTreeMap::new();
        };
        if !meta.is_file() || meta.len() > STATE_CAP {
            return BTreeMap::new();
        }
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// One agent's state.
    #[must_use]
    pub fn get(&self, agent: &str) -> AgentUpdateState {
        self.load().remove(agent).unwrap_or_default()
    }

    /// Changes one agent's state and writes the file: beside it first, then
    /// renamed over it, mode `0600`.
    ///
    /// # Errors
    ///
    /// `AGENT_022` when the file cannot be written; the check itself is
    /// not lost for the answer that reports it.
    pub fn update(
        &self,
        agent: &str,
        change: impl FnOnce(&mut AgentUpdateState),
    ) -> Result<AgentUpdateState, Diagnostic> {
        let mut all = self.load();
        let entry = all.entry(agent.to_owned()).or_default();
        change(entry);
        let changed = entry.clone();
        let text = serde_json::to_vec_pretty(&all).map_err(|err| {
            check_failed(format!(
                "the state of the version checks is no JSON ({err})"
            ))
        })?;
        self.write(&text).map_err(|err| {
            check_failed(format!(
                "{} could not be written ({err})",
                self.path.display()
            ))
        })?;
        Ok(changed)
    }

    fn write(&self, text: &[u8]) -> std::io::Result<()> {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let dir = self
            .path
            .parent()
            .ok_or_else(|| std::io::Error::other("the state file has no folder"))?;
        std::fs::create_dir_all(dir)?;
        let beside = self.path.with_extension("json.new");
        let _ = std::fs::remove_file(&beside);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&beside)?;
        file.write_all(text)?;
        file.sync_all()?;
        std::fs::rename(&beside, &self.path)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    const DAY: u64 = 24 * 60 * 60;

    fn text_source() -> LatestVersion {
        LatestVersion {
            url: "https://downloads.standin.test/latest",
            pointer: None,
            prefix: "",
            evidence: "test",
        }
    }

    fn json_source() -> LatestVersion {
        LatestVersion {
            url: "https://api.standin.test/releases/latest",
            pointer: Some("/tag_name"),
            prefix: "rust-v",
            evidence: "test",
        }
    }

    #[test]
    fn off_never_asks_on_its_own_and_a_request_always_asks() {
        let never = AgentUpdateState::default();
        assert!(!should_ask(AutoUpdate::Off, false, true, &never, 10 * DAY));
        assert!(should_ask(AutoUpdate::Off, true, true, &never, 10 * DAY));
        assert!(!should_ask(AutoUpdate::Off, true, false, &never, 10 * DAY));
        assert!(should_ask(
            AutoUpdate::Notify,
            false,
            true,
            &never,
            10 * DAY
        ));
        assert!(should_ask(
            AutoUpdate::Install,
            false,
            true,
            &never,
            10 * DAY
        ));
        // Not installed: nothing to keep up to date.
        assert!(!should_ask(
            AutoUpdate::Install,
            false,
            false,
            &never,
            10 * DAY
        ));
    }

    #[test]
    fn on_its_own_at_most_once_a_day() {
        let mut state = AgentUpdateState::default();
        state.answered("2.0.0".to_owned(), 10 * DAY);
        assert!(!should_ask(
            AutoUpdate::Notify,
            false,
            true,
            &state,
            10 * DAY
        ));
        assert!(!should_ask(
            AutoUpdate::Notify,
            false,
            true,
            &state,
            11 * DAY - 1
        ));
        assert!(should_ask(
            AutoUpdate::Notify,
            false,
            true,
            &state,
            11 * DAY
        ));
        // A failed attempt counts the same: no retry every hour.
        state.failed(&check_failed("no answer".to_owned()), 20 * DAY);
        assert!(!should_ask(
            AutoUpdate::Install,
            false,
            true,
            &state,
            20 * DAY + 3600
        ));
        // A clock set back does not stop the checks for good.
        assert!(should_ask(
            AutoUpdate::Install,
            false,
            true,
            &state,
            5 * DAY
        ));
    }

    #[test]
    fn the_answer_yields_the_version_only() {
        assert_eq!(
            read_answer(&text_source(), b"2.1.3\nsomething else").unwrap(),
            "2.1.3"
        );
        assert_eq!(
            read_answer(&json_source(), br#"{"tag_name":"rust-v0.42.0","body":"x"}"#).unwrap(),
            "0.42.0"
        );
        for bad in [
            &b"<html>"[..],
            b"",
            b"../../etc",
            b"latest",
            br#"{"tag_name":"rust-v0.1"}"#,
        ] {
            assert!(read_answer(&text_source(), bad).is_err(), "{bad:?}");
        }
        let found = read_answer(&json_source(), br#"{"name":"x"}"#).unwrap_err();
        assert_eq!(found.code, AGENT_022);
        assert!(read_answer(&json_source(), b"not json").is_err());
        assert!(read_answer(&json_source(), br#"{"tag_name":"rust-v1.0 && rm"}"#).is_err());
    }

    #[test]
    fn newer_compares_part_by_part() {
        assert!(newer("1.0.0", "1.0.1"));
        assert!(newer("1.9.0", "1.10.0"));
        assert!(newer("1.2", "1.2.1"));
        assert!(newer("2.0.0-beta", "2.0.0"));
        assert!(!newer("2.0.0", "2.0.0-beta"));
        assert!(!newer("1.0.1", "1.0.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("", "1.0.0"));
        assert!(!newer("1.0.0", ""));
    }

    #[test]
    fn the_state_survives_a_restart_and_a_broken_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let states = UpdateStates::at(dir.path().join(STATE_FILE));
        assert_eq!(states.get("claude"), AgentUpdateState::default());
        states
            .update("claude", |state| state.answered("2.0.0".to_owned(), 7))
            .unwrap();
        states
            .update("pi", |state| {
                state.failed(&check_failed("no answer".to_owned()), 9);
            })
            .unwrap();
        let again = UpdateStates::at(dir.path().join(STATE_FILE));
        assert_eq!(again.get("claude").latest, "2.0.0");
        assert_eq!(again.get("claude").checked_at, 7);
        assert_eq!(
            again.get("pi").check_failure().map(|found| found.code),
            Some(AGENT_022)
        );
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(states.path()).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        std::fs::write(states.path(), b"{broken").unwrap();
        assert!(again.load().is_empty());
    }

    #[test]
    fn every_version_address_is_a_host_its_recipe_declares() {
        let mut asked = 0;
        for agent in crate::agent::depot::known_agents() {
            let Some(recipe) = agent.recipe else { continue };
            let Some(latest) = recipe.latest else {
                continue;
            };
            asked += 1;
            assert!(latest.url.starts_with("https://"), "{}", latest.url);
            let declared: Vec<&str> = recipe
                .install
                .iter()
                .flat_map(|install| install.hosts.iter())
                .chain(recipe.vendor.iter().flat_map(|vendor| vendor.hosts.iter()))
                .map(|host| host.host)
                .collect();
            assert!(
                declared.contains(&latest.host()),
                "{}: {} is no host of its recipe {declared:?}",
                agent.id,
                latest.host()
            );
        }
        // Claude Code, OpenCode, Codex and pi; the Antigravity CLI names
        // no version of its own.
        assert_eq!(asked, 4);
    }

    #[test]
    fn a_failed_update_waits_for_the_next_check() {
        let state = AgentUpdateState {
            last_update: Some(AutoUpdateRecord {
                at: 10 * DAY,
                ok: false,
                version: "2.0.0".to_owned(),
                previous: "1.0.0".to_owned(),
                code: "AGENT_011".to_owned(),
                why: "the run ended with 1".to_owned(),
            }),
            ..AgentUpdateState::default()
        };
        assert!(state.failed_recently("2.0.0", 10 * DAY + 3600));
        assert!(!state.failed_recently("2.0.1", 10 * DAY + 3600));
        assert!(!state.failed_recently("2.0.0", 11 * DAY));
    }
}
