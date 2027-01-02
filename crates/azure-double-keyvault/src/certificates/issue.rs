//! The requests that add a version to a certificate: create, import and merge.

use azure_double_provider::{
    Response,
    http::{StatusCode, header},
};
use azure_double_state::Precondition;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::policy::after_months;
use super::state::{self, Occupied};
use super::x509::{self, Parsed};
use super::{
    Certificate, CertificateVersion, ContentType, Fields, KeyKind, Operation, Policy, Refusal,
    Status, Vault, enabled, error, managed, pkcs12,
};
use crate::KeyVault;
use crate::keys::{self, Material};

/// How long before its creation a certificate is valid, in seconds, as the recorded exchanges show.
const BACKDATED: i64 = 600;

/// A certificate that a new version is added to, and the precondition that it hasn't changed.
type Reserved = (Certificate, Precondition);

impl Vault<'_> {
    fn check_name(&self, name: &str) -> Result<(), Response> {
        if KeyVault::valid_secret_name(name) {
            Ok(())
        } else {
            Err(self.refuse(&Refusal::invalid(
                "'certificateName' does not match expected pattern '^[0-9a-zA-Z-]+$'.",
            )))
        }
    }

    /// The certificate `name` that a new version is added to, if the vault holds one.
    fn reserve(&self, name: &str) -> Result<Option<Reserved>, Response> {
        let reserved = state::reserve(self.inner, name).map_err(|occupied| match occupied {
            Occupied::Deleted => managed::deleted(self.inner),
            Occupied::Taken => managed::taken(self.inner),
        })?;
        if reserved
            .as_ref()
            .is_some_and(|(certificate, _)| certificate.in_progress())
        {
            return Err(error(
                self.inner,
                StatusCode::CONFLICT,
                "Conflict",
                "A new key vault certificate can not be created or imported while a pending key vault certificate's status is inProgress.",
            ));
        }
        Ok(reserved)
    }

    fn generate(&self, kind: KeyKind) -> Result<Material, Response> {
        keys::generate(kind).map_err(|message| {
            error(
                self.inner,
                StatusCode::INTERNAL_SERVER_ERROR,
                "InternalError",
                &message,
            )
        })
    }
}

/// A new certificate's serial number.
fn serial(vault: &Vault<'_>) -> [u8; 16] {
    #[expect(
        clippy::disallowed_methods,
        reason = "A version identifier is 32 hexadecimal digits without the hyphens of a GUID."
    )]
    let number = u128::from_str_radix(&vault.inner.version_identifier(), 16);
    number.unwrap_or_default().to_be_bytes()
}

/// The policy of a new version: the one the certificate has, with what the request asks to change.
fn policy_for(
    reserved: Option<&Reserved>,
    asked: Option<&Fields>,
    now: i64,
) -> Result<Policy, Refusal> {
    let mut policy = match reserved {
        Some((certificate, _)) => certificate.policy.clone(),
        None if asked.is_none() => {
            return Err(Refusal::invalid(
                "The first version of a certificate needs a policy.",
            ));
        }
        None => Policy::new(now),
    };
    if let Some(asked) = asked {
        policy.apply(asked.clone())?;
        policy.updated = now;
    }
    Ok(policy)
}

/// Whether the vault signs the certificate itself, instead of an authority outside it.
fn self_issued(policy: &Policy) -> Result<bool, Refusal> {
    match policy.issuer.as_str() {
        issuer if issuer.eq_ignore_ascii_case("Self") => Ok(true),
        issuer if issuer.eq_ignore_ascii_case("Unknown") => Ok(false),
        issuer => Err(Refusal::invalid(format!(
            "The vault has no certificate issuer named {issuer}."
        ))),
    }
}

/// The key of the newest issued version, when the policy reuses it and asks for the same kind.
fn reused(reserved: Option<&Reserved>, policy: &Policy) -> Option<Material> {
    reserved
        .filter(|_| policy.reuse_key)
        .and_then(|(certificate, _)| certificate.issued())
        .map(|item| item.material.clone())
        .filter(|material| material.kind() == policy.key)
}

