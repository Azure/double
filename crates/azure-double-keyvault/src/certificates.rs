//! Certificates, their policies, pending operations and deleted certificates of the Key Vault data
//! plane, as the pinned Certificates specification defines them
//! (`specification/keyvault/data-plane/Certificates/stable/2026-04-01/certificates.json` at commit
//! `fa06e2af4f58983b56fcafb486e902eb36601b8d`).
//!
//! The vault issues a self-signed certificate for the issuer `Self`, and waits for a merge with the
//! issuer `Unknown`. Each issued version is also a key and a secret with the same name and version,
//! which [`managed`] reads from the certificate. [`state`] keeps certificates and the names they
//! hold.

use azure_double_provider::{
    Call, Response,
    http::{HeaderValue, StatusCode, header},
    routes,
};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use serde_json::{Map, Value, json};

use crate::keys;
use crate::vaults::RETENTION_DAYS;
use crate::{KeyVault, paging};

mod issue;
pub(crate) mod managed;
mod pkcs12;
mod policy;
mod state;
mod x509;

pub(crate) use policy::KeyKind;
use policy::{ContentType, Fields, Policy};
pub(crate) use state::CertificateState;
use state::{Certificate, CertificateVersion, Operation, Status};

/// The certificate permissions a vault grant can name, each as the pinned Certificates
/// specification names the permission an operation requires.
pub(crate) const PERMISSIONS: [&str; 16] = [
    "certificates/get",
    "certificates/list",
    "certificates/delete",
    "certificates/create",
    "certificates/import",
    "certificates/update",
    "certificates/managecontacts",
    "certificates/getissuers",
    "certificates/listissuers",
    "certificates/setissuers",
    "certificates/deleteissuers",
    "certificates/manageissuers",
    "certificates/recover",
    "certificates/purge",
    "certificates/backup",
    "certificates/restore",
];

/// Why the vault refuses what a request asks of a certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The request is wrong, which is a `400`.
    Invalid(String),
    /// Azure Double doesn't serve what the request asks for, which is a `501`.
    Unserved(String),
}

impl Refusal {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub(crate) fn unserved(message: impl Into<String>) -> Self {
        Self::Unserved(message.into())
    }

    fn response(&self, vault: &KeyVault) -> Response {
        match self {
            Self::Invalid(message) => {
                error(vault, StatusCode::BAD_REQUEST, "BadParameter", message)
            }
            Self::Unserved(message) => error(
                vault,
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                message,
            ),
        }
    }
}

