//! Tests of the takeover of a credential export (GitHub #266), with
//! neutral provider names; the recipe gives the paths.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;

/// The credential file of the recipe whose export these tests take over.
fn credential_file() -> &'static str {
    super::super::recipe::OPENCODE_RECIPE
        .credential_file
        .unwrap()
}

fn converted(export: &str) -> Result<Value, String> {
    converted_over(export, None)
}

fn converted_over(export: &str, previous: Option<&str>) -> Result<Value, String> {
    convert(
        super::super::recipe::OPENCODE_EXPORT.form,
        export.as_bytes(),
        previous.map(str::as_bytes),
    )
    .map(|bytes| serde_json::from_slice(&bytes).unwrap())
}

/// The shape measured with `OpenCode` 2.6.4: an array of entries with
/// `id`, `integrationID`, `label`, `active` and `value`.
#[test]
fn a_key_and_an_oauth_login_become_the_entries_the_migration_imports() {
    let export = r#"[
      {"id":"cred_1","integrationID":"zen","label":"API key","active":true,
       "value":{"type":"key","key":"sk-zen-0123"}},
      {"id":"cred_2","integrationID":"anthropic","label":"OAuth","active":true,
       "value":{"type":"oauth","methodID":"oauth","refresh":"r-1","access":"a-1",
                "expires":1000,"metadata":{"accountID":"acc-1"}}},
      {"id":"cred_3","integrationID":"openrouter","label":"API key","active":true,
       "value":{"type":"key","key":"sk-or","metadata":{"region":"eu"}}}
    ]"#;
    assert_eq!(
        converted(export).unwrap(),
        serde_json::json!({
            "zen": {"type": "api", "key": "sk-zen-0123"},
            "anthropic": {"type": "oauth", "refresh": "r-1", "access": "a-1",
                          "expires": 1000, "accountId": "acc-1"},
            "openrouter": {"type": "api", "key": "sk-or", "metadata": {"region": "eu"}},
        })
    );
}

/// Mutation proof: taking the first credential of an integration instead
/// of the active one turns this red (the old key comes back).
#[test]
fn of_several_credentials_the_active_one_is_kept() {
    let export = r#"[
      {"id":"cred_1","integrationID":"zen","label":"API key","active":false,
       "value":{"type":"key","key":"sk-old"}},
      {"id":"cred_2","integrationID":"zen","label":"API key","active":true,
       "value":{"type":"key","key":"sk-new"}}
    ]"#;
    assert_eq!(
        converted(export).unwrap(),
        serde_json::json!({"zen": {"type": "api", "key": "sk-new"}})
    );
}

/// Entries the migration could not bring back unchanged are refused, and
/// the sentence names the integration, never a secret.
///
/// Mutation proof: `unmappable` that keeps the entry without the part
/// it cannot carry (`Ok(Value::Object(entry))`) turns the first four
/// cases red.
#[test]
fn an_entry_auth_json_cannot_carry_is_refused_without_its_secret() {
    for (export, said) in [
        (
            r#"[{"id":"c","integrationID":"azure","label":"x","active":true,
                "value":{"type":"external","methodID":"azure-cli"}}]"#,
            "managed outside OpenCode",
        ),
        (
            r#"[{"id":"c","integrationID":"anthropic","label":"x","active":true,
                "value":{"type":"oauth","methodID":"console","refresh":"sk-secret-r",
                         "access":"sk-secret-a","expires":1}}]"#,
            "sign-in method of its own",
        ),
        (
            r#"[{"id":"c","integrationID":"anthropic","label":"x","active":true,
                "value":{"type":"oauth","methodID":"oauth","refresh":"sk-secret-r",
                         "access":"sk-secret-a","expires":1,"metadata":{"plan":"max"}}}]"#,
            "metadata beyond its account",
        ),
        (
            r#"[{"id":"c","integrationID":"openrouter","label":"x","active":true,
                "value":{"type":"key","key":"sk-secret-k","metadata":{"n":1}}}]"#,
            "metadata that is not text",
        ),
        (
            r#"[{"id":"a","integrationID":"zen","label":"x","active":true,
                "value":{"type":"key","key":"sk-secret-1"}},
               {"id":"b","integrationID":"zen","label":"x","active":true,
                "value":{"type":"key","key":"sk-secret-2"}}]"#,
            "2 of them active",
        ),
        ("[]", "stored no credential"),
        (
            r#"[{"id":"c","integrationID":"https://ai.example.invalid/","label":"x",
                "active":true,"value":{"type":"key","key":"sk-secret-k"}}]"#,
            "with a trailing /",
        ),
        ("sk-secret-plain", "not a JSON array"),
    ] {
        let why = converted(export).unwrap_err();
        assert!(why.contains(said), "{why}");
        assert!(!why.contains("sk-secret"), "{why}");
    }
}

