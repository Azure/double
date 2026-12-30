//! The Blob Storage operations selected from the pinned Blob Storage REST specification: containers
//! and block blobs uploaded in a single request.

use std::fmt::Write as _;
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Request, Response, resources, routes};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest as _, Md5};

use super::accounts::Accounts;
use super::wire::{
    self, Failure, Metadata, Query, element, empty, error, set_header, set_metadata, text_element,
    valid_name, xml,
};

pub(super) const API_VERSION: &str = "2026-10-06";
/// The most items a list page holds, which Azure also uses when `maxresults` is absent or larger.
const PAGE_LIMIT: usize = 5000;
/// The content type of a blob uploaded without one, as
/// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#request-headers-all-blob-types)
/// documents.
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
/// The `Server` header of an answer from Blob Storage.
const SERVER: &str = "Windows-Azure-Blob/1.0 Microsoft-HTTPAPI/2.0";
/// The `Server` header of a refused signature, which Azure answers before the request reaches
/// Blob Storage.
const FRONT_END: &str = "Microsoft-HTTPAPI/2.0";
/// What Azure answers for each container and blob of a new account. Azure Double emulates no
/// lease, access tier, encryption scope, immutability policy, or legal hold, so none of them
/// changes. `ServerEncrypted` is the exception: Azure answers true, and Azure Double keeps blobs in
/// memory and doesn't encrypt them.
const CONTAINER_DEFAULTS: [(&str, &str); 7] = [
    ("LeaseStatus", "unlocked"),
    ("LeaseState", "available"),
    ("DefaultEncryptionScope", "$account-encryption-key"),
    ("DenyEncryptionScopeOverride", "false"),
    ("HasImmutabilityPolicy", "false"),
    ("HasLegalHold", "false"),
    ("ImmutableStorageWithVersioningEnabled", "false"),
];
const BLOB_DEFAULTS: [(&str, &str); 5] = [
    ("AccessTier", "Hot"),
    ("AccessTierInferred", "true"),
    ("LeaseStatus", "unlocked"),
    ("LeaseState", "available"),
    ("ServerEncrypted", "false"),
];
/// Starts a marker that carries its name percent-encoded.
const ENCODED_MARKER: &str = "encoded:";

routes! {
    /// A request for an account's containers, for one container, or for a blob. A route is a method
    /// and a path, and [`operation`] reads the query to select the operation.
    ///
    /// A blob name may hold `/`, which clients send unescaped, and a route segment captures no `/`.
    /// So `Blob`, `Blob2`, `Blob3`, and `Blob4` match a name of one to four path segments.
    ///
    /// No operation here uses POST. The POST routes make one, such as a blob batch, a blob query,
    /// or a user delegation key request, answer as not emulated instead of as a method not allowed.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum BlobRoute<'a> on Blob {
        #[route(GET, "/{account}", operation = "Service_ListContainersSegment")]
        Containers { account } = "containers",
        #[route(GET, "/{account}/")]
        ContainersSlash { account } = "containers-slash",
        #[route(PUT, "/{account}/{container}", operation = "Container_Create")]
        #[route(DELETE, "/{account}/{container}", operation = "Container_Delete")]
        #[route(GET, "/{account}/{container}", operation = "Container_ListBlobFlatSegment")]
        Container { account, container } = "container",
        #[route(PUT, "/{account}/{container}/{blob}", operation = "BlockBlob_Upload")]
        #[route(GET, "/{account}/{container}/{blob}", operation = "Blob_Download")]
        #[route(HEAD, "/{account}/{container}/{blob}", operation = "Blob_GetProperties")]
        #[route(DELETE, "/{account}/{container}/{blob}", operation = "Blob_Delete")]
        #[route(POST, "/{account}/{container}/{blob}")]
        Blob { account, container, blob } = "blob",
        #[route(POST, "/{account}")]
        ContainersPost { account } = "containers-post",
        #[route(POST, "/{account}/")]
        ContainersPostSlash { account } = "containers-post-slash",
        #[route(POST, "/{account}/{container}")]
        ContainerPost { account, container } = "container-post",
        #[route(POST, "/{account}/{container}/{blob1}/{blob}")]
        #[route(PUT, "/{account}/{container}/{blob1}/{blob}")]
        #[route(GET, "/{account}/{container}/{blob1}/{blob}")]
        #[route(HEAD, "/{account}/{container}/{blob1}/{blob}")]
        #[route(DELETE, "/{account}/{container}/{blob1}/{blob}")]
        Blob2 { account, container, blob1, blob } = "blob-2",
        #[route(POST, "/{account}/{container}/{blob1}/{blob2}/{blob}")]
        #[route(PUT, "/{account}/{container}/{blob1}/{blob2}/{blob}")]
        #[route(GET, "/{account}/{container}/{blob1}/{blob2}/{blob}")]
        #[route(HEAD, "/{account}/{container}/{blob1}/{blob2}/{blob}")]
        #[route(DELETE, "/{account}/{container}/{blob1}/{blob2}/{blob}")]
        Blob3 { account, container, blob1, blob2, blob } = "blob-3",
        #[route(POST, "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}")]
        #[route(PUT, "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}")]
        #[route(GET, "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}")]
        #[route(HEAD, "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}")]
        #[route(DELETE, "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}")]
        Blob4 { account, container, blob1, blob2, blob3, blob } = "blob-4",
    }
}