routes! {
    /// A request for the vault's certificates, their policies and pending operations, or for its
    /// deleted certificates. A route without an operation is a shape that only a client sends, or
    /// one that Azure Double refuses with a `501`.
    ///
    /// `Azure.Security.KeyVault.Certificates` 4.10.0 reads the latest version from
    /// `GET /certificates/{name}` and lists from `GET /certificates`.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum CertificateRoute<'a> on KeyVault {
        #[route(GET, "/certificates/contacts")]
        #[route(PUT, "/certificates/contacts")]
        #[route(DELETE, "/certificates/contacts")]
        Contacts = "certificate-contacts",
        #[route(GET, "/certificates/issuers")]
        ListIssuers = "list-certificate-issuers",
        #[route(GET, "/certificates/issuers/{issuer}")]
        GetIssuer { issuer } = "get-certificate-issuer",
        #[route(PUT, "/certificates/issuers/{issuer}")]
        #[route(PATCH, "/certificates/issuers/{issuer}")]
        SetIssuer { issuer } = "set-certificate-issuer",
        #[route(DELETE, "/certificates/issuers/{issuer}")]
        DeleteIssuer { issuer } = "delete-certificate-issuer",
        #[route(POST, "/certificates/restore")]
        Restore = "restore-certificate",
        #[route(POST, "/certificates/{name}/backup")]
        Backup { name } = "backup-certificate",
        #[route(GET, "/certificates", operation = "GetCertificates")]
        #[route(GET, "/certificates/")]
        List = "list-certificates",
        #[route(POST, "/certificates/{name}/create", operation = "CreateCertificate")]
        Create { name } = "create-certificate",
        #[route(POST, "/certificates/{name}/import", operation = "ImportCertificate")]
        Import { name } = "import-certificate",
        #[route(GET, "/certificates/{name}/versions", operation = "GetCertificateVersions")]
        ListVersions { name } = "list-certificate-versions",
        #[route(GET, "/certificates/{name}/policy", operation = "GetCertificatePolicy")]
        GetPolicy { name } = "get-certificate-policy",
        #[route(PATCH, "/certificates/{name}/policy", operation = "UpdateCertificatePolicy")]
        UpdatePolicy { name } = "update-certificate-policy",
        #[route(GET, "/certificates/{name}/pending", operation = "GetCertificateOperation")]
        GetOperation { name } = "get-certificate-operation",
        #[route(PATCH, "/certificates/{name}/pending", operation = "UpdateCertificateOperation")]
        UpdateOperation { name } = "update-certificate-operation",
        #[route(DELETE, "/certificates/{name}/pending", operation = "DeleteCertificateOperation")]
        DeleteOperation { name } = "delete-certificate-operation",
        #[route(POST, "/certificates/{name}/pending/merge", operation = "MergeCertificate")]
        Merge { name } = "merge-certificate",
        #[route(GET, "/certificates/{name}/", operation = "GetCertificate")]
        #[route(GET, "/certificates/{name}")]
        Get { name } = "get-certificate",
        #[route(GET, "/certificates/{name}/{version}", operation = "GetCertificate")]
        GetVersion { name, version } = "get-certificate-version",
        #[route(PATCH, "/certificates/{name}/", operation = "UpdateCertificate")]
        #[route(PATCH, "/certificates/{name}")]
        Update { name } = "update-certificate",
        #[route(PATCH, "/certificates/{name}/{version}", operation = "UpdateCertificate")]
        UpdateVersion { name, version } = "update-certificate-version",
        #[route(DELETE, "/certificates/{name}", operation = "DeleteCertificate")]
        Delete { name } = "delete-certificate",
        #[route(GET, "/deletedcertificates", operation = "GetDeletedCertificates")]
        ListDeleted = "list-deleted-certificates",
        #[route(GET, "/deletedcertificates/{name}", operation = "GetDeletedCertificate")]
        GetDeleted { name } = "get-deleted-certificate",
        #[route(POST, "/deletedcertificates/{name}/recover", operation = "RecoverDeletedCertificate")]
        Recover { name } = "recover-deleted-certificate",
        #[route(DELETE, "/deletedcertificates/{name}", operation = "PurgeDeletedCertificate")]
        Purge { name } = "purge-deleted-certificate",
    }
}

