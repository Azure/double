//! Registered certificate proof of possession for the PS256 and RS256 assertions clients send.

use super::{
    Call, HashMap, Host, Response, SigningKey, TenantRead, URL_SAFE_NO_PAD, Value, digest,
    respond::{coded_error, error},
    timestamp, value,
};
use base64::Engine as _;
use ring::signature;

/// The error code reference's description of AADSTS7000218.
const NO_CREDENTIAL: &str =
    "The request body must contain the following parameter: 'client_assertion' or 'client_secret'.";

/// How a token request's client authentication ends.
pub(super) enum Authentication {
    /// The client proved a registered credential, or is a public client that needs none.
    Authenticated,
    /// A registered confidential client presented no credential.
    Missing,
    /// The client's secret didn't verify, or its assertion has a defect the error code reference
    /// gives no number of its own.
    Refused,
    /// No registered certificate that the assertion names verifies its signature.
    UnverifiedSignature,
    /// The assertion's `sub` differs from its `iss`.
    SubjectMismatchesIssuer,
}

impl Authentication {
    /// The response refusing the request, or `None` when the client authenticated.
    pub(super) fn refusal(&self, now: u64) -> Option<Response> {
        match self {
            Self::Authenticated => None,
            Self::Missing => Some(coded_error(
                "invalid_client",
                NO_CREDENTIAL,
                &[7_000_218],
                now,
            )),
            Self::Refused => Some(error(
                "invalid_client",
                "The client credential is invalid.",
                now,
            )),
            Self::UnverifiedSignature => Some(coded_error(
                "invalid_client",
                "Client assertion failed signature validation.",
                &[700_027],
                now,
            )),
            Self::SubjectMismatchesIssuer => Some(coded_error(
                "invalid_client",
                "Subject mismatches Issuer claim in the client assertion.",
                &[50_048],
                now,
            )),
        }
    }
}

pub(super) fn authenticate(
    tenant: &impl TenantRead,
    fields: &HashMap<String, String>,
    call: &Call<'_>,
    now: u64,
) -> Result<Authentication, String> {
    let client = value(fields, "client_id");
    let Some(app) = tenant.application_by_app_id(client) else {
        return Ok(Authentication::Refused);
    };
    if fields.contains_key("client_assertion") {
        return Ok(verify(tenant, fields, call, now));
    }
    let verified = if fields.contains_key("client_secret") {
        tenant.verify_client_secret(
            client,
            value(fields, "client_secret"),
            Some(&timestamp(now)?),
        )
    } else {
        let public = app
            .graph()
            .get("publicClient")
            .is_some_and(Value::is_object)
            && app.graph().get("web").is_none();
        if !public {
            return Ok(Authentication::Missing);
        }
        value(fields, "grant_type") != "client_credentials"
    };
    Ok(if verified {
        Authentication::Authenticated
    } else {
        Authentication::Refused
    })
}

/// Verifies a client assertion's signature, then its claims. RFC 7523 section 3 requires `exp`
/// and makes `nbf` optional; MSAL for Python 1.39.0 sends no `nbf`.
fn verify(
    tenant: &impl TenantRead,
    fields: &HashMap<String, String>,
    call: &Call<'_>,
    now: u64,
) -> Authentication {
    if value(fields, "client_assertion_type")
        != "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
    {
        return Authentication::Refused;
    }
    let assertion = value(fields, "client_assertion");
    let parts: Vec<_> = assertion.split('.').collect();
    if parts.len() != 3 {
        return Authentication::Refused;
    }
    let decode = |part| {
        URL_SAFE_NO_PAD
            .decode(part)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    };
    let (Some(header), Some(claims), Ok(signature)) = (
        decode(parts[0]),
        decode(parts[1]),
        URL_SAFE_NO_PAD.decode(parts[2]),
    ) else {
        return Authentication::Refused;
    };
    let client = value(fields, "client_id");
    let Some(origin) = call.origins.get(Host::Authority) else {
        return Authentication::Refused;
    };
    // The certificate-credentials page names the token endpoint as the audience, and MSAL.NET
    // signs the endpoint it called. A listener bound at `127.0.0.1` is also called as `localhost`,
    // so the audience may name the bound origin or the host the request names on the same port.
    let endpoint = |origin: &str| {
        format!(
            "{origin}{}/oauth2/v2.0/token",
            call.param("tenant").unwrap_or_default()
        )
    };
    let called = call
        .request
        .uri()
        .authority()
        .map(azure_double_provider::http::uri::Authority::as_str)
        .or_else(|| {
            call.request
                .headers()
                .get("host")
                .and_then(|host| host.to_str().ok())
        })
        .and_then(|authority| called_origin(origin, authority))
        .map(|called| endpoint(&called));
    let audience = |claim: &Value| {
        claim
            .as_str()
            .is_some_and(|aud| aud == endpoint(origin) || called.as_deref() == Some(aud))
    };
    // MSAL.NET signs PS256 with `x5t#S256` for Microsoft Entra authorities. For generic OpenID
    // Connect authorities, or when the key cannot sign with PSS, it signs RS256 with the SHA-1
    // `x5t` thumbprint. azure-cli 2.94.1 gives MSAL for Python 1.39.0 only the SHA-1 thumbprint of
    // its certificate, so `az login --certificate` signs RS256 with `x5t` too.
    let algorithm: &'static dyn signature::VerificationAlgorithm = match header["alg"].as_str() {
        Some("PS256") if header.get("x5t#S256").is_some() => &signature::RSA_PSS_2048_8192_SHA256,
        Some("RS256") if header.get("x5t").is_some() => &signature::RSA_PKCS1_2048_8192_SHA256,
        _ => return Authentication::Refused,
    };
    let input = format!("{}.{}", parts[0], parts[1]);
    let signed = tenant.key_credentials(client).iter().any(|credential| {
        credential.usage == "Verify"
            && identifies(&header, &credential.der)
            && public_key(&credential.der).is_some_and(|key| {
                signature::UnparsedPublicKey::new(algorithm, key)
                    .verify(input.as_bytes(), &signature)
                    .is_ok()
            })
    });
    if !signed {
        return Authentication::UnverifiedSignature;
    }
    if claims["sub"] != claims["iss"] {
        return Authentication::SubjectMismatchesIssuer;
    }
    if claims["iss"] != client
        || !audience(&claims["aud"])
        || claims["jti"].as_str().is_none_or(str::is_empty)
        || claims
            .get("nbf")
            .is_some_and(|nbf| numeric_date(nbf).is_none_or(|nbf| nbf > now))
        || numeric_date(&claims["exp"]).is_none_or(|exp| exp <= now)
    {
        return Authentication::Refused;
    }
    Authentication::Authenticated
}

