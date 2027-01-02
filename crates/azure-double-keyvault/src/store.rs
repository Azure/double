//! Secret and deleted-secret state operations: Set, Get, Update, Delete, Recover and Purge.
//! Each function reads or writes the vault's `secrets`/`deleted` stores directly; pagination
//! lives in [`crate::paging`] and backup/restore lives in [`crate::backup`].

use azure_double_provider::{Call, Response, http::StatusCode};
use azure_double_state::Precondition;
use serde_json::{Value, json};

use crate::certificates::managed;
use crate::{DeletedSecret, KeyVault, Secret, SecretState, SecretVersion, paging};

pub(crate) fn set(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
) -> Response {
    let input = match vault.input(call, "set-secret") {
        Ok(input) => input,
        Err(response) => return response,
    };
    if !KeyVault::valid_secret_name(name) {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"BadParameter","message":format!("'secretName' does not match expected pattern '{}'.", crate::SECRET_NAME_PATTERN)}}),
        );
    }
    let Some(value) = input.get("value").and_then(Value::as_str) else {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"InvalidRequest","message":"SetSecret requires a string 'value'."}}),
        );
    };
    // Reads the current entry and writes with the precondition that it hasn't changed since,
    // retrying against the newer state on conflict. Without this, two concurrent Set calls that
    // both read the same snapshot would race: the later unconditional write would silently
    // discard the version the other call just appended, rather than losing only the response.
    loop {
        let entry = vault.secrets.get(&KeyVault::stored(name));
        let mut secret = match entry.as_ref().map(|entry| &*entry.value) {
            Some(SecretState::Live(secret)) => secret.clone(),
            Some(SecretState::Deleted(_)) => return vault.recoverable_conflict(),
            Some(SecretState::Certificate) => {
                return managed::refused(vault, "secret", name, "set");
            }
            None => Secret {
                name: name.to_owned(),
                versions: Vec::new(),
                managed: false,
            },
        };
        let precondition = entry.as_ref().map_or(Precondition::Absent, |entry| {
            Precondition::Matches(entry.version)
        });
        let version = vault.version_identifier();
        let attributes = input.get("attributes");
        let now = vault.now();
        secret.versions.push(SecretVersion {
            version,
            value: value.to_owned(),
            content_type: input
                .get("contentType")
                .and_then(Value::as_str)
                .map(str::to_owned),
            enabled: attributes
                .and_then(|v| v.get("enabled"))
                .and_then(Value::as_bool)
                .unwrap_or(true),
            not_before: attributes
                .and_then(|v| v.get("nbf"))
                .and_then(Value::as_i64),
            expires: attributes
                .and_then(|v| v.get("exp"))
                .and_then(Value::as_i64),
            created: now,
            updated: now,
            tags: KeyVault::tags(input.get("tags")),
        });
        if vault
            .secrets
            .put(
                &KeyVault::stored(name),
                SecretState::Live(secret.clone()),
                precondition,
            )
            .is_err()
        {
            continue;
        }
        let latest = secret.versions.last().expect("set creates a version");
        return vault.response(
            StatusCode::OK,
            &vault.item(call, configuration, &secret, latest, true, true),
        );
    }
}

fn find<'a>(secret: &'a Secret, version: Option<&str>) -> Option<&'a SecretVersion> {
    match version {
        Some(version) => secret
            .versions
            .iter()
            .find(|item| item.version.eq_ignore_ascii_case(version)),
        None => secret.versions.last(),
    }
}

/// Answers that the vault has no secret with `identifier`, a name or a name and a version, in the
/// words Azure answers a read and a purge of such a secret in.
fn missing(vault: &KeyVault, identifier: &str) -> Response {
    vault.response(
        StatusCode::NOT_FOUND,
        &json!({"error":{"code":"SecretNotFound","message":format!("A secret with (name/id) {identifier} was not found in this key vault. If you recently deleted this secret you may be able to recover it using the correct recovery command. For help resolving this issue, please see https://go.microsoft.com/fwlink/?linkid=2125182")}}),
    )
}

pub(crate) fn get(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
    version: Option<&str>,
) -> Response {
    let identifier = version.map_or_else(|| name.to_owned(), |version| format!("{name}/{version}"));
    let Some(secret) = vault.secret(name) else {
        return missing(vault, &identifier);
    };
    let Some(version) = find(&secret, version) else {
        return missing(vault, &identifier);
    };
    if !version.enabled {
        return vault.response(
            StatusCode::FORBIDDEN,
            &json!({"error":{"code":"Forbidden","message":"Operation get is not allowed on a disabled secret.","innererror":{"code":"SecretDisabled"}}}),
        );
    }
    vault.response(
        StatusCode::OK,
        &vault.item(call, configuration, &secret, version, true, true),
    )
}