/// The permission that `route` requires, as the specification's description of each operation says.
pub(crate) fn permission_for(route: CertificateRoute<'_>) -> &'static str {
    use CertificateRoute as Route;
    match route {
        Route::Contacts => "certificates/managecontacts",
        Route::ListIssuers => "certificates/listissuers",
        Route::GetIssuer { .. } => "certificates/getissuers",
        Route::SetIssuer { .. } => "certificates/setissuers",
        Route::DeleteIssuer { .. } => "certificates/deleteissuers",
        Route::Restore => "certificates/restore",
        Route::Backup { .. } => "certificates/backup",
        Route::List | Route::ListVersions { .. } | Route::ListDeleted => "certificates/list",
        Route::Create { .. } | Route::Merge { .. } => "certificates/create",
        Route::Import { .. } => "certificates/import",
        Route::GetPolicy { .. }
        | Route::GetOperation { .. }
        | Route::Get { .. }
        | Route::GetVersion { .. }
        | Route::GetDeleted { .. } => "certificates/get",
        Route::UpdatePolicy { .. }
        | Route::UpdateOperation { .. }
        | Route::DeleteOperation { .. }
        | Route::Update { .. }
        | Route::UpdateVersion { .. } => "certificates/update",
        Route::Delete { .. } => "certificates/delete",
        Route::Recover { .. } => "certificates/recover",
        Route::Purge { .. } => "certificates/purge",
    }
}

/// Answers a request for certificates that the vault allowed, by its route.
pub(crate) fn serve(
    vault: &KeyVault,
    call: &Call<'_>,
    route: CertificateRoute<'_>,
    configuration: &Value,
) -> Response {
    use CertificateRoute as Route;
    let vault = &Vault {
        inner: vault,
        call,
        configuration,
    };
    let answered = match route {
        Route::Contacts => Err(vault.unserved("certificate contacts")),
        Route::ListIssuers
        | Route::GetIssuer { .. }
        | Route::SetIssuer { .. }
        | Route::DeleteIssuer { .. } => Err(vault.unserved("certificate issuers")),
        Route::Backup { .. } | Route::Restore => {
            Err(vault.unserved("certificate backup and restore"))
        }
        Route::List => list(vault),
        Route::ListVersions { name } => Ok(list_versions(vault, name)),
        Route::Create { name } => issue::create(vault, name),
        Route::Import { name } => issue::import(vault, name),
        Route::Merge { name } => issue::merge(vault, name),
        Route::Get { name } => get(vault, name, None),
        Route::GetVersion { name, version } => get(vault, name, Some(version)),
        Route::Update { name } => update(vault, name, None),
        Route::UpdateVersion { name, version } => update(vault, name, Some(version)),
        Route::GetPolicy { name } => get_policy(vault, name),
        Route::UpdatePolicy { name } => update_policy(vault, name),
        Route::GetOperation { name } => get_operation(vault, name),
        Route::UpdateOperation { name } => cancel_operation(vault, name),
        Route::DeleteOperation { name } => delete_operation(vault, name),
        Route::Delete { name } => delete(vault, name),
        Route::ListDeleted => list_deleted(vault),
        Route::GetDeleted { name } => get_deleted(vault, name),
        Route::Recover { name } => recover(vault, name),
        Route::Purge { name } => purge(vault, name),
    };
    answered.unwrap_or_else(|refused| refused)
}

fn error(vault: &KeyVault, status: StatusCode, code: &str, message: &str) -> Response {
    vault.response(
        status,
        &json!({"error": {"code": code, "message": message}}),
    )
}

/// The vault that answers a request, the request, and the settings that authorized it.
struct Vault<'v> {
    inner: &'v KeyVault,
    call: &'v Call<'v>,
    configuration: &'v Value,
}

