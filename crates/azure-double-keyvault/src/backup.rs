//! Backup and restore: the opaque local emulator backup format, and decoding it back into
//! secret state. Azure backup interoperability is not implemented; only backups this provider
//! produced decode successfully.

use std::collections::BTreeMap;

use azure_double_provider::{Call, Response, http::StatusCode};
use azure_double_state::Precondition;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use crate::certificates::managed;
use crate::{KeyVault, Secret, SecretState, SecretVersion};

pub(crate) fn backup(vault: &KeyVault, name: &str) -> Response {
    let Some(secret) = vault.secret(name) else {
        return vault.response(
            StatusCode::NOT_FOUND,
            &json!({"error":{"code":"SecretNotFound","message":format!("BackupSecret: secret '{name}' was not found.")}}),
        );
    };
    if secret.managed {
        return managed::refused(vault, "secret", name, "backup");
    }
    let versions = secret
        .versions
        .iter()
        .map(|version| {
            json!({
                "version": version.version,
                "value": version.value,
                "content_type": version.content_type,
                "enabled": version.enabled,
                "not_before": version.not_before,
                "expires": version.expires,
                "created": version.created,
                "updated": version.updated,
                "tags": version.tags
            })
        })
        .collect::<Vec<_>>();
    let bytes = json!({"name": secret.name, "versions": versions}).to_string();
    vault.response(
        StatusCode::OK,
        &json!({"value": URL_SAFE_NO_PAD.encode(bytes)}),
    )
}

pub(crate) fn restore(vault: &KeyVault, call: &Call<'_>, configuration: &Value) -> Response {
    let input = match vault.input(call, "restore-secret") {
        Ok(input) => input,
        Err(response) => return response,
    };
    let Some(encoded) = input.get("value").and_then(Value::as_str) else {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"InvalidRequest","message":"RestoreSecret requires a string backup 'value'."}}),
        );
    };
    let Ok(bytes) = URL_SAFE_NO_PAD.decode(encoded) else {
        // The code is "Malformed backup blob" (with spaces, not a conventional PascalCase
        // code), confirmed by a recorded live-service response in the Azure SDK's own test
        // assets:
        // https://github.com/Azure/azure-sdk-assets/blob/6828ad1b463f21f2da8509c00d0ec19a05eea9f9/net/sdk/keyvault/Azure.Security.KeyVault.Secrets/tests/SessionRecords/SecretClientLiveTests/RestoreMalformedBackup.json
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"Malformed backup blob","message":"Backup blob is corrupt."}}),
        );
    };
    let Some(secret) = read_backup(&bytes) else {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"Malformed backup blob","message":"Backup blob is corrupt."}}),
        );
    };
    let name = secret.name.clone();
    // A live secret with the same name is a collision, not an overwrite target: the real
    // service's `Restore-AzKeyVaultSecret` documents the analogous collision as a cmdlet
    // failure, not an overwrite
    // (https://learn.microsoft.com/en-us/powershell/module/az.keyvault/restore-azkeyvaultsecret,
    // "If the key vault already has a secret by the same name, this cmdlet fails instead of
    // overwriting the original secret"), and the live service's own restore conflict for keys
    // reports the matching collision as `Conflict`, not a silent overwrite:
    // https://learn.microsoft.com/en-us/answers/questions/1328126/key-restoration-from-backup.
    // Unlike recover() (see its doc comment in store.rs), this path IS reachable: a backup blob
    // names an arbitrary secret, which can match a live secret that was never deleted at all.
    if let Some(entry) = vault.secrets.get(&KeyVault::stored(&name)) {
        return match &*entry.value {
            SecretState::Live(_) => vault.live_secret_conflict(),
            SecretState::Deleted(_) => vault.recoverable_conflict(),
            SecretState::Certificate => managed::refused(vault, "secret", &name, "restore"),
        };
    }
    let Some(latest) = secret.versions.last() else {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"InvalidRequest","message":"RestoreSecret: the backup has no secret versions."}}),
        );
    };
    let item = vault.item(call, configuration, &secret, latest, false, true);
    if vault
        .secrets
        .put(
            &KeyVault::stored(&name),
            SecretState::Live(secret),
            Precondition::Absent,
        )
        .is_err()
    {
        return vault.live_secret_conflict();
    }
    vault.response(StatusCode::OK, &item)
}

fn read_backup(bytes: &[u8]) -> Option<Secret> {
    let document: Value = serde_json::from_slice(bytes).ok()?;
    let versions = document
        .get("versions")?
        .as_array()?
        .iter()
        .map(|item| {
            let optional_text = |name| match item.get(name).unwrap_or(&Value::Null) {
                Value::Null => Some(None),
                Value::String(value) => Some(Some(value.clone())),
                _ => None,
            };
            let optional_integer = |name| match item.get(name).unwrap_or(&Value::Null) {
                Value::Null => Some(None),
                value => Some(Some(value.as_i64()?)),
            };
            let tags = item
                .get("tags")?
                .as_object()?
                .iter()
                .map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect::<Option<BTreeMap<_, _>>>()?;
            Some(SecretVersion {
                version: item.get("version")?.as_str()?.to_owned(),
                value: item.get("value")?.as_str()?.to_owned(),
                content_type: optional_text("content_type")?,
                enabled: item.get("enabled")?.as_bool()?,
                not_before: optional_integer("not_before")?,
                expires: optional_integer("expires")?,
                created: item.get("created")?.as_i64()?,
                updated: item.get("updated")?.as_i64()?,
                tags,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Secret {
        name: document.get("name")?.as_str()?.to_owned(),
        versions,
        managed: false,
    })
}