/// The action that `route`, `method`, and `query` select and the query parameters it accepts
/// besides `timeout`, or `None` when Azure Double doesn't emulate the request.
fn operation(
    route: BlobRoute<'_>,
    method: &Method,
    query: &Query,
) -> Option<(&'static str, &'static [&'static str])> {
    let (action, restype, component, parameters): (_, _, _, &'static [&'static str]) = match route {
        BlobRoute::Containers { .. } | BlobRoute::ContainersSlash { .. } => (
            "list-containers",
            None,
            Some("list"),
            &["comp", "prefix", "marker", "maxresults"],
        ),
        BlobRoute::Container { .. } => match *method {
            Method::PUT => ("create-container", Some("container"), None, &["restype"]),
            Method::DELETE => ("delete-container", Some("container"), None, &["restype"]),
            Method::GET => (
                "list-blobs",
                Some("container"),
                Some("list"),
                &["restype", "comp", "prefix", "marker", "maxresults"],
            ),
            _ => return None,
        },
        BlobRoute::Blob { .. }
        | BlobRoute::Blob2 { .. }
        | BlobRoute::Blob3 { .. }
        | BlobRoute::Blob4 { .. } => match *method {
            Method::PUT => ("upload", None, None, &[]),
            Method::GET => ("download", None, None, &[]),
            Method::HEAD => ("properties", None, None, &[]),
            Method::DELETE => ("delete-blob", None, None, &[]),
            _ => return None,
        },
        BlobRoute::ContainersPost { .. }
        | BlobRoute::ContainersPostSlash { .. }
        | BlobRoute::ContainerPost { .. } => return None,
    };
    let selected = query.get("restype").map(String::as_str) == restype
        && query.get("comp").map(String::as_str) == component;
    selected.then_some((action, parameters))
}

/// The account, the container, and the blob name that `route` captured, percent-decoded. A part
/// that the route doesn't have is empty.
fn captured(route: BlobRoute<'_>) -> [String; 3] {
    let (account, container, blob): (_, _, &[&str]) = match route {
        BlobRoute::Containers { account }
        | BlobRoute::ContainersSlash { account }
        | BlobRoute::ContainersPost { account }
        | BlobRoute::ContainersPostSlash { account } => (account, "", &[]),
        BlobRoute::Container { account, container }
        | BlobRoute::ContainerPost { account, container } => (account, container, &[]),
        BlobRoute::Blob {
            account,
            container,
            blob,
        } => (account, container, &[blob]),
        BlobRoute::Blob2 {
            account,
            container,
            blob1,
            blob,
        } => (account, container, &[blob1, blob]),
        BlobRoute::Blob3 {
            account,
            container,
            blob1,
            blob2,
            blob,
        } => (account, container, &[blob1, blob2, blob]),
        BlobRoute::Blob4 {
            account,
            container,
            blob1,
            blob2,
            blob3,
            blob,
        } => (account, container, &[blob1, blob2, blob3, blob]),
    };
    [account, container, &blob.join("/")].map(resources::decode)
}

pub(super) struct Blobs {
    clock: ServiceClock,
    accounts: Accounts,
}

struct BlobRequest<'a> {
    clock: &'a ServiceClock,
    contents: &'a Contents,
}

/// The stored containers and blobs.
pub(super) struct Contents {
    /// Each account's containers, keyed by the account name, a slash, and the container name.
    containers: Store<Container>,
    /// Each blob, keyed by its container's scope and the blob name.
    blobs: Store<Blob>,
}

