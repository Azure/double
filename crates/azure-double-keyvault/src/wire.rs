//! The form of an answer on the wire: the order of a JSON object's members and the headers every
//! answer carries, as Azure's recorded answers have them.

use std::net::IpAddr;

use azure_double_ambient::Space;
use azure_double_provider::http::HeaderValue;
use azure_double_provider::http::header::{
    CACHE_CONTROL, EXPIRES, PRAGMA, STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS,
};
use azure_double_provider::{Call, Peer, Response};
use serde_json::Value;

/// The members Azure writes in a fixed order, in that order. A deleted secret's own members come
/// before the secret's, a deleted key's before the key's, a list's `value` before its `nextLink`,
/// and an error's `code` before its `message`. The order of a key's members is the one in the
/// recorded `KeyClientLiveTests` and `CryptographyClientLiveTests` exchanges of
/// `Azure.Security.KeyVault.Keys` (Azure/azure-sdk-assets at commit
/// `cc9d54ed836f9129df63e6c73f02aedac8c20d61`). A member with another name follows these, in name
/// order.
const ORDER: [&str; 31] = [
    "recoveryId",
    "deletedDate",
    "scheduledPurgeDate",
    "key",
    "kid",
    "value",
    "contentType",
    "id",
    "attributes",
    "tags",
    "nextLink",
    "kty",
    "key_ops",
    "n",
    "e",
    "crv",
    "x",
    "y",
    "enabled",
    "key_size",
    "nbf",
    "exp",
    "created",
    "updated",
    "recoveryLevel",
    "recoverableDays",
    "exportable",
    "hsmPlatform",
    "code",
    "message",
    "innererror",
];

/// The JSON text of `body`, with each object's members in Azure's order. The members of `tags`
/// are a caller's own names, so they stay in name order.
pub(crate) fn text(body: &Value) -> String {
    let mut text = String::new();
    write(body, true, &mut text);
    text
}

fn write(value: &Value, ordered: bool, text: &mut String) {
    match value {
        Value::Object(members) => {
            let mut members = members.iter().collect::<Vec<_>>();
            if ordered {
                members.sort_by_key(|(name, _)| {
                    ORDER
                        .iter()
                        .position(|known| known == name)
                        .unwrap_or(ORDER.len())
                });
            }
            text.push('{');
            for (position, (name, member)) in members.into_iter().enumerate() {
                if position > 0 {
                    text.push(',');
                }
                text.push_str(&Value::from(name.as_str()).to_string());
                text.push(':');
                write(member, ordered && name != "tags", text);
            }
            text.push('}');
        }
        Value::Array(items) => {
            text.push('[');
            for (position, item) in items.iter().enumerate() {
                if position > 0 {
                    text.push(',');
                }
                write(item, ordered, text);
            }
            text.push(']');
        }
        scalar => text.push_str(&scalar.to_string()),
    }
}

/// The region a vault answers from when it has no location of its own, which only a vault created
/// through the Resource Manager has.
const REGION: &str = "eastus";

/// A version of the Key Vault service that Azure's answers named. The recording holds only that an
/// answer has a version, because Azure changes it.
const SERVICE_VERSION: &str = "1.9.4024.1";

/// Names the grant that allowed a request in its answer, as Azure names the role assignment that
/// did, in 32 hexadecimal digits. `grant` is the object ID the vault's grant names.
pub(crate) fn allowed_by(grant: Option<&str>, response: &mut Response) {
    let identifier = grant
        .map(|grant| grant.replace('-', "").to_ascii_lowercase())
        .and_then(|identifier| HeaderValue::from_str(&identifier).ok());
    if let Some(identifier) = identifier {
        response
            .headers_mut()
            .insert("x-ms-keyvault-rbac-assignment-id", identifier);
    }
}

/// Describes the caller's network address as Azure does. Azure's recorded answers show the IPv4
/// form only, so an IPv6 address has no description.
fn network(address: IpAddr) -> Option<HeaderValue> {
    let IpAddr::V4(address) = address.to_canonical() else {
        return None;
    };
    let text = format!("conn_type=Ipv4;addr={address};act_addr_fam=InterNetwork;");
    HeaderValue::from_str(&text).ok()
}

/// Adds the headers every Key Vault answer carries: the ones that keep an answer out of caches,
/// the vault's region from `settings` in lowercase without spaces, the service's version, the
/// caller's IPv4 address as `space` has it when the server names the connection, and the client's
/// request identifier when the request has one. Azure sends it back whether or not the request
/// asks with `x-ms-return-client-request-id`.
pub(crate) fn headers(call: &Call<'_>, space: &Space, settings: &Value, response: &mut Response) {
    let region = settings["location"]
        .as_str()
        .map(|region| region.replace(' ', "").to_ascii_lowercase())
        .and_then(|region| HeaderValue::from_str(&region).ok())
        .unwrap_or(HeaderValue::from_static(REGION));
    let network = call
        .request
        .extensions()
        .get::<Peer>()
        .and_then(|peer| network(space.network_address(peer.0.ip(), None)));
    let identifier = call.request.headers().get("x-ms-client-request-id");
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(EXPIRES, HeaderValue::from_static("-1"));
    headers.insert(
        STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000;includeSubDomains"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Some(identifier) = identifier {
        headers.insert("x-ms-client-request-id", identifier.clone());
    }
    headers.insert("x-ms-keyvault-region", region);
    headers.insert(
        "x-ms-keyvault-service-version",
        HeaderValue::from_static(SERVICE_VERSION),
    );
    if let Some(network) = network {
        headers.insert("x-ms-keyvault-network-info", network);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::text;

    #[test]
    fn members_are_written_in_azures_order() {
        let secret = json!({
            "attributes": {"created": 1, "enabled": true, "exp": 3, "nbf": 2, "recoverableDays": 90, "recoveryLevel": "Recoverable", "updated": 1},
            "contentType": "text/plain",
            "deletedDate": 4,
            "id": "i",
            "recoveryId": "r",
            "scheduledPurgeDate": 5,
            "tags": {"value": "b", "id": "a"},
            "value": "v",
        });
        assert_eq!(
            text(&secret),
            r#"{"recoveryId":"r","deletedDate":4,"scheduledPurgeDate":5,"value":"v","contentType":"text/plain","id":"i","attributes":{"enabled":true,"nbf":2,"exp":3,"created":1,"updated":1,"recoveryLevel":"Recoverable","recoverableDays":90},"tags":{"id":"a","value":"b"}}"#
        );
    }

    #[test]
    fn a_list_and_an_error_are_written_in_azures_order() {
        assert_eq!(
            text(&json!({"nextLink": null, "value": [{"id": "i", "attributes": {}}]})),
            r#"{"value":[{"id":"i","attributes":{}}],"nextLink":null}"#
        );
        assert_eq!(
            text(
                &json!({"error": {"innererror": {"code": "c"}, "message": "m", "code": "c", "other": 1}})
            ),
            r#"{"error":{"code":"c","message":"m","innererror":{"code":"c"},"other":1}}"#
        );
    }
}
