//! The Blob Storage operations selected from the pinned Blob Storage REST specification: containers
//! and block blobs uploaded in a single request.

use std::fmt::Write as _;
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Request, Response, Route, resources};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest as _, Md5};

use super::accounts::Accounts;
use super::wire::{
    self, Metadata, Query, element, empty, error, parameter, set_header, set_metadata, valid_name,
    xml,
};

pub(super) const API_VERSION: &str = "2026-10-06";
/// The most items a list page holds, which Azure also uses when `maxresults` is absent or larger.
const PAGE_LIMIT: usize = 5000;
/// The content type of a blob uploaded without one, as
/// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#request-headers-all-blob-types)
/// documents.
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
/// Starts a marker that carries its name percent-encoded.
const ENCODED_MARKER: &str = "encoded:";

/// The routes of a blob whose name holds this many path segments at most. A blob name may hold
/// `/`, which clients send unescaped, and a route segment captures no `/`.
const BLOB_ROUTES: [(&str, &str); 4] = [
    ("blob", "/{account}/{container}/{blob}"),
    ("blob-2", "/{account}/{container}/{blob1}/{blob}"),
    ("blob-3", "/{account}/{container}/{blob1}/{blob2}/{blob}"),
    (
        "blob-4",
        "/{account}/{container}/{blob1}/{blob2}/{blob3}/{blob}",
    ),
];

