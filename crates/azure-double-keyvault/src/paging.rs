//! Pagination for the secrets and deleted-secrets listing operations: `maxresults` bounds,
//! `continuation` offsets and the `nextLink` the published REST spec's examples carry.

use std::num::NonZeroUsize;

use azure_double_provider::{Call, Response, http::StatusCode, paging};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};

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
    let max = raw_max.map_or(NonZeroUsize::new(25), |raw| {
        raw.parse::<NonZeroUsize>()
            .ok()
            .filter(|max| max.get() <= 25)
    });
    let Some(max) = max else {
        return vault.response(
            StatusCode::BAD_REQUEST,
            &json!({"error":{"code":"BadParameter","message":"The value for parameter maxresults is invalid. It must be between 1 and 25."}}),
        );
    };
    let total = items.len();
    // Key Vault answers an offset past the end with an empty last page.
    let bounds = paging::page(total, offset.min(total), max)
        .expect("an offset no larger than the count has a page");
    let page = items
        .into_iter()
        .skip(bounds.start)
        .take(bounds.end - bounds.start)
        .collect::<Vec<_>>();
    let mut body = json!({"value": page, "nextLink": null});
    if let Some(next) = bounds.next {
        let page_size = query(call, "maxresults")
            .map_or_else(String::new, |size| format!("&maxresults={size}"));
        body["nextLink"] = Value::String(format!(
            "{}{}?api-version={}{page_size}&continuation={next}",
            vault.origin(call),
            call.request.uri().path().trim_start_matches('/'),
            query(call, "api-version").unwrap_or_default()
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
        .flat_map(|(_, entry)| {
            let SecretState::Live(secret) = &*entry.value else {
                return Vec::new();
            };
            if versions && name != Some(secret.name.as_str()) {
                return Vec::new();
            }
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