impl Vault<'_> {
    fn refuse(&self, refusal: &Refusal) -> Response {
        refusal.response(self.inner)
    }

    fn unserved(&self, feature: &str) -> Response {
        self.refuse(&Refusal::unserved(format!(
            "Azure Double doesn't serve {feature}."
        )))
    }

    /// The request's body, an object whose fields each operation takes.
    fn body(&self, operation: &str) -> Result<Fields, Response> {
        Fields::new("The request body", self.inner.input(self.call, operation)?)
            .map_err(|refusal| self.refuse(&refusal))
    }

    fn missing(&self, identifier: &str) -> Response {
        error(
            self.inner,
            StatusCode::NOT_FOUND,
            "CertificateNotFound",
            &format!(
                "A certificate with (name/id) {identifier} was not found in this key vault. If you recently deleted this certificate you may be able to recover it using the correct recovery command. For help resolving this issue, please see https://go.microsoft.com/fwlink/?linkid=2125182"
            ),
        )
    }

    fn missing_operation(&self, name: &str) -> Response {
        error(
            self.inner,
            StatusCode::NOT_FOUND,
            "PendingCertificateNotFound",
            &format!("The certificate {name} has no pending operation."),
        )
    }

    /// The live certificate `name` after its operation settled.
    fn live(&self, name: &str) -> Result<Certificate, Response> {
        match state::settled(self.inner, name) {
            Some(CertificateState::Live(certificate)) => Ok(certificate),
            _ => Err(self.missing(name)),
        }
    }

    /// Applies `change` to the live certificate `name`.
    fn change<T>(
        &self,
        name: &str,
        settle: bool,
        change: impl FnMut(&mut Certificate) -> Result<T, Response>,
    ) -> Result<(Certificate, T), Response> {
        state::change(self.inner, name, settle, change).unwrap_or_else(|| Err(self.missing(name)))
    }

    fn certificate_id(&self, name: &str) -> String {
        format!("{}certificates/{name}", self.inner.origin(self.call))
    }

    fn api_version(&self) -> String {
        paging::query(self.call, "api-version").unwrap_or_default()
    }

    /// Whether a list names the certificates that aren't issued yet, its `includePending`.
    fn include_pending(&self) -> Result<bool, Response> {
        match paging::query(self.call, "includePending") {
            None => Ok(false),
            Some(value) if value.eq_ignore_ascii_case("true") => Ok(true),
            Some(value) if value.eq_ignore_ascii_case("false") => Ok(false),
            Some(_) => Err(self.refuse(&Refusal::invalid(
                "The value for parameter includePending must be true or false.",
            ))),
        }
    }

    /// The `CertificateAttributes` of `item`. A version that isn't issued is disabled.
    fn attributes(&self, item: &CertificateVersion) -> Value {
        json!({
            "enabled": item.enabled && item.issued(),
            "nbf": item.not_before,
            "exp": item.expires,
            "created": item.created,
            "updated": item.updated,
            "recoveryLevel": KeyVault::recovery_level(self.configuration),
            "recoverableDays": RETENTION_DAYS,
        })
    }

    /// The identifiers, attributes and tags of `item`, with its certificate once it is issued.
    fn version_bundle(&self, name: &str, item: &CertificateVersion) -> Map<String, Value> {
        let origin = self.inner.origin(self.call);
        let version = &item.version;
        let mut bundle = Map::new();
        bundle.insert(
            "id".to_owned(),
            json!(format!("{}/{version}", self.certificate_id(name))),
        );
        if let Some(leaf) = item.leaf() {
            bundle.insert(
                "kid".to_owned(),
                json!(format!("{origin}keys/{name}/{version}")),
            );
            bundle.insert(
                "sid".to_owned(),
                json!(format!("{origin}secrets/{name}/{version}")),
            );
            bundle.insert("x5t".to_owned(), json!(thumbprint(leaf)));
            bundle.insert("cer".to_owned(), json!(STANDARD.encode(leaf)));
        }
        bundle.insert("attributes".to_owned(), self.attributes(item));
        if !item.tags.is_empty() {
            bundle.insert("tags".to_owned(), json!(item.tags));
        }
        bundle
    }

    fn policy(&self, certificate: &Certificate) -> Value {
        certificate.policy.json(&format!(
            "{}/policy",
            self.certificate_id(&certificate.name)
        ))
    }

    fn pending(&self, certificate: &Certificate) -> Option<Value> {
        certificate
            .pending
            .as_ref()
            .map(|_| json!({"id": format!("{}/pending", self.certificate_id(&certificate.name))}))
    }

    /// The bundle of the latest version, with the policy and the pending operation, as a read
    /// without a version, a delete, a recover, an import and a merge return it.
    fn bundle(&self, certificate: &Certificate) -> Map<String, Value> {
        let mut bundle = self.version_bundle(&certificate.name, certificate.latest());
        bundle.insert("policy".to_owned(), self.policy(certificate));
        if let Some(pending) = self.pending(certificate) {
            bundle.insert("pending".to_owned(), pending);
        }
        bundle
    }

    /// The `CertificateItem` of `item`, whose `id` names the version when `versioned`.
    fn list_item(
        &self,
        name: &str,
        item: &CertificateVersion,
        versioned: bool,
    ) -> Map<String, Value> {
        let mut listed = self.version_bundle(name, item);
        listed.retain(|field, _| matches!(field.as_str(), "id" | "x5t" | "attributes" | "tags"));
        if !versioned {
            listed.insert("id".to_owned(), json!(self.certificate_id(name)));
        }
        listed
    }

    fn deletion(
        &self,
        name: &str,
        deleted_date: i64,
        scheduled_purge_date: i64,
    ) -> Map<String, Value> {
        let mut deletion = Map::new();
        deletion.insert(
            "recoveryId".to_owned(),
            json!(format!(
                "{}deletedcertificates/{name}",
                self.inner.origin(self.call)
            )),
        );
        deletion.insert("deletedDate".to_owned(), json!(deleted_date));
        deletion.insert("scheduledPurgeDate".to_owned(), json!(scheduled_purge_date));
        deletion
    }

    /// The `CertificateOperation` of `certificate`, as the recorded exchanges show it in each
    /// status.
    fn operation(&self, certificate: &Certificate, operation: &Operation) -> Value {
        let id = self.certificate_id(&certificate.name);
        let mut body = json!({
            "id": format!("{id}/pending"),
            "issuer": {"name": operation.issuer},
            "csr": STANDARD.encode(&operation.csr),
            "cancellation_requested": operation.cancellation_requested,
            "status": operation.status.name(),
        });
        match operation.status {
            Status::InProgress => {
                body["status_details"] = json!(if operation.issued.is_some() {
                    "Pending certificate created. Certificate request is in progress. This may take some time based on the issuer provider. Please check again later."
                } else {
                    "Pending certificate created. Please Perform Merge to complete the request."
                });
            }
            Status::Completed => body["target"] = json!(id),
            Status::Cancelled => {}
        }
        if let Some(preserve) = operation.preserve_order {
            body["preserveCertOrder"] = json!(preserve);
        }
        body["request_id"] = json!(operation.request_id);
        body
    }

    fn ok(&self, body: Map<String, Value>) -> Response {
        self.inner.response(StatusCode::OK, &Value::Object(body))
    }

    /// Adds the header `name`, whose value this vault built from names and identifiers it checked.
    fn with_header(mut response: Response, name: header::HeaderName, value: &str) -> Response {
        if let Ok(value) = HeaderValue::from_str(value) {
            response.headers_mut().insert(name, value);
        }
        response
    }
}