pub(super) fn routes() -> Vec<Route> {
    // The router matches paths and methods; the handler selects the query-based overload.
    let mut routes = vec![
        Route {
            id: "containers",
            host: Host::Blob,
            method: Method::GET,
            path: "/{account}",
            operation: Some("Service_ListContainersSegment"),
        },
        Route {
            id: "containers-slash",
            host: Host::Blob,
            method: Method::GET,
            path: "/{account}/",
            operation: None,
        },
        Route {
            id: "container",
            host: Host::Blob,
            method: Method::PUT,
            path: "/{account}/{container}",
            operation: Some("Container_Create"),
        },
        Route {
            id: "container",
            host: Host::Blob,
            method: Method::DELETE,
            path: "/{account}/{container}",
            operation: Some("Container_Delete"),
        },
        Route {
            id: "container",
            host: Host::Blob,
            method: Method::GET,
            path: "/{account}/{container}",
            operation: Some("Container_ListBlobFlatSegment"),
        },
        Route {
            id: "blob",
            host: Host::Blob,
            method: Method::PUT,
            path: "/{account}/{container}/{blob}",
            operation: Some("BlockBlob_Upload"),
        },
        Route {
            id: "blob",
            host: Host::Blob,
            method: Method::GET,
            path: "/{account}/{container}/{blob}",
            operation: Some("Blob_Download"),
        },
        Route {
            id: "blob",
            host: Host::Blob,
            method: Method::HEAD,
            path: "/{account}/{container}/{blob}",
            operation: Some("Blob_GetProperties"),
        },
        Route {
            id: "blob",
            host: Host::Blob,
            method: Method::DELETE,
            path: "/{account}/{container}/{blob}",
            operation: Some("Blob_Delete"),
        },
    ];
    // No operation here uses POST. These routes make one, such as a blob batch, a blob query, or
    // a user delegation key request, answer as not emulated instead of as a method not allowed.
    let posted = [
        ("containers-post", "/{account}"),
        ("containers-post-slash", "/{account}/"),
        ("container-post", "/{account}/{container}"),
    ];
    for (id, path) in posted.into_iter().chain(BLOB_ROUTES) {
        routes.push(Route {
            id,
            host: Host::Blob,
            method: Method::POST,
            path,
            operation: None,
        });
    }
    for (id, path) in &BLOB_ROUTES[1..] {
        for method in [Method::PUT, Method::GET, Method::HEAD, Method::DELETE] {
            routes.push(Route {
                id,
                host: Host::Blob,
                method,
                path,
                operation: None,
            });
        }
    }
    routes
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

    pub(super) fn handle(&self, call: &Call<'_>) -> Response {
        let mut response = self.answer(call);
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

    fn answer(&self, call: &Call<'_>) -> Response {
        let request = call.request;
        let Some(query) = wire::query(request) else {
            return not_modeled(request);
        };
        let restype = query.get("restype").map(String::as_str);
        let component = query.get("comp").map(String::as_str);
        let blob_route = BLOB_ROUTES.iter().any(|(id, _)| *id == call.route);
        let (action, parameters): (&str, &[&str]) =
            match (call.route, request.method(), restype, component) {
                ("containers" | "containers-slash", _, None, Some("list")) => (
                    "list-containers",
                    &["comp", "prefix", "marker", "maxresults"],
                ),
                ("container", &Method::PUT, Some("container"), None) => {
                    ("create-container", &["restype"])
                }
                ("container", &Method::DELETE, Some("container"), None) => {
                    ("delete-container", &["restype"])
                }
                ("container", &Method::GET, Some("container"), Some("list")) => (
                    "list-blobs",
                    &["restype", "comp", "prefix", "marker", "maxresults"],
                ),
                (_, method, None, None) if blob_route => match *method {
                    Method::PUT => ("upload", &[]),
                    Method::GET => ("download", &[]),
                    Method::HEAD => ("properties", &[]),
                    Method::DELETE => ("delete-blob", &[]),
                    _ => return not_modeled(request),
                },
                _ => return not_modeled(request),
            };
        if wire::shared_access_signature(request, &query) {
            return not_modeled(request);
        }
        let account = parameter(call, "account");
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
            || blob_route && control(&blob_name(call))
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
        let name = parameter(call, "container");
        if !valid_name(&name) {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidResourceName",
                "The specified resource name contains invalid characters.",
            );
        }
        let container = format!("{account}/{name}");
        match action {
            "create-container" => blob.create_container(&container),
            "delete-container" => blob.delete_container(&container),
            "list-blobs" => blob.list_blobs(call, &container, &query),
            _ => blob.blob(call, action, &container, &blob_name(call)),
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
        body.push_str("<Containers>");
        for (name, entry) in page.items {
            body.push_str("<Container>");
            element(&mut body, "Name", name);
            body.push_str("<Properties>");
            element(
                &mut body,
                "Last-Modified",
                &httpdate::fmt_http_date(entry.value.modified),
            );
            element(&mut body, "Etag", &etag(entry.version));
            body.push_str("</Properties></Container>");
        }
        body.push_str("</Containers>");
        page.next.finish(&mut body);
        xml(StatusCode::OK, body)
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
        body.push_str("<Blobs>");
        for (name, entry) in page.items {
            let blob = &entry.value;
            body.push_str("<Blob>");
            encodable_element(&mut body, "Name", name);
            body.push_str("<Properties>");
            for (field, value) in [
                ("Creation-Time", httpdate::fmt_http_date(blob.created)),
                ("Last-Modified", httpdate::fmt_http_date(blob.modified)),
                ("Etag", etag(entry.version)),
                ("Content-Length", blob.content.len().to_string()),
                (
                    "Content-Type",
                    blob.media_type.to_str().unwrap_or_default().to_owned(),
                ),
                ("Content-MD5", blob.content_md5.clone()),
                ("BlobType", "BlockBlob".to_owned()),
            ] {
                element(&mut body, field, &value);
            }
            body.push_str("</Properties></Blob>");
        }
        body.push_str("</Blobs>");
        page.next.finish(&mut body);
        xml(StatusCode::OK, body)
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
                Ok(_) => empty(StatusCode::ACCEPTED),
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
                // Azure Double keeps blobs in memory and doesn't encrypt them.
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
    set_metadata(&mut response, &blob.metadata);
    response
}

/// The blob name a blob route captured: its segments, decoded, joined with `/`.
fn blob_name(call: &Call<'_>) -> String {
    call.params
        .iter()
        .filter(|(name, _)| name.starts_with("blob"))
        .map(|(name, _)| parameter(call, name))
        .collect::<Vec<_>>()
        .join("/")
}

/// The opaque entity tag of a stored version, unquoted as listings write it.
fn etag(version: Version) -> String {
    format!("0x{:016X}", version.get())
}

fn set_version(response: &mut Response, version: Version, modified: SystemTime) {
    set_header(response, "etag", &format!("\"{}\"", etag(version)));
    set_header(
        response,
        "last-modified",
        &httpdate::fmt_http_date(modified),
    );
}

/// The account's address on the listener that received `call`, which a listing reports.
fn service_endpoint(call: &Call<'_>, account: &str) -> String {
    let origin = call
        .origins
        .get(Host::Blob)
        .map_or_else(String::new, str::to_owned);
    let mut text = String::new();
    wire::escape(&mut text, &format!("{origin}{account}/"));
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