#[derive(Clone)]
struct Container {
    modified: SystemTime,
}

#[derive(Clone)]
struct Blob {
    content: Bytes,
    /// The base64 MD5 of the content, which
    /// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response)
    /// computes and later reads return.
    content_md5: String,
    media_type: HeaderValue,
    metadata: Metadata,
    created: SystemTime,
    modified: SystemTime,
}

impl Blobs {
    pub(super) fn new(clock: ServiceClock, accounts: Accounts) -> Self {
        Self { clock, accounts }
    }

    pub(super) fn handle(&self, call: &Call<'_>, route: BlobRoute<'_>) -> Response {
        let mut response = self.answer(call, route);
        // A HEAD answer carries no body, so its error has no Content-Type either: the released
        // client reads the error code from `x-ms-error-code` only when the response names no
        // content type, and otherwise parses the empty body
        // (`StorageRequestFailedDetailsParser.TryParse` in Azure.Storage.Common 12.29.1).
        let status = response.status();
        if call.request.method() == Method::HEAD
            && (status.is_client_error() || status.is_server_error())
        {
            *response.body_mut() = Bytes::new();
            response.headers_mut().remove("content-type");
        }
        response
    }

    /// Completes an answer as Azure sends it, after the response has its `x-ms-request-id`: the
    /// `Server` header, and an error body with the request's ID and the service's time. A refused
    /// Shared Key signature, the one failure with a detail, names no service version and doesn't
    /// return the client's request ID. An error answer to HEAD has no body.
    pub(super) fn finish(&self, call: &Call<'_>, response: &mut Response) {
        let Some(failure) = response.extensions().get::<Failure>().cloned() else {
            set_header(response, "server", SERVER);
            return;
        };
        if failure.detail.is_some() {
            set_header(response, "server", FRONT_END);
            response.headers_mut().remove("x-ms-version");
            response.headers_mut().remove("x-ms-client-request-id");
        } else {
            set_header(response, "server", SERVER);
        }
        // Azure answers HEAD with `Transfer-Encoding: chunked`, which the HTTP library doesn't
        // write for a response without a body.
        if call.request.method() == Method::HEAD {
            return;
        }
        let id = wire::header(response.headers(), "x-ms-request-id").to_owned();
        let mut body = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><Error>".to_owned();
        element(&mut body, "Code", failure.code);
        let message = format!(
            "{}\nRequestId:{id}\nTime:{}",
            failure.message,
            timestamp(self.clock.now())
        );
        text_element(&mut body, "Message", &message);
        if let Some(detail) = &failure.detail {
            text_element(&mut body, "AuthenticationErrorDetail", detail);
        }
        body.push_str("</Error>");
        *response.body_mut() = Bytes::from(body);
    }

    fn answer(&self, call: &Call<'_>, route: BlobRoute<'_>) -> Response {
        let request = call.request;
        let Some(query) = wire::query(request) else {
            return not_modeled(request);
        };
        let Some((action, parameters)) = operation(route, request.method(), &query) else {
            return not_modeled(request);
        };
        if wire::shared_access_signature(request, &query) {
            return not_modeled(request);
        }
        let [account, name, blob_name] = captured(route);
        let incarnation = match self
            .accounts
            .authorize(call, Host::Blob, action, &account, &query)
        {
            Ok(incarnation) => incarnation,
            Err(refused) => return refused,
        };
        if wire::header(request.headers(), "x-ms-version") != API_VERSION {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!("Azure Double emulates Blob Storage only at x-ms-version {API_VERSION}."),
            );
        }
        if query
            .keys()
            .any(|name| name != "timeout" && !parameters.contains(&name.as_str()))
            || !wire::modeled_timeout(&query)
            || request
                .headers()
                .iter()
                .any(|(name, value)| unmodeled(action, name.as_str(), value))
        {
            return not_modeled(request);
        }
        // Azure doesn't allow control characters in blob names. A listing echoes `marker` as it
        // is, so a marker XML can't carry is refused, and every marker a listing returns can.
        let control = |text: &str| text.chars().any(char::is_control);
        if query.get("prefix").is_some_and(|prefix| control(prefix))
            || query.get("marker").is_some_and(|marker| !listable(marker))
            || control(&blob_name)
        {
            return not_modeled(request);
        }
        if let Some(refused) = query
            .get("maxresults")
            .and_then(|value| wire::integer("maxresults", value, 1..=u64::MAX).err())
        {
            return refused;
        }
        let blob = BlobRequest {
            clock: &self.clock,
            contents: &incarnation.blobs,
        };
        if action == "list-containers" {
            return blob.list_containers(call, &account, &query);
        }
        if !valid_name(&name) {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                // Azure spells it this way.
                "The specifed resource name contains invalid characters.",
            );
        }
        let container = format!("{account}/{name}");
        match action {
            "create-container" => blob.create_container(&container),
            "delete-container" => blob.delete_container(&container),
            "list-blobs" => blob.list_blobs(call, &container, &query),
            _ => blob.blob(call, action, &container, &blob_name),
        }
    }
}

