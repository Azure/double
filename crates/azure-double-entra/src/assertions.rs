//! Registered certificate proof of possession for the PS256 and RS256 assertions clients send.

use super::{
    Call, HashMap, Host, SigningKey, TenantRead, URL_SAFE_NO_PAD, Value, digest, timestamp, value,
};
use base64::Engine as _;
use ring::signature;

pub(super) fn authenticate(
    tenant: &impl TenantRead,
    fields: &HashMap<String, String>,
    call: &Call<'_>,
    now: u64,
) -> Result<bool, String> {
    let client = value(fields, "client_id");
    let Some(app) = tenant.application_by_app_id(client) else {
        return Ok(false);
    };
    if fields.contains_key("client_assertion") {
        return Ok(verify(tenant, fields, call, now));
    }
    if fields.contains_key("client_secret") {
        return Ok(tenant.verify_client_secret(
            client,
            value(fields, "client_secret"),
            Some(&timestamp(now)?),
        ));
    }
    Ok(app
        .graph()
        .get("publicClient")
        .is_some_and(Value::is_object)
        && app.graph().get("web").is_none()
        && value(fields, "grant_type") != "client_credentials")
}

fn verify(
    tenant: &impl TenantRead,
    fields: &HashMap<String, String>,
    call: &Call<'_>,
    now: u64,
) -> bool {
    if value(fields, "client_assertion_type")
        != "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
    {
        return false;
    }
    let assertion = value(fields, "client_assertion");
    let parts: Vec<_> = assertion.split('.').collect();
    if parts.len() != 3 {
        return false;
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
        return false;
    };
    let client = value(fields, "client_id");
    let Some(origin) = call.origins.get(Host::Authority) else {
        return false;
    };
    let audience = format!(
        "{origin}{}/oauth2/v2.0/token",
        call.param("tenant").unwrap_or_default()
    );
    // MSAL.NET signs PS256 with `x5t#S256` for Microsoft Entra authorities. For generic OpenID
    // Connect authorities, or when the key cannot sign with PSS, it signs RS256 with the SHA-1
    // `x5t` thumbprint.
    let algorithm: &'static dyn signature::VerificationAlgorithm = match header["alg"].as_str() {
        Some("PS256") if header.get("x5t#S256").is_some() => &signature::RSA_PSS_2048_8192_SHA256,
        Some("RS256") if header.get("x5t").is_some() => &signature::RSA_PKCS1_2048_8192_SHA256,
        _ => return false,
    };
    if claims["iss"] != client
        || claims["sub"] != client
        || claims["aud"] != audience
        || claims["jti"].as_str().is_none_or(str::is_empty)
        || numeric_date(&claims["nbf"]).is_none_or(|nbf| nbf > now)
        || numeric_date(&claims["exp"]).is_none_or(|exp| exp <= now)
    {
        return false;
    }
    let input = format!("{}.{}", parts[0], parts[1]);
    tenant.key_credentials(client).iter().any(|credential| {
        credential.usage == "Verify"
            && identifies(&header, &credential.der)
            && public_key(&credential.der).is_some_and(|key| {
                signature::UnparsedPublicKey::new(algorithm, key)
                    .verify(input.as_bytes(), &signature)
                    .is_ok()
            })
    })
}

/// Whether every certificate thumbprint in the assertion header names this certificate.
fn identifies(header: &Value, certificate: &[u8]) -> bool {
    [
        ("x5t#S256", &digest::SHA256),
        ("x5t", &digest::SHA1_FOR_LEGACY_USE_ONLY),
    ]
    .iter()
    .all(|(name, algorithm)| {
        header.get(*name).is_none_or(|thumbprint| {
            thumbprint.as_str()
                == Some(&URL_SAFE_NO_PAD.encode(digest::digest(algorithm, certificate)))
        })
    })
}

/// A `NumericDate` claim. MSAL.NET 4.90 writes `nbf` and `exp` as strings of digits, and later
/// versions write JSON numbers.
fn numeric_date(claim: &Value) -> Option<u64> {
    match claim {
        Value::String(text)
            if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            text.parse().ok()
        }
        claim => claim.as_u64(),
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

#[cfg(test)]
mod tests {
    use super::{Value, numeric_date};
    use serde_json::json;

    #[test]
    fn numeric_dates_are_numbers_or_strings_of_digits() {
        assert_eq!(numeric_date(&json!(1_700_000_000)), Some(1_700_000_000));
        assert_eq!(numeric_date(&json!("1700000000")), Some(1_700_000_000));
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
            json!(1.5),
            Value::Null,
        ] {
            assert_eq!(numeric_date(&claim), None, "{claim}");
        }
    }
}