/// The export file is gone after the takeover, whether it succeeded or
/// not, and the credential file is `0600`; a link in its place is
/// replaced, never followed.
///
/// Mutation proof: removing the export only after a successful
/// conversion turns the second `assert!(!exists)` red.
#[test]
fn the_export_is_removed_and_the_credential_file_is_private() {
    use std::os::unix::fs::PermissionsExt as _;

    let export = super::super::recipe::OPENCODE_EXPORT;
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path();
    std::fs::create_dir_all(copy.join(Path::new(export.file).parent().unwrap())).unwrap();
    let outside = dir.path().join("outside");
    std::fs::write(&outside, "untouched").unwrap();
    std::os::unix::fs::symlink(&outside, copy.join(credential_file())).unwrap();
    private(
        &copy.join(export.file),
        r#"[{"id":"c","integrationID":"zen","label":"x","active":true,
             "value":{"type":"key","key":"sk-1"}}]"#,
    );
    take_over(copy, &export, credential_file()).unwrap();
    assert!(!copy.join(export.file).exists());
    let written = copy.join(credential_file());
    let meta = std::fs::symlink_metadata(&written).unwrap();
    assert!(meta.is_file());
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "untouched");

    private(&copy.join(export.file), r#"[{"bad":true}]"#);
    assert!(take_over(copy, &export, credential_file()).is_err());
    assert!(!copy.join(export.file).exists());

    let why = take_over(copy, &export, credential_file()).unwrap_err();
    assert!(why.contains("no export"), "{why}");
}

/// A file of mode `0600`, as the launcher creates the export.
fn private(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// An export that is not the launcher's private file, readable by others
/// or with a second link, is not read, and it is removed all the same.
///
/// Mutation proof: without the check of mode and links the export with
/// mode `0644` is taken over, and the first `unwrap_err` turns red.
#[test]
fn an_export_that_is_not_private_is_not_read() {
    use std::os::unix::fs::PermissionsExt as _;

    let export = super::super::recipe::OPENCODE_EXPORT;
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path();
    std::fs::create_dir_all(copy.join(Path::new(export.file).parent().unwrap())).unwrap();
    let text = r#"[{"id":"c","integrationID":"zen","label":"x","active":true,
                     "value":{"type":"key","key":"sk-1"}}]"#;
    std::fs::write(copy.join(export.file), text).unwrap();
    std::fs::set_permissions(
        copy.join(export.file),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    let why = take_over(copy, &export, credential_file()).unwrap_err();
    assert!(why.contains("not a private file"), "{why}");
    assert!(!copy.join(export.file).exists());
    assert!(!copy.join(credential_file()).exists());

    private(&copy.join(export.file), text);
    std::fs::hard_link(copy.join(export.file), dir.path().join("second")).unwrap();
    let why = take_over(copy, &export, credential_file()).unwrap_err();
    assert!(why.contains("not a private file"), "{why}");
}

/// Reviewer candidate A, taken into #266: an entry the file cannot carry
/// for an integration the stored `auth.json` already holds keeps that
/// stored entry unchanged, and the login of another provider still
/// lands; without a stored entry it is a finding naming the integration.
///
/// Mutation proof: dropping the arm that keeps the stored entry turns
/// the first `unwrap` red; keeping an entry also without a stored one
/// (`Err(_) => continue`) turns the `unwrap_err` red.
#[test]
fn an_entry_the_file_cannot_carry_keeps_its_stored_counterpart() {
    let previous = r#"{"corp":{"type":"wellknown","key":"CORP_TOKEN","token":"sk-corp"},
                      "zen":{"type":"api","key":"sk-zen-old"}}"#;
    let export = r#"[
      {"id":"a","integrationID":"corp","label":"x","active":true,
       "value":{"type":"external","methodID":"corp-sso"}},
      {"id":"b","integrationID":"zen","label":"x","active":true,
       "value":{"type":"key","key":"sk-zen-new"}},
      {"id":"c","integrationID":"openrouter","label":"x","active":true,
       "value":{"type":"key","key":"sk-or"}}
    ]"#;
    assert_eq!(
        converted_over(export, Some(previous)).unwrap(),
        serde_json::json!({
            "corp": {"type": "wellknown", "key": "CORP_TOKEN", "token": "sk-corp"},
            "zen": {"type": "api", "key": "sk-zen-new"},
            "openrouter": {"type": "api", "key": "sk-or"},
        })
    );
    let unrelated = r#"{"zen":{"type":"api","key":"sk-zen-old"}}"#;
    let why = converted_over(export, Some(unrelated)).unwrap_err();
    assert!(why.contains("corp"), "{why}");
    assert!(why.contains("managed outside OpenCode"), "{why}");
    assert!(!why.contains("sk-"), "{why}");
}

/// The export of a failed run is removed at once; a link at its path is
/// removed, never followed.
///
/// Mutation proof: an empty `discard` turns the first assert red.
#[test]
fn discard_removes_the_export_and_never_follows_a_link() {
    let export = super::super::recipe::OPENCODE_EXPORT;
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path();
    std::fs::create_dir_all(copy.join(Path::new(export.file).parent().unwrap())).unwrap();
    private(&copy.join(export.file), "[]");
    discard(copy, &export);
    assert!(std::fs::symlink_metadata(copy.join(export.file)).is_err());
    let target = dir.path().join("target");
    std::fs::write(&target, "kept").unwrap();
    std::os::unix::fs::symlink(&target, copy.join(export.file)).unwrap();
    discard(copy, &export);
    assert!(std::fs::symlink_metadata(copy.join(export.file)).is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "kept");
}

#[test]
fn the_major_version_decides_whether_the_export_applies() {
    let export = super::super::recipe::OPENCODE_EXPORT;
    assert!(!export.applies_to("1.19.6"));
    assert!(!export.applies_to("1.0.0"));
    assert!(export.applies_to("2.6.4"));
    assert!(export.applies_to("2.6.6"));
    assert!(export.applies_to("10.0.0"));
    assert!(export.applies_to("nightly"));
    // The launcher writes where the background service reads.
    assert!(
        export
            .launcher
            .contains(&format!("$XDG_DATA_HOME/{}", export.file))
    );
}