impl BlobRequest<'_> {
    fn create_container(&self, key: &str) -> Response {
        let modified = self.clock.now();
        match self.contents.create_container(key, modified) {
            Ok(version) => {
                let mut response = empty(StatusCode::CREATED);
                set_version(&mut response, version, modified);
                response
            }
            Err(_) => error(
                StatusCode::CONFLICT,
                "ContainerAlreadyExists",
                "The specified container already exists.",
            ),
        }
    }

    fn delete_container(&self, key: &str) -> Response {
        if self.contents.delete_container(key) {
            empty(StatusCode::ACCEPTED)
        } else {
            container_missing()
        }
    }

    fn list_containers(&self, call: &Call<'_>, account: &str, query: &Query) -> Response {
        let scope = format!("{account}/");
        let snapshot = self.contents.containers.snapshot();
        let entries = snapshot
            .iter()
            .filter_map(|(key, entry)| Some((key.strip_prefix(&scope)?, entry)));
        let mut body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><EnumerationResults ServiceEndpoint="{}">"#,
            service_endpoint(call, account)
        );
        let page = Page::new(query, entries, &mut body);
        let mut containers = String::new();
        for (name, entry) in page.items {
            let mut body = String::new();
            body.push_str("<Container>");
            element(&mut body, "Name", name);
            body.push_str("<Properties>");
            element(
                &mut body,
                "Last-Modified",
                &httpdate::fmt_http_date(entry.value.modified),
            );
            text_element(&mut body, "Etag", &format!("\"{}\"", etag(entry.version)));
            for (field, value) in CONTAINER_DEFAULTS {
                element(&mut body, field, value);
            }
            body.push_str("</Properties></Container>");
            containers.push_str(&body);
        }
        body.push_str(&group("Containers", &containers));
        page.next.finish(&mut body);
        listing(&body)
    }

    fn list_blobs(&self, call: &Call<'_>, container: &str, query: &Query) -> Response {
        let Some(generation) = self.contents.generation(container) else {
            return container_missing();
        };
        let scope = scope(container, generation);
        let snapshot = self.contents.blobs.snapshot();
        let entries = snapshot
            .iter()
            .filter_map(|(key, entry)| Some((key.strip_prefix(&scope)?, entry)));
        let (account, name) = container.split_once('/').unwrap_or_default();
        let mut body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><EnumerationResults ServiceEndpoint="{}" ContainerName="{name}">"#,
            service_endpoint(call, account)
        );
        let page = Page::new(query, entries, &mut body);
        let mut blobs = String::new();
        for (name, entry) in page.items {
            let blob = &entry.value;
            let mut body = String::new();
            body.push_str("<Blob>");
            encodable_element(&mut body, "Name", name);
            body.push_str("<Properties>");
            // An upload with one of the empty properties is refused, so no blob has one.
            for (field, value) in [
                ("Creation-Time", httpdate::fmt_http_date(blob.created)),
                ("Last-Modified", httpdate::fmt_http_date(blob.modified)),
                ("Etag", etag(entry.version)),
                ("Content-Length", blob.content.len().to_string()),
                (
                    "Content-Type",
                    blob.media_type.to_str().unwrap_or_default().to_owned(),
                ),
                ("Content-Encoding", String::new()),
                ("Content-Language", String::new()),
                ("Content-CRC64", String::new()),
                ("Content-MD5", blob.content_md5.clone()),
                ("Cache-Control", String::new()),
                ("Content-Disposition", String::new()),
                ("BlobType", "BlockBlob".to_owned()),
            ] {
                if value.is_empty() {
                    let _ = write!(body, "<{field} />");
                } else {
                    element(&mut body, field, &value);
                }
            }
            for (field, value) in BLOB_DEFAULTS {
                element(&mut body, field, value);
            }
            body.push_str("</Properties><OrMetadata /></Blob>");
            blobs.push_str(&body);
        }
        body.push_str(&group("Blobs", &blobs));
        page.next.finish(&mut body);
        listing(&body)
    }

    fn blob(&self, call: &Call<'_>, action: &str, container: &str, name: &str) -> Response {
        let request = call.request;
        let Some(generation) = self.contents.generation(container) else {
            return container_missing();
        };
        let key = &format!("{}{name}", scope(container, generation));
        match action {
            "upload" => self.upload(request, container, generation, name),
            "delete-blob" => match self.contents.blobs.delete(key, Precondition::Exists) {
                Ok(_) => {
                    let mut response = empty(StatusCode::ACCEPTED);
                    // Azure Double keeps no deleted blob, as an account without soft delete.
                    set_header(&mut response, "x-ms-delete-type-permanent", "true");
                    response
                }
                Err(_) => blob_missing(),
            },
            _ => {
                let Some(entry) = self.contents.blobs.get(key) else {
                    return blob_missing();
                };
                read(&entry.value, entry.version, action == "download")
            }
        }
    }

    fn upload(
        &self,
        request: &Request,
        container: &str,
        generation: Version,
        name: &str,
    ) -> Response {
        let headers = request.headers();
        if wire::header(headers, "x-ms-blob-type") != "BlockBlob" {
            return not_modeled(request);
        }
        let overwrite = !headers.contains_key("if-none-match");
        let Some(metadata) = wire::metadata(headers) else {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidMetadata",
                "The metadata specified is invalid. It has characters that are not permitted.",
            );
        };
        let content_type = [
            headers.get("x-ms-blob-content-type"),
            headers.get("content-type"),
        ]
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or(HeaderValue::from_static(DEFAULT_CONTENT_TYPE));
        let now = self.clock.now();
        let content_md5 = STANDARD.encode(Md5::digest(request.body()));
        let blob = Blob {
            content_md5: content_md5.clone(),
            content: request.body().clone(),
            media_type: content_type,
            metadata,
            created: now,
            modified: now,
        };
        let precondition = if overwrite {
            Precondition::None
        } else {
            Precondition::Absent
        };
        let Some(stored) = self
            .contents
            .put_blob(container, generation, name, blob, precondition)
        else {
            return container_missing();
        };
        match stored {
            Ok(version) => {
                let mut response = empty(StatusCode::CREATED);
                set_version(&mut response, version, now);
                set_header(&mut response, "content-md5", &content_md5);
                set_header(
                    &mut response,
                    "x-ms-content-crc64",
                    &STANDARD.encode(crc64(request.body()).to_le_bytes()),
                );
                // Azure answers true for every blob. Azure Double keeps blobs in memory and
                // doesn't encrypt them.
                set_header(&mut response, "x-ms-request-server-encrypted", "false");
                response
            }
            Err(_) => error(
                StatusCode::CONFLICT,
                "BlobAlreadyExists",
                "The specified blob already exists.",
            ),
        }
    }
}