/// Starts to issue a new version. The vault prepares a self-signed certificate at once, and the
/// next read finds it issued.
pub(super) fn create(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let mut body = vault.body("create-certificate")?;
    vault.check_name(name)?;
    let enabled = enabled(&mut body).map_err(refuse)?;
    let tags = body.tags().map_err(refuse)?.unwrap_or_default();
    let preserve_order = body.boolean("preserveCertOrder").map_err(refuse)?;
    let asked = body.object("policy").map_err(refuse)?;
    body.finish().map_err(refuse)?;
    let mut generated: Option<Material> = None;
    loop {
        let reserved = vault.reserve(name)?;
        let now = vault.inner.now();
        let policy = policy_for(reserved.as_ref(), asked.as_ref(), now).map_err(refuse)?;
        let self_issued = self_issued(&policy).map_err(refuse)?;
        x509::parameters(&policy).map_err(refuse)?;
        let material = match reused(reserved.as_ref(), &policy).or_else(|| {
            generated
                .clone()
                .filter(|material| material.kind() == policy.key)
        }) {
            Some(material) => material,
            None => generated.insert(vault.generate(policy.key)?).clone(),
        };
        let version = vault.inner.version_identifier();
        let not_before = now - BACKDATED;
        let expires = after_months(now, policy.validity_months).ok_or_else(|| {
            refuse(Refusal::invalid(
                "The policy's validity_months is out of range.",
            ))
        })?;
        let csr = x509::request(&policy, &material).map_err(refuse)?;
        let issued = if self_issued {
            Some(
                x509::self_signed(&policy, &material, serial(vault), not_before, expires)
                    .map_err(refuse)?,
            )
        } else {
            None
        };
        let operation = Operation {
            request_id: vault.inner.version_identifier(),
            issuer: policy.issuer.clone(),
            csr,
            version: version.clone(),
            status: Status::InProgress,
            cancellation_requested: false,
            preserve_order,
            issued,
        };
        let item = CertificateVersion {
            version,
            material,
            certificates: Vec::new(),
            enabled: enabled.unwrap_or(true),
            not_before,
            expires,
            created: now,
            updated: now,
            tags: tags.clone(),
            exportable: policy.exportable,
            content_type: policy.content_type,
            operations: policy.operations(),
        };
        let (mut certificate, precondition) = add(reserved, name, item, policy);
        certificate.pending = Some(operation.clone());
        if !state::store(vault.inner, &certificate, precondition) {
            continue;
        }
        let response = vault.inner.response(
            StatusCode::ACCEPTED,
            &vault.operation(&certificate, &operation),
        );
        let location = format!(
            "{}/pending?api-version={}&request_id={}",
            vault.certificate_id(&certificate.name),
            vault.api_version(),
            operation.request_id
        );
        let response = Vault::with_header(response, header::LOCATION, &location);
        return Ok(Vault::with_header(response, header::RETRY_AFTER, "10"));
    }
}

/// The reserved certificate with `item` as its newest version and with `policy`, or a new one.
fn add(
    reserved: Option<Reserved>,
    name: &str,
    item: CertificateVersion,
    policy: Policy,
) -> (Certificate, Option<Precondition>) {
    match reserved {
        Some((mut certificate, precondition)) => {
            certificate.add(item);
            certificate.policy = policy;
            (certificate, Some(precondition))
        }
        None => (Certificate::new(name, item, policy), None),
    }
}

/// `certificates` with the one for the public key `public` first and the others in their order, and
/// what the first one says. A client can ask to keep an order, which only works when that
/// certificate is already first.
fn chain(
    certificates: Vec<Vec<u8>>,
    public: &[u8],
    preserve_order: bool,
) -> Result<(Vec<Vec<u8>>, Parsed), Refusal> {
    let mut leaf = None;
    for (position, certificate) in certificates.iter().enumerate() {
        let parsed = x509::parse(certificate)?;
        if leaf.is_none() && parsed.public == public {
            leaf = Some((position, parsed));
        }
    }
    let (position, parsed) = leaf.ok_or_else(|| {
        Refusal::invalid("No certificate in the request matches the private key.")
    })?;
    if preserve_order && position != 0 {
        return Err(Refusal::unserved(
            "Azure Double doesn't serve preserveCertOrder with another certificate before the one for the private key.",
        ));
    }
    let mut certificates = certificates;
    certificates[..=position].rotate_right(1);
    Ok((certificates, parsed))
}

/// The certificates and the private key in the `value` of an import, and the content type it has.
fn read(value: &str, password: &str) -> Result<(Vec<Vec<u8>>, Material, ContentType), Refusal> {
    let (certificates, key, content_type) = if value.contains("-----BEGIN") {
        let mut certificates = Vec::new();
        let mut key = None;
        for (label, contents) in x509::read_pem(value)? {
            match label.as_str() {
                "CERTIFICATE" => certificates.push(contents),
                "PRIVATE KEY" if key.is_none() => key = Some(contents),
                "PRIVATE KEY" => {
                    return Err(Refusal::invalid(
                        "The value holds more than one private key.",
                    ));
                }
                _ => {
                    return Err(Refusal::invalid(
                        "A PEM value holds certificates and an unencrypted PKCS #8 private key.",
                    ));
                }
            }
        }
        (certificates, key, ContentType::Pem)
    } else {
        let file = STANDARD.decode(value.trim()).map_err(|_error| {
            Refusal::invalid("The value isn't PEM or a base64-encoded PKCS #12 file.")
        })?;
        let contents = pkcs12::decode(&file, password)?;
        (contents.certificates, contents.key, ContentType::Pkcs12)
    };
    let key = key.ok_or_else(|| Refusal::invalid("The value holds no private key."))?;
    Ok((certificates, keys::material(key)?, content_type))
}

