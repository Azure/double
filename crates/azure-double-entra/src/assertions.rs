//! Registered certificate proof of possession for documented PS256 assertions.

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
    if header["alg"] != "PS256"
        || claims["iss"] != client
        || claims["sub"] != client
        || claims["aud"] != audience
        || claims["jti"].as_str().is_none_or(str::is_empty)
        || claims["nbf"].as_u64().is_none_or(|nbf| nbf > now)
        || claims["exp"].as_u64().is_none_or(|exp| exp <= now)
    {
        return false;
    }
    let input = format!("{}.{}", parts[0], parts[1]);
    tenant.key_credentials(client).iter().any(|credential| {
        credential.usage == "Verify"
            && header["x5t#S256"].as_str()
                == Some(&URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &credential.der)))
            && public_key(&credential.der).is_some_and(|key| {
                signature::UnparsedPublicKey::new(&signature::RSA_PSS_2048_8192_SHA256, key)
                    .verify(input.as_bytes(), &signature)
                    .is_ok()
            })
    })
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