impl Contents {
    pub(super) fn new() -> Self {
        Self {
            containers: Store::new(),
            blobs: Store::new(),
        }
    }

    /// The write that created the container at `key`, which identifies its lifetime. Uploads and
    /// deletes act only on the lifetime they read, so neither touches a container created later
    /// with the same name.
    fn generation(&self, key: &str) -> Option<Version> {
        Some(self.containers.get(key)?.version)
    }

    fn create_container(
        &self,
        key: &str,
        modified: SystemTime,
    ) -> Result<Version, PreconditionFailed> {
        self.containers
            .put(key, Container { modified }, Precondition::Absent)
    }

    /// Deletes the container at `key` with its blobs. Returns whether there was one, which is
    /// `false` when another request deleted the container this one read.
    fn delete_container(&self, key: &str) -> bool {
        let Some(generation) = self.generation(key) else {
            return false;
        };
        let deleted = self
            .containers
            .delete(key, Precondition::Matches(generation))
            .is_ok();
        if deleted {
            self.remove_blobs(&scope(key, generation));
        }
        deleted
    }

    /// Stores the blob `name` in the lifetime `generation` of the container at `key`, keeping the
    /// creation time of a blob it replaces. Returns `None`, and keeps nothing, when that lifetime
    /// ended.
    fn put_blob(
        &self,
        key: &str,
        generation: Version,
        name: &str,
        mut blob: Blob,
        precondition: Precondition,
    ) -> Option<Result<Version, PreconditionFailed>> {
        let blob_key = format!("{}{name}", scope(key, generation));
        if let Some(existing) = self.blobs.get(&blob_key) {
            blob.created = existing.value.created;
        }
        let stored = self.blobs.put(&blob_key, blob, precondition);
        // A delete removes the container before its blobs. So when the container is still here,
        // the delete that ends it later also removes this blob.
        if self.generation(key) == Some(generation) {
            return Some(stored);
        }
        if let Ok(version) = stored {
            // The delete's cleanup may have run before this write, so remove it here.
            let _ = self.blobs.delete(&blob_key, Precondition::Matches(version));
        }
        None
    }