/// Adds a version from a certificate and its private key, and describes the certificate in the
/// policy that replaces the old one.
pub(super) fn import(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let mut body = vault.body("import-certificate")?;
    vault.check_name(name)?;
    let enabled = enabled(&mut body).map_err(refuse)?;
    let tags = body.tags().map_err(refuse)?.unwrap_or_default();
    let preserve_order = body.boolean("preserveCertOrder").map_err(refuse)?;
    let asked = body.object("policy").map_err(refuse)?;
    let value = body
        .text("value")
        .map_err(refuse)?
        .ok_or_else(|| refuse(Refusal::invalid("An import needs a value.")))?;
    let password = body.text("pwd").map_err(refuse)?.unwrap_or_default();
    body.finish().map_err(refuse)?;
    let (certificates, material, content_type) = read(&value, &password).map_err(refuse)?;
    let (certificates, parsed) = chain(
        certificates,
        &material.public(),
        preserve_order == Some(true),
    )
    .map_err(refuse)?;
    let now = vault.inner.now();
    let (not_before, expires) = (parsed.not_before, parsed.not_after);
    let kind = material.kind();
    let mut policy = Policy::new(now);
    policy.describe(parsed, kind, content_type);
    if let Some(asked) = asked {
        policy.apply(asked).map_err(refuse)?;
    }
    if policy.key != kind || policy.content_type != content_type {
        return Err(refuse(Refusal::invalid(
            "The policy's key_props and secret_props must describe the imported value.",
        )));
    }
    let item = CertificateVersion {
        version: vault.inner.version_identifier(),
        material,
        certificates,
        enabled: enabled.unwrap_or(true),
        not_before,
        expires,
        created: now,
        updated: now,
        tags,
        exportable: policy.exportable,
        content_type,
        operations: policy.operations(),
    };
    loop {
        let reserved = vault.reserve(name)?;
        let (mut certificate, precondition) = add(reserved, name, item.clone(), policy.clone());
        certificate.pending = None;
        if state::store(vault.inner, &certificate, precondition) {
            return Ok(vault.ok(vault.bundle(&certificate)));
        }
    }
}

/// Issues the pending version with the certificate that an authority outside the vault signed.
pub(super) fn merge(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let mut body = vault.body("merge-certificate")?;
    let enabled = enabled(&mut body).map_err(refuse)?;
    let tags = body.tags().map_err(refuse)?;
    let encoded = body
        .texts("x5c")
        .map_err(refuse)?
        .ok_or_else(|| refuse(Refusal::invalid("A merge needs x5c.")))?;
    body.finish().map_err(refuse)?;
    let certificates = encoded
        .iter()
        .map(|certificate| STANDARD.decode(certificate))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_error| refuse(Refusal::invalid("Each x5c must be a base64 certificate.")))?;
    let now = vault.inner.now();
    let changed = state::change(vault.inner, name, true, |certificate| {
        let operation = certificate
            .pending
            .clone()
            .ok_or_else(|| vault.missing_operation(name))?;
        if operation.status != Status::InProgress {
            return Err(error(
                vault.inner,
                StatusCode::CONFLICT,
                "Conflict",
                "The certificate operation isn't in progress, so it can't take a certificate.",
            ));
        }
        let item = certificate
            .find_mut(Some(&operation.version))
            .ok_or_else(|| vault.missing_operation(name))?;
        let (certificates, parsed) = chain(
            certificates.clone(),
            &item.material.public(),
            operation.preserve_order == Some(true),
        )
        .map_err(refuse)?;
        item.certificates = certificates;
        item.not_before = parsed.not_before;
        item.expires = parsed.not_after;
        item.updated = now;
        if let Some(enabled) = enabled {
            item.enabled = enabled;
        }
        if let Some(tags) = &tags {
            item.tags.clone_from(tags);
        }
        certificate.pending = Some(Operation {
            status: Status::Completed,
            ..operation
        });
        Ok(())
    });
    let (certificate, ()) = changed.unwrap_or_else(|| Err(vault.missing_operation(name)))?;
    let location = format!(
        "{}?api-version={}",
        vault.certificate_id(&certificate.name),
        vault.api_version()
    );
    let response = vault.inner.response(
        StatusCode::CREATED,
        &serde_json::Value::Object(vault.bundle(&certificate)),
    );
    Ok(Vault::with_header(response, header::LOCATION, &location))
}