/// The `x5t` of a certificate: its SHA-1 digest, as base64url.
fn thumbprint(certificate: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, certificate))
}

/// The `enabled` of a request's `attributes`. The fields that only the service writes are ignored.
fn enabled(body: &mut Fields) -> Result<Option<bool>, Refusal> {
    let Some(mut attributes) = body.object("attributes")? else {
        return Ok(None);
    };
    let enabled = attributes.boolean("enabled")?;
    attributes.ignore(&["created", "updated", "recoveryLevel", "recoverableDays"]);
    attributes.finish()?;
    Ok(enabled)
}

fn list(vault: &Vault<'_>) -> Result<Response, Response> {
    let pending = vault.include_pending()?;
    let items = state::all(vault.inner)
        .filter_map(|state| match state {
            CertificateState::Live(certificate) => Some(certificate),
            CertificateState::Deleted { .. } => None,
        })
        .filter(|certificate| pending || certificate.latest().issued())
        .map(|certificate| {
            Value::Object(vault.list_item(&certificate.name, certificate.latest(), false))
        })
        .collect();
    Ok(paging::page(vault.inner, vault.call, items))
}

/// Lists the issued versions of `name`. A certificate that the vault doesn't hold has none, as
/// for a key.
fn list_versions(vault: &Vault<'_>, name: &str) -> Response {
    let items = vault.live(name).map_or_else(
        |_missing| Vec::new(),
        |certificate| {
            certificate
                .versions()
                .filter(|item| item.issued())
                .map(|item| Value::Object(vault.list_item(&certificate.name, item, true)))
                .collect()
        },
    );
    paging::page(vault.inner, vault.call, items)
}