    fn remove_blobs(&self, scope: &str) {
        for (key, _) in self.blobs.snapshot().iter() {
            if key.starts_with(scope) {
                let _ = self.blobs.delete(key, Precondition::Exists);
            }
        }
    }
}

/// The key prefix of the blobs in the lifetime `generation` of the container at `key`.
fn scope(key: &str, generation: Version) -> String {
    format!("{key}/{generation}/")
}

/// Whether a listing can carry `text` as it is: XML 1.0 has no U+FFFE or U+FFFF, and control
/// characters are refused.
fn listable(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

/// Percent-encodes every byte of `text` outside the unreserved characters of
/// [RFC 2396](https://www.rfc-editor.org/rfc/rfc2396#section-2.3).
fn percent_encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

/// Writes a listed blob's `Name`, or the `Prefix` a listing echoes. Text that XML can't carry is
/// percent-encoded and marked `Encoded="true"`, as
/// [List Blobs](https://learn.microsoft.com/en-us/rest/api/storageservices/list-blobs#response-body-xml)
/// documents for names.
fn encodable_element(body: &mut String, tag: &str, text: &str) {
    if listable(text) {
        element(body, tag, text);
    } else {
        let _ = write!(
            body,
            r#"<{tag} Encoded="true">{}</{tag}>"#,
            percent_encode(text)
        );
    }
}

/// Whether the header `name` asks `action` for behavior Azure Double doesn't emulate. A request
/// with one is refused, so no range, condition, lease, copy source, checksum, or property is
/// silently ignored.
fn unmodeled(action: &str, name: &str, value: &HeaderValue) -> bool {
    let upload = action == "upload";
    match name {
        "x-ms-version"
        | "x-ms-date"
        | "x-ms-client-request-id"
        | "x-ms-return-client-request-id" => false,
        "x-ms-blob-type" | "x-ms-blob-content-type" => !upload,
        // Only the overwrite check that `If-None-Match: *` makes is emulated.
        "if-none-match" => !(upload && value == "*"),
        "range" => true,
        "content-md5"
        | "content-encoding"
        | "content-language"
        | "content-disposition"
        | "cache-control" => upload,
        _ if name.starts_with("x-ms-meta-") => !upload,
        _ => name.starts_with("x-ms-") || name.starts_with("if-"),
    }
}

/// One page of a listing: the items after `marker` that start with `prefix`, at most
/// `maxresults` of them, and the name the next page starts at.
struct Page<'a, V> {
    items: Vec<(&'a str, V)>,
    next: NextMarker,
}

struct NextMarker(Option<String>);

impl NextMarker {
    fn finish(self, body: &mut String) {
        match self.0 {
            Some(name) if listable(&name) && !name.starts_with(ENCODED_MARKER) => {
                element(body, "NextMarker", &name);
            }
            Some(name) => element(
                body,
                "NextMarker",
                &format!("{ENCODED_MARKER}{}", percent_encode(&name)),
            ),
            None => body.push_str("<NextMarker />"),
        }
        body.push_str("</EnumerationResults>");
    }
}

impl<'a, V> Page<'a, V> {
    /// Selects the page from `entries`, sorted by name, and writes the request's `Prefix`,
    /// `Marker`, and `MaxResults` elements to `body`.
    fn new(query: &Query, entries: impl Iterator<Item = (&'a str, V)>, body: &mut String) -> Self {
        let prefix = query.get("prefix").map_or("", String::as_str);
        let marker = query.get("marker").map_or("", String::as_str);
        let requested = query.get("maxresults").and_then(|value| value.parse().ok());
        for (name, value) in [("Prefix", prefix), ("Marker", marker)] {
            if !value.is_empty() {
                encodable_element(body, name, value);
            }
        }
        if let Some(limit) = requested {
            element(body, "MaxResults", &usize::to_string(&limit));
        }
        let limit = requested
            .filter(|limit| *limit < PAGE_LIMIT)
            .unwrap_or(PAGE_LIMIT);
        let first = marker
            .strip_prefix(ENCODED_MARKER)
            .map_or_else(|| marker.to_owned(), resources::decode);
        let mut items = entries
            .filter(|(name, _)| name.starts_with(prefix) && *name >= first.as_str())
            .take(limit + 1)
            .collect::<Vec<_>>();
        let next = (items.len() > limit).then(|| items.pop().map(|(name, _)| name.to_owned()));
        Self {
            items,
            next: NextMarker(next.flatten()),
        }
    }
}

fn read(blob: &Blob, version: Version, download: bool) -> Response {
    let mut response = empty(StatusCode::OK);
    if download {
        *response.body_mut() = blob.content.clone();
    }
    set_version(&mut response, version, blob.modified);
    set_header(
        &mut response,
        "content-length",
        &blob.content.len().to_string(),
    );
    response
        .headers_mut()
        .insert("content-type", blob.media_type.clone());
    set_header(&mut response, "x-ms-blob-type", "BlockBlob");
    set_header(
        &mut response,
        "x-ms-creation-time",
        &httpdate::fmt_http_date(blob.created),
    );
    set_header(&mut response, "content-md5", &blob.content_md5);
    set_header(&mut response, "accept-ranges", "bytes");
    for (name, value) in [
        ("x-ms-access-tier", "Hot"),
        ("x-ms-access-tier-inferred", "true"),
        ("x-ms-lease-state", "available"),
        ("x-ms-lease-status", "unlocked"),
        ("x-ms-server-encrypted", "false"),
    ] {
        set_header(&mut response, name, value);
    }
    set_metadata(&mut response, &blob.metadata);
    response
}

/// A list, which Azure starts with a byte order mark and sends in chunks, without a length.
fn listing(body: &str) -> Response {
    let mut response = xml(StatusCode::OK, format!("\u{feff}{body}"));
    set_header(&mut response, "transfer-encoding", "chunked");
    response
}

/// A list's items inside `name`, or an empty `name` element as Azure writes a list without items.
fn group(name: &str, items: &str) -> String {
    if items.is_empty() {
        format!("<{name} />")
    } else {
        format!("<{name}>{items}</{name}>")
    }
}

/// The time as an error message gives it, such as `2026-01-02T03:04:05.0000000Z`.
fn timestamp(time: SystemTime) -> String {
    let time = time::OffsetDateTime::from(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:07}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
        time.nanosecond() / 100
    )
}

/// The CRC64 that Blob Storage returns for an upload in `x-ms-content-crc64`: the reflected
/// polynomial `0x9A6C9329AC4BC9B5`, with the register and the result inverted.
fn crc64(content: &[u8]) -> u64 {
    /// The register's change for each value of its low byte.
    const TABLE: [u64; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut register = index as u64;
            let mut bit = 0;
            while bit < 8 {
                register = if register & 1 == 1 {
                    (register >> 1) ^ 0x9A6C_9329_AC4B_C9B5
                } else {
                    register >> 1
                };
                bit += 1;
            }
            table[index] = register;
            index += 1;
        }
        table
    };
    let mut register = u64::MAX;
    for byte in content {
        register = TABLE[usize::from(register.to_le_bytes()[0] ^ byte)] ^ (register >> 8);
    }
    !register
}

