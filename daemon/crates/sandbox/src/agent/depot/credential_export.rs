//! An agent's export of its credentials after a login, turned into its
//! credential file (GitHub #266).
//!
//! `OpenCode` 2 keeps its logins in its database and reads `auth.json` only
//! when it migrates a new one ([`super::recipe::OPENCODE_EXPORT`]). The login
//! run therefore exports the credentials after `auth login`, and the
//! background service writes them here into the `auth.json` of `OpenCode` 1,
//! the form the migration imports and the guard checks. Every session gets
//! that file in its copy and a fresh database, which imports it.
//!
//! The export holds secrets. The launcher creates it exclusively with mode
//! `0600`; here it is read once without following a link, only as a private
//! file with one link, removed before anything else happens, and never
//! quoted: every sentence here names only integrations, kinds and counts.

use std::io::{Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use serde_json::{Map, Value};

use super::recipe::{CredentialExport, ExportForm};

/// The largest export read: far above any real login, far below memory.
const EXPORT_CAP: u64 = 1024 * 1024;

/// Takes the export of a login run over: reads [`CredentialExport::file`] of
/// `copy` without following a link, removes it, converts it and writes the
/// result as `credential_file` of `copy`, mode `0600`, in place of whatever
/// the run left there. The credential file the copy started with, the
/// stored login, keeps the entries of integrations whose new credential the
/// file cannot carry ([`convert`]).
///
/// # Errors
///
/// Why the export cannot become the credential file, for `AGENT_014`; the
/// sentence never holds a secret. The export file is gone either way.
pub(crate) fn take_over(
    copy: &Path,
    export: &CredentialExport,
    credential_file: &str,
) -> Result<(), String> {
    let path = copy.join(export.file);
    let read = read_once(&path);
    // Removed before anything is judged: the secrets of the export never
    // stay in the copy, whatever follows.
    let removed = std::fs::remove_file(&path);
    let bytes = read?;
    removed.map_err(|err| format!("the login's export could not be removed ({err})"))?;
    let target = copy.join(credential_file);
    // The stored login as the copy holds it; a missing or unreadable file
    // is no stored login, and nothing is kept from it.
    let previous = read_file(&target, false).ok();
    let converted = convert(export.form, &bytes, previous.as_deref())?;
    write_private(&target, &converted)
        .map_err(|err| format!("the credential file could not be written ({err})"))
}

/// Removes the export of a login run that is not taken over, a failed run
/// above all, right away; a link is removed, never followed.
pub fn discard(copy: &Path, export: &CredentialExport) {
    let _ = std::fs::remove_file(copy.join(export.file));
}

/// Reads the export: see [`read_file`], as a private file.
fn read_once(path: &Path) -> Result<Vec<u8>, String> {
    read_file(path, true)
}

/// Reads a regular file, opened without following a link, at most
/// [`EXPORT_CAP`] bytes; with `private`, only one of mode `0600` with a
/// single link, as the launcher creates the export.
fn read_file(path: &Path, private: bool) -> Result<Vec<u8>, String> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let file = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY,
        Mode::empty(),
    )
    .map(std::fs::File::from)
    .map_err(|err| {
        if err == rustix::io::Errno::NOENT {
            "the login left no export of its credentials".to_owned()
        } else {
            format!("the login's export cannot be opened ({err})")
        }
    })?;
    let meta = file
        .metadata()
        .map_err(|err| format!("the login's export cannot be read ({err})"))?;
    if !meta.is_file() {
        return Err("the login's export is not a regular file".to_owned());
    }
    if private && (meta.permissions().mode() & 0o777 != 0o600 || meta.nlink() != 1) {
        return Err(
            "the login's export is not a private file of its own (mode 0600, one link), so it \
             was not read"
                .to_owned(),
        );
    }
    let mut bytes = Vec::new();
    file.take(EXPORT_CAP + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("the login's export cannot be read ({err})"))?;
    if bytes.len() as u64 > EXPORT_CAP {
        return Err(format!(
            "the login's export is larger than {EXPORT_CAP} bytes"
        ));
    }
    Ok(bytes)
}

/// Writes `bytes` to `path` as a new file of mode `0600`, after removing
/// what was there; a link at `path` is removed, never followed.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Converts an export of `form` into the credential file.
///
/// # Errors
///
/// Why it cannot be converted, without a secret.
pub(crate) fn convert(
    form: ExportForm,
    export: &[u8],
    previous: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    match form {
        ExportForm::OpenCodeCredentials {
            oauth_methods,
            oauth_default,
        } => {
            let method = |integration: &str| {
                oauth_methods
                    .iter()
                    .find(|(id, _)| *id == integration)
                    .map_or(oauth_default, |(_, method)| *method)
            };
            credential_entries(export, previous, &method)
        }
    }
}

