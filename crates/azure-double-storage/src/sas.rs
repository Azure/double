//! [Service shared access signatures](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas)
//! for a blob or a container: an address that an account key signed, which grants its permissions
//! until it expires.

use std::time::SystemTime;

use azure_double_provider::Response;
use azure_double_provider::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::blob::API_VERSIONS;
use super::wire::{self, Account, Query};

/// The query parameters of an emulated signature.
const FIELDS: [&str; 6] = ["sv", "st", "se", "sr", "sp", "sig"];

/// The fields that [override a response header](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-query-parameters-to-override-response-headers-blob-storage-and-azure-files-only),
/// in the order that they are signed, and the header that each overrides.
const OVERRIDES: [(&str, &str); 5] = [
    ("rscc", "cache-control"),
    ("rscd", "content-disposition"),
    ("rsce", "content-encoding"),
    ("rscl", "content-language"),
    ("rsct", "content-type"),
];

/// Whether the query parameter `name` overrides a response header.
pub(super) fn overrides_header(name: &str) -> bool {
    OVERRIDES.iter().any(|(field, _)| *field == name)
}

/// Every permission, in the order that
/// [`sp`](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#specify-permissions)
/// must have.
const PERMISSIONS: &str = "racwdxltmeop";

/// A signature whose form Azure Double emulates. Nothing in it is verified yet.
pub(super) struct ServiceSas<'a> {
    /// `sv`, the version by which Azure reads the other fields.
    version: &'a str,
    permissions: &'a str,
    /// `st` and `se` as the request has them, which is how they were signed.
    signed_start: &'a str,
    signed_expiry: &'a str,
    start: Option<SystemTime>,
    expiry: SystemTime,
    /// Whether `sr` names the container, and with it every blob in it, instead of one blob.
    container: bool,
    /// The values of [`OVERRIDES`] as the request has them, each empty when it has none.
    overrides: [&'a str; 5],
    signature: &'a str,
}

impl<'a> ServiceSas<'a> {
    /// The signature in `query`, whose request accepts `parameters` and `timeout` besides it.
    /// `None` when Azure Double doesn't emulate the signature: an account or user delegation
    /// signature, one with a stored access policy, another optional field, or another version, one
    /// whose response header is empty, starts or ends with a space, or has a character other than
    /// visible ASCII and spaces, and one whose fields Azure refuses in a way that no recording
    /// holds.
    pub(super) fn parse(query: &'a Query, parameters: &[&str]) -> Option<Self> {
        let modeled = query.keys().map(String::as_str).all(|name| {
            FIELDS.contains(&name)
                || overrides_header(name)
                || name == "timeout"
                || parameters.contains(&name)
        });
        let field = |name| query.get(name).map(String::as_str);
        if !modeled {
            return None;
        }
        let version = field("sv").filter(|version| API_VERSIONS.contains(version))?;
        let container = match field("sr")? {
            "b" => false,
            "c" => true,
            _ => return None,
        };
        let permissions = field("sp").filter(|permissions| !permissions.is_empty())?;
        let mut order = PERMISSIONS.chars();
        let ordered = permissions
            .chars()
            .all(|permission| order.any(|next| next == permission));
        // Permission `l` is for a container, and `t` for one blob.
        let other_level = if container { 't' } else { 'l' };
        if !ordered || permissions.contains(other_level) {
            return None;
        }
        let (start, signed_start) = match field("st") {
            Some(text) => (Some(instant(text)?), text),
            None => (None, ""),
        };
        let signed_expiry = field("se")?;
        let refused = |value: &str| {
            value.is_empty()
                || value.trim_matches(' ') != value
                || !value.bytes().all(|byte| matches!(byte, b' '..=b'~'))
        };
        if OVERRIDES
            .iter()
            .any(|(name, _)| field(name).is_some_and(refused))
        {
            return None;
        }
        Some(Self {
            version,
            permissions,
            signed_start,
            signed_expiry,
            start,
            expiry: instant(signed_expiry)?,
            container,
            overrides: OVERRIDES.map(|(name, _)| field(name).unwrap_or_default()),
            signature: field("sig")?,
        })
    }

    /// The version of the signature, which is also the version of a request that names none.
    pub(super) fn version(&self) -> &str {
        self.version
    }

    /// Checks that a key of `account` signed this for `blob` of `container`, or for the container
    /// when `blob` is empty, and that it is valid at `now`. The error is the text that Azure gives
    /// as `AuthenticationErrorDetail`. Azure checks the time before the signature.
    pub(super) fn verify(
        &self,
        account: &Account,
        container: &str,
        blob: &str,
        now: SystemTime,
    ) -> Result<(), String> {
        if blob.is_empty() && !self.container {
            return Err(
                "The specified signed resource is not allowed for the this resource level"
                    .to_owned(),
            );
        }
        let date = httpdate::fmt_http_date;
        let start = self.start.unwrap_or(now);
        if self.expiry <= start {
            return Err(format!(
                "Signed expiry time [{}] must be after signed start time [{}]",
                date(self.expiry),
                date(start)
            ));
        }
        if now < start || now >= self.expiry {
            return Err(format!(
                "Signature not valid in the specified time frame: Start [{}] - Expiry [{}] - Current [{}]",
                date(start),
                date(self.expiry),
                date(now)
            ));
        }
        let text = self.string_to_sign(account.name(), container, blob);
        let signed = STANDARD
            .decode(self.signature)
            .is_ok_and(|signature| account.signed(&text, &signature));
        if signed {
            Ok(())
        } else {
            Err(format!(
                "Signature did not match. String to sign used was {text}"
            ))
        }
    }