/// The opaque entity tag of a stored version, unquoted as listings write it. It has the 15
/// digits of Azure's.
fn etag(version: Version) -> String {
    format!("0x{:015X}", version.get())
}

fn set_version(response: &mut Response, version: Version, modified: SystemTime) {
    set_header(response, "etag", &format!("\"{}\"", etag(version)));
    set_header(
        response,
        "last-modified",
        &httpdate::fmt_http_date(modified),
    );
}

/// The account's address as the client wrote it, which a listing reports: the listener's scheme
/// and the authority of an absolute-form target, or else the request's `Host`. A request with
/// neither gets the listener's own address.
fn service_endpoint(call: &Call<'_>, account: &str) -> String {
    let origin = call.origins.get(Host::Blob).unwrap_or_default();
    let host = match call.request.uri().authority() {
        Some(authority) => authority.as_str(),
        None => wire::header(call.request.headers(), "host"),
    };
    let address = match origin.split_once("://") {
        Some((scheme, _)) if !host.is_empty() => format!("{scheme}://{host}/"),
        _ => origin.to_owned(),
    };
    let mut text = String::new();
    wire::escape(&mut text, &format!("{address}{account}/"));
    text
}

fn container_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ContainerNotFound",
        "The specified container does not exist.",
    )
}

fn blob_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "BlobNotFound",
        "The specified blob does not exist.",
    )
}

