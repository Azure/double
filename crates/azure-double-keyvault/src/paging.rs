//! Pagination for the operations that list secrets, deleted secrets and keys: `maxresults` bounds,
//! `continuation` offsets and the `nextLink` the published REST spec's examples carry.

use azure_double_provider::{Call, Response, http::StatusCode};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};

use crate::certificates::managed;
use crate::{KeyVault, SecretState};

/// The value of the query parameter `name`, percent-decoded. The parameter's name is decoded before
/// it's compared and its value is decoded once, as RFC 3986, section 6.2.2.2, makes `%2D` and `-`
/// equivalent, so `api%2Dversion=7%2E5` is `api-version=7.5`.
pub(crate) fn query(call: &Call<'_>, name: &str) -> Option<String> {
    let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
    call.request.uri().query().and_then(|query| {
        query.split('&').find_map(|part| {
            let (key, value) = part.split_once('=')?;
            (decode(key) == name).then(|| decode(value))
        })
    })
}

/// Pages `items` by the request's `continuation` offset and `maxresults` count (clamped to the
/// REST spec's bound of 1 to 25, rejected with `BadParameter` outside that range), and names the
/// next page in `nextLink`, which is `null` on the last page.
pub(crate) fn page(vault: &KeyVault, call: &Call<'_>, items: Vec<Value>) -> Response {
    let offset = query(call, "continuation")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let raw_max = query(call, "maxresults");
    if let Some(raw_max) = &raw_max {
        let in_range = raw_max
            .parse::<usize>()
            .is_ok_and(|value| (1..=25).contains(&value));
        if !in_range {
            return vault.response(
                StatusCode::BAD_REQUEST,
                &json!({"error":{"code":"BadParameter","message":"The value for parameter maxresults is invalid. It must be between 1 and 25."}}),
            );
        }
    }
    let max = raw_max
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(25);
    let total = items.len();
    let page = items.into_iter().skip(offset).take(max).collect::<Vec<_>>();
    let has_next = offset.saturating_add(page.len()) < total;
    let mut body = json!({"value": page, "nextLink": null});
    if has_next {
        let page_size = query(call, "maxresults")
            .map_or_else(String::new, |size| format!("&maxresults={size}"));
        body["nextLink"] = Value::String(format!(
            "{}{}?api-version={}{page_size}&continuation={}",
            vault.origin(call),
            call.request.uri().path().trim_start_matches('/'),
            query(call, "api-version").unwrap_or_default(),
            offset + max
        ));
    }
    vault.response(StatusCode::OK, &body)
}

/// Lists secrets (unversioned, latest version only) or one secret's versions (versioned), as
/// `ListSecrets` and `ListSecretVersions` respectively.
pub(crate) fn list(
    vault: &KeyVault,
    call: &Call<'_>,
    configuration: &Value,
    versions: bool,
    name: Option<&str>,
) -> Response {
    let items = vault
        .secrets
        .snapshot()
        .iter()
        .flat_map(|(stored, entry)| {
            if versions && !name.is_some_and(|name| stored.eq_ignore_ascii_case(name)) {
                return Vec::new();
            }
            let certificate;
            let secret = match &*entry.value {
                SecretState::Live(secret) => secret,
                SecretState::Deleted(_) => return Vec::new(),
                SecretState::Certificate => {
                    certificate = managed::secret(vault, stored, false);
                    match &certificate {
                        Some(secret) => secret,
                        None => return Vec::new(),
                    }
                }
            };
            if versions {
                secret
                    .versions
                    .iter()
                    .map(|version| vault.item(call, configuration, secret, version, false, true))
                    .collect::<Vec<_>>()
            } else {
                secret
                    .versions
                    .last()
                    .map(|version| {
                        vec![vault.item(call, configuration, secret, version, false, false)]
                    })
                    .unwrap_or_default()
            }
        })
        .collect();
    page(vault, call, items)
}