/// Updates `version` of the secret `name`, or its latest version when `version` is `None`.
///
/// Update Secret omits `value` from the response, as the published spec example's `200` body
/// does (`id`, `contentType`, `attributes` and `tags`, no `value`):
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/UpdateSecret-example.json>
pub(crate) fn update(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
    version: Option<&str>,
) -> Response {
    let input = match vault.input(call, "update-secret") {
        Ok(input) => input,
        Err(response) => return response,
    };
    // Reads the current entry and writes with the precondition that it hasn't changed since,
    // retrying on conflict. Without this, a concurrent Set or Update that lands between this
    // read and the unconditional write would have its own version silently discarded by this
    // write, which replaces the whole secret including every other version's state.
    loop {
        let Some(entry) = vault.secrets.get(&KeyVault::stored(name)) else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("UpdateSecret: secret '{name}' was not found.")}}),
            );
        };
        if matches!(&*entry.value, SecretState::Certificate) {
            return managed::refused(vault, "secret", name, "update");
        }
        let SecretState::Live(mut secret) = (*entry.value).clone() else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("UpdateSecret: live secret '{name}' was not found.")}}),
            );
        };
        let version = version
            .map(str::to_owned)
            .or_else(|| secret.versions.last().map(|v| v.version.clone()));
        let Some(version) = version else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("UpdateSecret: secret '{name}' has no versions.")}}),
            );
        };
        let Some(item) = secret
            .versions
            .iter_mut()
            .find(|item| item.version.eq_ignore_ascii_case(&version))
        else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("UpdateSecret: version '{version}' of secret '{name}' was not found.")}}),
            );
        };
        if let Some(tags) = input.get("tags") {
            item.tags = KeyVault::tags(Some(tags));
        }
        if let Some(content_type) = input.get("contentType").and_then(Value::as_str) {
            item.content_type = Some(content_type.to_owned());
        }
        if let Some(enabled) = input
            .get("attributes")
            .and_then(|v| v.get("enabled"))
            .and_then(Value::as_bool)
        {
            item.enabled = enabled;
        }
        if let Some(not_before) = input["attributes"]["nbf"].as_i64() {
            item.not_before = Some(not_before);
        }
        if let Some(expires) = input["attributes"]["exp"].as_i64() {
            item.expires = Some(expires);
        }
        item.updated = vault.now();
        let result = item.clone();
        if vault
            .secrets
            .put(
                &KeyVault::stored(name),
                SecretState::Live(secret.clone()),
                Precondition::Matches(entry.version),
            )
            .is_err()
        {
            continue;
        }
        return vault.response(
            StatusCode::OK,
            &vault.item(call, configuration, &secret, &result, false, true),
        );
    }
}

/// Replaces the live state with deleted state in one compare-and-swap. A concurrent write
/// invalidates the version and retries; there is no intermediate cross-store transition.
pub(crate) fn delete(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
) -> Response {
    loop {
        let Some(entry) = vault.secrets.get(&KeyVault::stored(name)) else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("DeleteSecret: live secret '{name}' was not found.")}}),
            );
        };
        if matches!(&*entry.value, SecretState::Certificate) {
            return managed::refused(vault, "secret", name, "delete");
        }
        let SecretState::Live(secret) = (*entry.value).clone() else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("DeleteSecret: live secret '{name}' was not found.")}}),
            );
        };
        let deleted = DeletedSecret {
            secret,
            deleted_date: vault.now(),
            scheduled_purge_date: vault.now() + 90 * 86_400,
        };
        if vault
            .secrets
            .put(
                &KeyVault::stored(name),
                SecretState::Deleted(deleted.clone()),
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            // DeleteSecret's own response id is versioned, matching the pinned example
            // (`.../secrets/GetDeletedSecretTest/b595353d9c39413d80626575b3b5d865`):
            // https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/DeleteSecret-example.json
            return vault.response(
                StatusCode::OK,
                &deleted_item(vault, call, configuration, &deleted, false, true),
            );
        }
    }
}