fn not_modeled(request: &Request) -> Response {
    wire::not_modeled("Blob Storage", request)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    const CONTAINER: &str = "account/photos";

    type Hook = Box<dyn FnOnce()>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// The stores' yield point: runs the armed request once, at the first point reached.
    fn interleave() {
        if let Some(then) = HOOK.with(|hook| hook.borrow_mut().take()) {
            then();
        }
    }

    /// Runs `then` at the next yield point of either store.
    fn arm(then: impl FnOnce() + 'static) {
        HOOK.with(|hook| *hook.borrow_mut() = Some(Box::new(then)));
    }

    fn contents() -> Rc<Contents> {
        Rc::new(Contents {
            containers: Store::with_yield_point(interleave),
            blobs: Store::with_yield_point(interleave),
        })
    }

    fn blob() -> Blob {
        Blob {
            content_md5: String::new(),
            content: Bytes::new(),
            media_type: HeaderValue::from_static(DEFAULT_CONTENT_TYPE),
            metadata: Metadata::new(),
            created: SystemTime::UNIX_EPOCH,
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    fn create(contents: &Contents) -> Version {
        contents
            .create_container(CONTAINER, SystemTime::UNIX_EPOCH)
            .expect("create the container")
    }

    fn upload(contents: &Contents, generation: Version, name: &str) -> bool {
        contents
            .put_blob(CONTAINER, generation, name, blob(), Precondition::None)
            .is_some_and(|stored| stored.is_ok())
    }

    fn stored(contents: &Contents) -> Vec<String> {
        let snapshot = contents.blobs.snapshot();
        snapshot.iter().map(|(key, _)| key.to_owned()).collect()
    }

    #[test]
    fn an_upload_that_ends_after_its_container_is_deleted_keeps_nothing() {
        let contents = contents();
        let generation = create(&contents);
        // The delete and its cleanup run between the upload's read of the container and its write.
        let deleting = Rc::clone(&contents);
        arm(move || assert!(deleting.delete_container(CONTAINER)));

        assert!(!upload(&contents, generation, "late"));

        assert_eq!(stored(&contents), Vec::<String>::new());
    }

    #[test]
    fn an_upload_that_ends_before_its_container_is_deleted_is_removed_with_it() {
        let contents = contents();
        let generation = create(&contents);
        assert!(upload(&contents, generation, "early"));

        assert!(contents.delete_container(CONTAINER));

        assert_eq!(stored(&contents), Vec::<String>::new());
    }

    #[test]
    fn a_delete_leaves_the_container_that_replaced_the_one_it_read() {
        let contents = contents();
        create(&contents);
        // Between this delete's read and its write, another request deletes the container, and a
        // third creates it again and uploads a blob.
        let other = Rc::clone(&contents);
        arm(move || {
            assert!(other.delete_container(CONTAINER));
            let replacement = create(&other);
            assert!(upload(&other, replacement, "kept"));
        });

        assert!(!contents.delete_container(CONTAINER));

        let replacement = contents.generation(CONTAINER).expect("the replacement");
        assert_eq!(
            stored(&contents),
            [format!("{}kept", scope(CONTAINER, replacement))]
        );
    }

    #[test]
    fn an_upload_for_a_deleted_container_puts_nothing_into_its_replacement() {
        let contents = contents();
        let first = create(&contents);
        assert!(contents.delete_container(CONTAINER));
        create(&contents);

        assert!(!upload(&contents, first, "late"));

        assert_eq!(stored(&contents), Vec::<String>::new());
    }

    #[test]
    fn only_names_xml_cannot_carry_are_listed_encoded() {
        for (name, listed) in [
            ("a b.txt", "<Name>a b.txt</Name>"),
            (
                "dir/a\u{ffff}b c",
                r#"<Name Encoded="true">dir%2Fa%EF%BF%BFb%20c</Name>"#,
            ),
            ("a\u{fffe}b", r#"<Name Encoded="true">a%EF%BF%BEb</Name>"#),
        ] {
            let mut body = String::new();
            encodable_element(&mut body, "Name", name);
            assert_eq!(body, listed);
        }
    }
}