fn get(vault: &Vault<'_>, name: &str, version: Option<&str>) -> Result<Response, Response> {
    let certificate = vault
        .live(name)
        .map_err(|_missing| vault.missing(&keys::identifier(name, version)))?;
    let Some(version) = version else {
        return Ok(vault.ok(vault.bundle(&certificate)));
    };
    let item = certificate
        .find(Some(version))
        .ok_or_else(|| vault.missing(&keys::identifier(name, Some(version))))?;
    Ok(vault.ok(vault.version_bundle(&certificate.name, item)))
}

/// Changes what `fields` names in `policy`. An imported certificate can have a subject that Azure
/// Double can't issue, so the subject and the alternative names are checked only when the request
/// changes one of them.
fn change_policy(policy: &mut Policy, fields: Fields) -> Result<(), Refusal> {
    let (subject, sans) = (policy.subject.clone(), policy.sans.clone());
    policy.apply(fields)?;
    if policy.subject != subject || policy.sans != sans {
        x509::parameters(policy)?;
    }
    Ok(())
}

/// Changes the attributes, tags and policy that the request names, and keeps the rest.
fn update(vault: &Vault<'_>, name: &str, version: Option<&str>) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let mut body = vault.body("update-certificate")?;
    let enabled = enabled(&mut body).map_err(refuse)?;
    let tags = body.tags().map_err(refuse)?;
    let policy = body.object("policy").map_err(refuse)?;
    body.finish().map_err(refuse)?;
    let now = vault.inner.now();
    let (certificate, item) = vault.change(name, true, |certificate| {
        if let Some(policy) = &policy {
            change_policy(&mut certificate.policy, policy.clone()).map_err(refuse)?;
            certificate.policy.updated = now;
        }
        let item = certificate
            .find_mut(version)
            .ok_or_else(|| vault.missing(&keys::identifier(name, version)))?;
        if let Some(enabled) = enabled {
            item.enabled = enabled;
        }
        if let Some(tags) = &tags {
            item.tags.clone_from(tags);
        }
        item.updated = now;
        Ok(item.clone())
    })?;
    let mut bundle = vault.version_bundle(&certificate.name, &item);
    if let Some(pending) = vault.pending(&certificate) {
        bundle.insert("pending".to_owned(), pending);
    }
    Ok(vault.ok(bundle))
}

fn get_policy(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let certificate = vault.live(name)?;
    Ok(vault
        .inner
        .response(StatusCode::OK, &vault.policy(&certificate)))
}

fn update_policy(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let input = vault.inner.input(vault.call, "update-certificate-policy")?;
    let body = Fields::new("policy", input).map_err(refuse)?;
    let now = vault.inner.now();
    let (certificate, ()) = vault.change(name, true, |certificate| {
        change_policy(&mut certificate.policy, body.clone()).map_err(refuse)?;
        certificate.policy.updated = now;
        Ok(())
    })?;
    Ok(vault
        .inner
        .response(StatusCode::OK, &vault.policy(&certificate)))
}

/// Answers with the operation, and asks a client to wait while it is in progress. The `request_id`
/// that a create's `Location` carries must name the operation the certificate has now.
fn get_operation(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let certificate = vault
        .live(name)
        .map_err(|_missing| vault.missing_operation(name))?;
    let asked = paging::query(vault.call, "request_id");
    let operation = certificate
        .pending
        .as_ref()
        .filter(|operation| {
            asked
                .as_ref()
                .is_none_or(|asked| operation.request_id.eq_ignore_ascii_case(asked))
        })
        .ok_or_else(|| vault.missing_operation(name))?;
    let response = vault
        .inner
        .response(StatusCode::OK, &vault.operation(&certificate, operation));
    Ok(if operation.status == Status::InProgress {
        Vault::with_header(response, header::RETRY_AFTER, "10")
    } else {
        response
    })
}