/// `versioned` matches the published spec examples: `GetDeletedSecret` (singular) returns a
/// versioned `id`, but `GetDeletedSecrets` (the list) returns an unversioned one:
/// <https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/examples/GetDeletedSecret-example.json>
/// (`"id": ".../secrets/GetDeletedSecretTest/b595353d9c39413d80626575b3b5d865"`) versus
/// .../examples/GetDeletedSecrets-example.json
/// (`"id": ".../secrets/listdeletedsecrettest0"`, no version segment).
fn deleted_item(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    deleted: &DeletedSecret,
    include_value: bool,
    versioned: bool,
) -> Value {
    let version = deleted
        .secret
        .versions
        .last()
        .expect("a secret has a version");
    let mut item = vault
        .item(
            call,
            configuration,
            &deleted.secret,
            version,
            include_value,
            versioned,
        )
        .as_object()
        .expect("an object")
        .clone();
    item.insert(
        "recoveryId".to_owned(),
        json!(format!(
            "{}deletedsecrets/{}",
            vault.origin(call),
            deleted.secret.name
        )),
    );
    item.insert("deletedDate".to_owned(), json!(deleted.deleted_date));
    item.insert(
        "scheduledPurgeDate".to_owned(),
        json!(deleted.scheduled_purge_date),
    );
    Value::Object(item)
}

pub(crate) fn deleted(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: Option<&str>,
) -> Response {
    if let Some(name) = name {
        return vault
            .secrets
            .get(&KeyVault::stored(name))
            .filter(|entry| matches!(&*entry.value, SecretState::Deleted(_)))
            .map_or_else(
                || {
                    vault.response(
                        StatusCode::NOT_FOUND,
                        &json!({"error":{"code":"SecretNotFound","message":format!("Deleted Secret not found: {name}")}}),
                    )
                },
                |entry| {
                    let SecretState::Deleted(deleted) = &*entry.value else {
                        unreachable!()
                    };
                    vault.response(
                        StatusCode::OK,
                        &deleted_item(vault, call, configuration, deleted, false, true),
                    )
                },
            );
    }
    let items = vault
        .secrets
        .snapshot()
        .iter()
        .filter_map(|(_, entry)| match &*entry.value {
            SecretState::Deleted(deleted) => Some(deleted_item(
                vault,
                call,
                configuration,
                deleted,
                false,
                false,
            )),
            SecretState::Live(_) | SecretState::Certificate => None,
        })
        .collect();
    paging::page(vault, call, items)
}

/// Recovers only the deleted state read by this attempt. A concurrent recover, purge or set
/// cannot be overwritten: losing the compare-and-swap restarts with the current state.
pub(crate) fn recover(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    name: &str,
) -> Response {
    loop {
        let Some(entry) = vault.secrets.get(&KeyVault::stored(name)) else {
            return vault.response(
                StatusCode::NOT_FOUND,
                &json!({"error":{"code":"SecretNotFound","message":format!("RecoverDeletedSecret: deleted secret '{name}' was not found.")}}),
            );
        };
        if matches!(&*entry.value, SecretState::Certificate) {
            return managed::refused(vault, "secret", name, "recover");
        }
        let SecretState::Deleted(deleted) = &*entry.value else {
            return vault.live_secret_conflict();
        };
        let secret = &deleted.secret;
        let latest = secret
            .versions
            .last()
            .expect("a deleted secret has a version");
        if vault
            .secrets
            .put(
                &KeyVault::stored(name),
                SecretState::Live(secret.clone()),
                Precondition::Matches(entry.version),
            )
            .is_err()
        {
            continue;
        }
        return vault.response(
            StatusCode::OK,
            &vault.item(call, configuration, secret, latest, false, true),
        );
    }
}

/// Purges deleted secret `name` under `configuration`, the vault settings the request was
/// authorized with, so a settings change between the authorization and the purge can't make the
/// two disagree.
pub(crate) fn purge(vault: &KeyVault, configuration: &Value, name: &str) -> Response {
    if configuration["purgeProtection"].as_bool() == Some(true) {
        return vault.response(
            StatusCode::FORBIDDEN,
            &json!({"error":{"code":"Forbidden","message":"Purge protection is enabled."}}),
        );
    }
    loop {
        let Some(entry) = vault.secrets.get(&KeyVault::stored(name)) else {
            return missing(vault, name);
        };
        match &*entry.value {
            SecretState::Deleted(_) => {}
            SecretState::Live(_) => return missing(vault, name),
            SecretState::Certificate => return managed::refused(vault, "secret", name, "purge"),
        }
        if vault
            .secrets
            .delete(
                &KeyVault::stored(name),
                Precondition::Matches(entry.version),
            )
            .is_ok()
        {
            return KeyVault::empty(StatusCode::NO_CONTENT);
        }
    }
}

#[cfg(test)]
mod tests;