/// Whether every certificate thumbprint in the assertion header names this certificate. A
/// thumbprint is base64url, which RFC 7515 section 2 writes without `=` padding, as MSAL.NET does.
/// MSAL for Python 1.39.0 keeps the padding (`_encode_thumbprint` in
/// `msal/oauth2cli/assertion.py`), so either form names the certificate.
fn identifies(header: &Value, certificate: &[u8]) -> bool {
    [
        ("x5t#S256", &digest::SHA256),
        ("x5t", &digest::SHA1_FOR_LEGACY_USE_ONLY),
    ]
    .iter()
    .all(|(name, algorithm)| {
        header.get(*name).is_none_or(|thumbprint| {
            thumbprint
                .as_str()
                .map(|written| written.trim_end_matches('='))
                == Some(
                    URL_SAFE_NO_PAD
                        .encode(digest::digest(algorithm, certificate))
                        .as_str(),
                )
        })
    })
}

/// A `NumericDate` claim in whole seconds. MSAL.NET 4.90 writes `nbf` and `exp` as strings of
/// digits, later versions write JSON integers, and MSAL for Python 1.39.0 writes the fractional
/// seconds of `time.time()`, which RFC 7519 section 2 allows. A fraction counts as the second it
/// falls in.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the floored value is checked to be in u64's range first"
)]
fn numeric_date(claim: &Value) -> Option<u64> {
    match claim {
        Value::String(text)
            if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            text.parse().ok()
        }
        Value::Number(number) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|seconds| (0.0..18_446_744_073_709_551_616.0).contains(seconds))
                .map(|seconds| seconds.floor() as u64)
        }),
        _ => None,
    }
}

fn public_key(certificate: &[u8]) -> Option<&[u8]> {
    let read = SigningKey::der_value;
    let mut certificate = certificate;
    let mut certificate = read(&mut certificate, 0x30).ok()?;
    let mut tbs = read(&mut certificate, 0x30).ok()?;
    if tbs.first() == Some(&0xa0) {
        read(&mut tbs, 0xa0).ok()?;
    }
    read(&mut tbs, 0x02).ok()?; // serialNumber
    for _ in 0..4 {
        read(&mut tbs, 0x30).ok()?; // signature, issuer, validity, subject
    }
    let mut spki = read(&mut tbs, 0x30).ok()?;
    read(&mut spki, 0x30).ok()?;
    let bits = read(&mut spki, 0x03).ok()?;
    bits.strip_prefix(&[0])
}

/// The origin a client called, `scheme://host[:port]/`, when its request names this listener under
/// another host name, such as `localhost` for a listener bound at `127.0.0.1`. `None` when the
/// request's authority names another port or isn't a host and optional port.
fn called_origin(bound: &str, authority: &str) -> Option<String> {
    let (scheme, address) = bound.split_once("://")?;
    let default = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let (_, port) = host_and_port(address.trim_end_matches('/'), default)?;
    let (host, called) = host_and_port(authority, default)?;
    if called != port {
        return None;
    }
    Some(if port == default {
        format!("{scheme}://{host}/")
    } else {
        format!("{scheme}://{host}:{port}/")
    })
}

/// Splits an RFC 9110 `Host` value into its lowercase host and its port, or the scheme's
/// `default` port when it names none.
fn host_and_port(authority: &str, default: u16) -> Option<(String, u16)> {
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (address, port) = rest.split_once(']')?;
            address.parse::<std::net::Ipv6Addr>().ok()?;
            (&authority[..address.len() + 2], port)
        }
        None => authority
            .find(':')
            .map_or((authority, ""), |colon| authority.split_at(colon)),
    };
    let port = match port {
        "" => default,
        port => {
            let digits = port.strip_prefix(':')?;
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            digits.parse().ok()?
        }
    };
    let named = host.starts_with('[')
        || (!host.is_empty()
            && host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.'));
    named.then(|| (host.to_ascii_lowercase(), port))
}