/// Asks to cancel the operation, which the next read finds cancelled, as the recorded exchanges
/// show.
fn cancel_operation(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let refuse = |refusal: Refusal| vault.refuse(&refusal);
    let mut body = vault.body("update-certificate-operation")?;
    let cancel = body.boolean("cancellation_requested").map_err(refuse)?;
    body.finish().map_err(refuse)?;
    if cancel != Some(true) {
        return Err(refuse(Refusal::invalid(
            "cancellation_requested must be true.",
        )));
    }
    let changed = state::change(vault.inner, name, false, |certificate| {
        let operation = certificate
            .pending
            .as_mut()
            .ok_or_else(|| vault.missing_operation(name))?;
        if operation.status != Status::InProgress {
            return Err(error(
                vault.inner,
                StatusCode::CONFLICT,
                "Conflict",
                "The certificate operation isn't in progress, so it can't be cancelled.",
            ));
        }
        operation.cancellation_requested = true;
        Ok(operation.clone())
    });
    let (certificate, operation) = changed.unwrap_or_else(|| Err(vault.missing_operation(name)))?;
    Ok(vault
        .inner
        .response(StatusCode::OK, &vault.operation(&certificate, &operation)))
}

fn delete_operation(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let changed = state::change(vault.inner, name, false, |certificate| {
        certificate
            .pending
            .take()
            .ok_or_else(|| vault.missing_operation(name))
    });
    let (certificate, operation) = changed.unwrap_or_else(|| Err(vault.missing_operation(name)))?;
    Ok(vault
        .inner
        .response(StatusCode::OK, &vault.operation(&certificate, &operation)))
}

fn delete(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let (certificate, deleted_date, scheduled_purge_date) =
        state::delete(vault.inner, name).ok_or_else(|| vault.missing(name))?;
    let mut body = vault.deletion(&certificate.name, deleted_date, scheduled_purge_date);
    body.extend(vault.bundle(&certificate));
    Ok(vault.ok(body))
}

fn get_deleted(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let Some(CertificateState::Deleted {
        certificate,
        deleted_date,
        scheduled_purge_date,
    }) = state::settled(vault.inner, name)
    else {
        return Err(vault.missing(name));
    };
    let mut body = vault.deletion(&certificate.name, deleted_date, scheduled_purge_date);
    body.extend(vault.bundle(&certificate));
    Ok(vault.ok(body))
}

fn list_deleted(vault: &Vault<'_>) -> Result<Response, Response> {
    let pending = vault.include_pending()?;
    let items = state::all(vault.inner)
        .filter_map(|state| {
            let CertificateState::Deleted {
                certificate,
                deleted_date,
                scheduled_purge_date,
            } = state
            else {
                return None;
            };
            let latest = certificate.latest();
            (pending || latest.issued()).then(|| {
                let mut item =
                    vault.deletion(&certificate.name, deleted_date, scheduled_purge_date);
                item.extend(vault.list_item(&certificate.name, latest, false));
                Value::Object(item)
            })
        })
        .collect();
    Ok(paging::page(vault.inner, vault.call, items))
}

fn recover(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    let certificate = state::recover(vault.inner, name).ok_or_else(|| vault.missing(name))?;
    Ok(vault.ok(vault.bundle(&certificate)))
}

/// Purges the deleted certificate `name`, unless the vault's purge protection keeps it.
fn purge(vault: &Vault<'_>, name: &str) -> Result<Response, Response> {
    if vault.configuration["purgeProtection"].as_bool() == Some(true) {
        return Err(error(
            vault.inner,
            StatusCode::FORBIDDEN,
            "Forbidden",
            "Purge protection is enabled.",
        ));
    }
    if state::purge(vault.inner, name) {
        Ok(KeyVault::empty(StatusCode::NO_CONTENT))
    } else {
        Err(vault.missing(name))
    }
}

#[cfg(test)]
mod tests;