/// `opencode auth export` of `OpenCode` 2 into the `auth.json` of `OpenCode`
/// 1, the inverse of the migration `20260805200742_import_legacy_credentials`
/// at tag `v2.6.4`:
///
/// - one entry per integration: its only credential, or else the one that
///   is `active`; several credentials without exactly one active one cannot
///   be told apart and are refused;
/// - `key` becomes `{"type":"api","key":…}`, its `metadata` kept when every
///   value is a string (the migration's `Record<String, String>`);
/// - `oauth` becomes `{"type":"oauth","refresh","access","expires"}` with
///   `accountId` and `enterpriseUrl` from `metadata.accountID` and
///   `metadata.enterpriseUrl`, when its `methodID` is the one the migration
///   gives that integration back and `metadata` holds nothing else;
/// - `external` names a credential managed outside `OpenCode` and has no
///   form in `auth.json`, like any other entry the migration could not
///   bring back unchanged.
///
/// An integration whose credential cannot be brought back keeps its entry
/// of `previous`, the stored `auth.json`, unchanged: the migration imported
/// it from there, and a login for another provider must not fail on it.
/// Without such an entry the export is refused, naming the integration. An
/// export without any credential is refused as well: the login stored none,
/// and an empty file would replace a stored login with nothing.
fn credential_entries(
    export: &[u8],
    previous: Option<&[u8]>,
    oauth_method: &dyn Fn(&str) -> &'static str,
) -> Result<Vec<u8>, String> {
    let previous: Map<String, Value> = previous
        .and_then(|bytes| serde_json::from_slice(bytes).ok())
        .unwrap_or_default();
    let entries: Vec<Value> = serde_json::from_slice(export)
        .map_err(|_| "the login's export is not a JSON array of credentials".to_owned())?;
    if entries.is_empty() {
        return Err("the login stored no credential in OpenCode".to_owned());
    }
    let mut by_integration: std::collections::BTreeMap<String, Vec<&Map<String, Value>>> =
        std::collections::BTreeMap::new();
    for entry in &entries {
        let object = entry
            .as_object()
            .ok_or_else(|| "an entry of the login's export is no object".to_owned())?;
        let integration = object
            .get("integrationID")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "an entry of the login's export names no integration".to_owned())?;
        if integration.ends_with('/') {
            return Err(format!(
                "the login's export names the integration {integration} with a trailing /, \
                 which OpenCode strips when it imports the credential file, so the entry would \
                 not come back under its own name; nothing was stored"
            ));
        }
        by_integration
            .entry(integration.to_owned())
            .or_default()
            .push(object);
    }
    let mut auth = Map::new();
    for (integration, credentials) in &by_integration {
        let entry = match integration_entry(integration, credentials, oauth_method) {
            Ok(entry) => entry,
            // The stored entry stays as it is: the migration imported it
            // from there, so the export holds nothing newer the file could
            // carry.
            Err(_) if previous.contains_key(integration) => previous[integration].clone(),
            Err(why) => return Err(why),
        };
        auth.insert(integration.clone(), entry);
    }
    let mut bytes = serde_json::to_vec_pretty(&Value::Object(auth))
        .map_err(|err| format!("the credential file cannot be written as JSON ({err})"))?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// The `auth.json` entry of one integration from its credentials in the
/// export.
fn integration_entry(
    integration: &str,
    credentials: &[&Map<String, Value>],
    oauth_method: &dyn Fn(&str) -> &'static str,
) -> Result<Value, String> {
    let chosen = match credentials {
        [only] => *only,
        several => {
            let active: Vec<_> = several
                .iter()
                .filter(|entry| entry.get("active") == Some(&Value::Bool(true)))
                .collect();
            match active.as_slice() {
                [one] => **one,
                _ => {
                    return Err(format!(
                        "OpenCode holds {} credentials for {integration} and {} of them active, \
                         so the one to keep is unclear; nothing was stored",
                        several.len(),
                        active.len()
                    ));
                }
            }
        }
    };
    let value = chosen
        .get("value")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("the credential for {integration} carries no value"))?;
    legacy_entry(integration, value, oauth_method)
}

/// One credential value of `OpenCode` 2 as an `auth.json` entry.
fn legacy_entry(
    integration: &str,
    value: &Map<String, Value>,
    oauth_method: &dyn Fn(&str) -> &'static str,
) -> Result<Value, String> {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_owned()))
            .ok_or_else(|| format!("the {kind} credential for {integration} has no {key}"))
    };
    let unmappable = |what: &str| {
        Err(format!(
            "the {kind} credential for {integration} {what}, which the credential file of \
             OpenCode cannot carry; Humanitl would lose it, so nothing was stored"
        ))
    };
    let metadata = match value.get("metadata") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return unmappable("has metadata that is no object"),
    };
    let mut entry = Map::new();
    match kind {
        "key" => {
            entry.insert("type".to_owned(), Value::String("api".to_owned()));
            entry.insert("key".to_owned(), text("key")?);
            if !metadata.is_empty() {
                if !metadata.values().all(Value::is_string) {
                    return unmappable("has metadata that is not text");
                }
                entry.insert("metadata".to_owned(), Value::Object(metadata));
            }
        }
        "oauth" => {
            let method = value.get("methodID").and_then(Value::as_str);
            if method != Some(oauth_method(integration)) {
                return unmappable("uses a sign-in method of its own");
            }
            entry.insert("type".to_owned(), Value::String("oauth".to_owned()));
            entry.insert("refresh".to_owned(), text("refresh")?);
            entry.insert("access".to_owned(), text("access")?);
            let expires = value
                .get("expires")
                .filter(|expires| expires.as_u64().is_some())
                .cloned()
                .ok_or_else(|| format!("the oauth credential for {integration} has no expires"))?;
            entry.insert("expires".to_owned(), expires);
            for (from, to) in [
                ("accountID", "accountId"),
                ("enterpriseUrl", "enterpriseUrl"),
            ] {
                match metadata.get(from) {
                    None => {}
                    Some(Value::String(text)) => {
                        entry.insert(to.to_owned(), Value::String(text.clone()));
                    }
                    Some(_) => return unmappable("has metadata that is not text"),
                }
            }
            if metadata
                .keys()
                .any(|key| key != "accountID" && key != "enterpriseUrl")
            {
                return unmappable("has metadata beyond its account");
            }
        }
        "external" => return unmappable("is managed outside OpenCode"),
        _ => {
            return Err(format!(
                "the credential for {integration} is of a kind Humanitl does not know"
            ));
        }
    }
    Ok(Value::Object(entry))
}

#[cfg(test)]
mod tests;