#[cfg(test)]
mod tests {
    use super::{URL_SAFE_NO_PAD, Value, called_origin, digest, identifies, numeric_date};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE};
    use serde_json::json;

    /// MSAL for Python 1.39.0 writes `x5t` and `x5t#S256` with `base64.urlsafe_b64encode`, which
    /// keeps the `=` padding (`_encode_thumbprint` in `msal/oauth2cli/assertion.py`). MSAL.NET
    /// omits it, as RFC 7515 section 2 does.
    #[test]
    fn a_thumbprint_names_its_certificate_with_or_without_padding() {
        let certificate = b"synthetic certificate";
        for (name, algorithm) in [
            ("x5t", &digest::SHA1_FOR_LEGACY_USE_ONLY),
            ("x5t#S256", &digest::SHA256),
        ] {
            let thumbprint = digest::digest(algorithm, certificate);
            let padded = URL_SAFE.encode(thumbprint);
            assert!(padded.ends_with('='), "{name} {padded}");
            for written in [padded, URL_SAFE_NO_PAD.encode(thumbprint)] {
                assert!(
                    identifies(&json!({ name: written }), certificate),
                    "{name} {written}"
                );
            }
            let other = digest::digest(algorithm, b"another certificate");
            for written in [URL_SAFE.encode(other), URL_SAFE_NO_PAD.encode(other)] {
                assert!(
                    !identifies(&json!({ name: written }), certificate),
                    "{name} {written}"
                );
            }
        }
    }

    #[test]
    fn a_host_name_for_the_bound_listener_is_the_called_origin() {
        let plain = "http://127.0.0.1:17412/";
        assert_eq!(
            called_origin(plain, "localhost:17412").as_deref(),
            Some("http://localhost:17412/")
        );
        assert_eq!(
            called_origin(plain, "127.0.0.1:17412").as_deref(),
            Some("http://127.0.0.1:17412/")
        );
        assert_eq!(
            called_origin(plain, "[::1]:17412").as_deref(),
            Some("http://[::1]:17412/")
        );
        let secure = "https://login.microsoftonline.com/";
        for authority in ["localhost", "LOCALHOST", "localhost:443"] {
            assert_eq!(
                called_origin(secure, authority).as_deref(),
                Some("https://localhost/"),
                "{authority}"
            );
        }
        assert_eq!(
            called_origin(secure, "login.microsoftonline.com").as_deref(),
            Some(secure)
        );
        assert_eq!(
            called_origin("https://localhost:8443/", "[::1]:8443").as_deref(),
            Some("https://[::1]:8443/")
        );
    }

    #[test]
    fn another_port_or_a_malformed_authority_is_not_the_called_origin() {
        for (bound, authority) in [
            ("http://127.0.0.1:17412/", "localhost:17499"),
            ("http://127.0.0.1:17412/", "localhost"),
            ("http://127.0.0.1:17412/", "localhost:"),
            ("http://127.0.0.1:17412/", ""),
            ("http://127.0.0.1:17412/", "user@localhost:17412"),
            ("http://127.0.0.1:17412/", "localhost:17412/path"),
            ("http://127.0.0.1:17412/", "local host:17412"),
            ("http://127.0.0.1:17412/", "localhost:+17412"),
            ("http://127.0.0.1:17412/", "[::1"),
            ("http://127.0.0.1:17412/", "[zz]:17412"),
            ("https://login.microsoftonline.com/", "localhost:8443"),
            ("https://login.microsoftonline.com/", "localhost:80"),
            ("ftp://127.0.0.1:21/", "localhost:21"),
        ] {
            assert_eq!(called_origin(bound, authority), None, "{bound} {authority}");
        }
    }

    #[test]
    fn numeric_dates_are_numbers_or_strings_of_digits() {
        assert_eq!(numeric_date(&json!(1_700_000_000)), Some(1_700_000_000));
        assert_eq!(numeric_date(&json!("1700000000")), Some(1_700_000_000));
    }

    /// MSAL for Python 1.39.0 writes `time.time()` floats, which count in whole seconds.
    #[test]
    fn fractional_numeric_dates_count_in_whole_seconds() {
        assert_eq!(
            numeric_date(&json!(1_700_000_000.999_9)),
            Some(1_700_000_000)
        );
        assert_eq!(numeric_date(&json!(0.5)), Some(0));
    }

    #[test]
    fn other_values_are_not_numeric_dates() {
        for claim in [
            json!(""),
            json!("-1"),
            json!("+1700000000"),
            json!(" 1700000000"),
            json!("1.5"),
            json!("99999999999999999999999"),
            json!(-1),
            json!(-0.5),
            json!(1e23),
            Value::Null,
        ] {
            assert_eq!(numeric_date(&claim), None, "{claim}");
        }
    }
}