    /// The [string to sign](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#version-2020-12-06-and-later),
    /// where each field that [`parse`](Self::parse) refuses is empty.
    fn string_to_sign(&self, account: &str, container: &str, blob: &str) -> String {
        let (kind, blob) = if self.container {
            ("c", String::new())
        } else {
            ("b", format!("/{blob}"))
        };
        let Self {
            version,
            permissions,
            signed_start,
            signed_expiry,
            overrides,
            ..
        } = self;
        let overrides = overrides.join("\n");
        // The policy, the addresses, and the protocols come before the version. The snapshot, the
        // encryption scope, and the five response headers come after the kind.
        format!(
            "{permissions}\n{signed_start}\n{signed_expiry}\n/blob/{account}/{container}{blob}\n\n\n\n{version}\n{kind}\n\n\n{overrides}"
        )
    }

    /// Refuses `action` unless [the permissions](https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#permissions-for-a-directory-container-or-blob)
    /// grant it. No service signature creates or deletes a container. Permission `c` writes blocks
    /// only [from version 2026-04-06](https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06).
    pub(super) fn permit(&self, action: &str) -> Result<(), Response> {
        let granting: &[char] = match action {
            "download" | "properties" => &['r'],
            "stage-block" | "commit-block-list" if self.version < "2026-04-06" => &['w'],
            "upload" | "stage-block" | "commit-block-list" => &['c', 'w'],
            "delete-blob" => &['d'],
            "list-blobs" => &['l'],
            _ => {
                return Err(wire::error(
                    StatusCode::FORBIDDEN,
                    "AuthorizationFailure",
                    "This request is not authorized to perform this operation.",
                ));
            }
        };
        if self.permissions.contains(granting) {
            Ok(())
        } else {
            Err(wire::error(
                StatusCode::FORBIDDEN,
                "AuthorizationPermissionMismatch",
                "This request is not authorized to perform this operation using this permission.",
            ))
        }
    }

    /// Replaces the headers of `response`, the answer to a read of a blob, that the signature
    /// overrides.
    pub(super) fn override_headers(&self, response: &mut Response) {
        for ((_, header), value) in OVERRIDES.iter().zip(self.overrides) {
            if !value.is_empty() {
                wire::set_header(response, header, value);
            }
        }
    }

    /// Whether a write may replace a blob. Permission `c` alone writes only a new one.
    pub(super) fn overwrites(&self) -> bool {
        self.permissions.contains('w')
    }
}

/// The time in the form `YYYY-MM-DDThh:mm:ssZ`, which the released clients write. The parser accepts
/// more forms, so the text must first match this one. The parser reads a leap second as a fraction
/// of the second before it. A time before 1970 has no HTTP date for a refusal to quote.
fn instant(text: &str) -> Option<SystemTime> {
    const FORM: &[u8] = b"0000-00-00T00:00:00Z";
    let matches = text.len() == FORM.len()
        && text.bytes().zip(FORM).all(|(byte, form)| match form {
            b'0' => byte.is_ascii_digit(),
            _ => byte == *form,
        });
    if !matches {
        return None;
    }
    let time = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    (time.nanosecond() == 0 && time >= OffsetDateTime::UNIX_EPOCH).then(|| time.into())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::instant;

    #[test]
    fn a_time_has_one_form() {
        for (text, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2026-01-02T03:04:05Z", 1_767_323_045),
            ("9999-12-31T23:59:59Z", 253_402_300_799),
        ] {
            assert_eq!(
                instant(text),
                Some(UNIX_EPOCH + Duration::from_secs(seconds)),
                "{text}"
            );
        }
        for text in [
            "",
            "2026-01-02",
            "2026-01-02T03:04Z",
            "2026-01-02T03:04:05",
            "2026-01-02T03:04:05z",
            "2026-01-02t03:04:05Z",
            "2026-01-02 03:04:05Z",
            "2026-01-02_03:04:05Z",
            "2026-01-02T03:04:05.5Z",
            "2026-01-02T03:04:05+00:00",
            "2026-01-02T03:04:05-00:00",
            "2026-01-02T03:04:05+01:00",
            "9999-12-31T23:59:59-01:00",
            "2026-06-30T23:59:60Z",
            "2026-02-30T03:04:05Z",
            "2026-01-02T24:00:00Z",
            "+026-01-02T03:04:05Z",
            "\u{0662}26-01-02T03:04:05Z",
            "0000-01-01T00:00:00Z",
            "1969-12-31T23:59:59Z",
        ] {
            assert_eq!(instant(text), None, "{text}");
        }
    }
}
