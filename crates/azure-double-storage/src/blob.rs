//! The Blob Storage operations selected from the pinned Blob Storage REST specification: containers
//! and block blobs uploaded in a single request.

use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{Bytes, Call, Host, Request, Response, Route};
use azure_double_state::{Precondition, Store, Version};

use super::accounts::Accounts;
use super::wire::{
    self, Metadata, Query, element, empty, error, parameter, set_header, set_metadata, valid_name,
    xml,
};

const API_VERSION: &str = "2026-10-06";
/// The most items a list page holds, which Azure also uses when `maxresults` is absent or larger.
const PAGE_LIMIT: usize = 5000;
/// The content type of a blob uploaded without one, as
/// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#request-headers-all-blob-types)
/// documents.
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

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
    contents: Contents,
}

/// The stored containers and blobs.
struct Contents {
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
    media_type: HeaderValue,
    metadata: Metadata,
    created: SystemTime,
    modified: SystemTime,
}

impl Blobs {
    pub(super) fn new(clock: ServiceClock, accounts: Accounts) -> Self {
        Self {
            clock,
            accounts,
            contents: Contents::new(),
        }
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
                    _ => ("delete-blob", &[]),
                },
                _ => return not_modeled(request),
            };
        let account = parameter(call, "account");
        if let Some(refused) = self
            .accounts
            .authorize(call, Host::Blob, action, &account, &query)
        {
            return refused;
        }
        if wire::header(request.headers(), "x-ms-version") != API_VERSION {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!("Azure Double emulates Blob Storage only at x-ms-version {API_VERSION}."),
            );
        }
        if query
            .keys()
            .any(|name| !parameters.contains(&name.as_str()))
            || request
                .headers()
                .iter()
                .any(|(name, value)| unmodeled(action, name.as_str(), value))
        {
            return not_modeled(request);
        }
        if !query
            .iter()
            .all(|(name, value)| !matches!(name.as_str(), "prefix" | "marker") || listable(value))
            || blob_route && !listable(&blob_name(call))
        {
            return not_modeled(request);
        }
        if let Some(refused) = query
            .get("maxresults")
            .and_then(|value| refuse_limit(value))
        {
            return refused;
        }
        if action == "list-containers" {
            return self.list_containers(call, &account, &query);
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
            "create-container" => self.create_container(&container),
            "delete-container" => self.delete_container(&container),
            "list-blobs" => self.list_blobs(call, &container, &query),
            _ => self.blob(call, action, &container, &blob_name(call)),
        }
    }

    fn create_container(&self, key: &str) -> Response {
        let container = Container {
            modified: self.clock.now(),
        };
        match self
            .contents
            .containers
            .put(key, container.clone(), Precondition::Absent)
        {
            Ok(version) => {
                let mut response = empty(StatusCode::CREATED);
                set_version(&mut response, version, container.modified);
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
        let Some(scope) = self.contents.scope(key) else {
            return container_missing();
        };
        if self
            .contents
            .containers
            .delete(key, Precondition::Exists)
            .is_err()
        {
            return container_missing();
        }
        self.contents.remove_blobs(&scope);
        empty(StatusCode::ACCEPTED)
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
        let Some(scope) = self.contents.scope(container) else {
            return container_missing();
        };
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
            element(&mut body, "Name", name);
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
        let Some(scope) = self.contents.scope(container) else {
            return container_missing();
        };
        let key = &format!("{scope}{name}");
        match action {
            "upload" => self.upload(request, key),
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

    fn upload(&self, request: &Request, key: &str) -> Response {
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
        let created = self
            .contents
            .blobs
            .get(key)
            .map_or(now, |existing| existing.value.created);
        let blob = Blob {
            content: request.body().clone(),
            media_type: content_type,
            metadata,
            created,
            modified: now,
        };
        let precondition = if overwrite {
            Precondition::None
        } else {
            Precondition::Absent
        };
        match self.contents.blobs.put(key, blob, precondition) {
            Ok(version) => {
                let mut response = empty(StatusCode::CREATED);
                set_version(&mut response, version, now);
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
    fn new() -> Self {
        Self {
            containers: Store::new(),
            blobs: Store::new(),
        }
    }

    /// The key prefix of the blobs of the container stored at `key`. It names the write that
    /// created the container, so a write that started before a delete can't put a blob into a
    /// container created later with the same name.
    fn scope(&self, key: &str) -> Option<String> {
        let version = self.containers.get(key)?.version;
        Some(format!("{key}/{version}/"))
    }

    fn remove_blobs(&self, scope: &str) {
        for (key, _) in self.blobs.snapshot().iter() {
            if key.starts_with(scope) {
                let _ = self.blobs.delete(key, Precondition::Exists);
            }
        }
    }
}

/// Whether a listing's XML can carry `text` unchanged. Azure percent-encodes other names, which
/// Azure Double doesn't emulate.
fn listable(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}

/// The refusal of a `maxresults` that isn't a positive integer, as the
/// [Blob Storage error codes](https://learn.microsoft.com/en-us/rest/api/storageservices/blob-service-error-codes)
/// and the [common codes](https://learn.microsoft.com/en-us/rest/api/storageservices/common-rest-api-error-codes)
/// name it.
fn refuse_limit(value: &str) -> Option<Response> {
    let code = match value.parse::<i64>() {
        Ok(1..) => return None,
        Ok(_) => "OutOfRangeQueryParameterValue",
        Err(_) => "InvalidQueryParameterValue",
    };
    Some(error(
        StatusCode::BAD_REQUEST,
        code,
        "The maxresults query parameter must be a positive integer.",
    ))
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
            Some(name) => element(body, "NextMarker", &name),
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
                element(body, name, value);
            }
        }
        if let Some(limit) = requested {
            element(body, "MaxResults", &usize::to_string(&limit));
        }
        let limit = requested
            .filter(|limit| *limit < PAGE_LIMIT)
            .unwrap_or(PAGE_LIMIT);
        let mut items = entries
            .filter(|(name, _)| name.starts_with(prefix) && *name >= marker)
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
    use super::*;

    fn container() -> Container {
        Container {
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    fn blob() -> Blob {
        Blob {
            content: Bytes::new(),
            media_type: HeaderValue::from_static(DEFAULT_CONTENT_TYPE),
            metadata: Metadata::new(),
            created: SystemTime::UNIX_EPOCH,
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_recreated_container_shares_no_blob_with_the_deleted_one() {
        let contents = Contents::new();
        let create = || {
            contents
                .containers
                .put("account/photos", container(), Precondition::Absent)
                .expect("create the container");
            contents
                .scope("account/photos")
                .expect("the container's scope")
        };
        let put = |key: String| {
            contents
                .blobs
                .put(&key, blob(), Precondition::None)
                .expect("store a blob");
        };

        // An upload reads the first container's scope, and its write lands after the delete and
        // the next create.
        let first = create();
        contents
            .containers
            .delete("account/photos", Precondition::Exists)
            .expect("delete the container");
        let second = create();
        put(format!("{first}late"));
        put(format!("{second}new"));

        assert_ne!(first, second);
        let blobs = contents.blobs.snapshot();
        let visible = blobs
            .iter()
            .filter(|(key, _)| key.starts_with(&second))
            .count();
        assert_eq!(visible, 1);
        // The delete's cleanup of the first container leaves the new blob.
        contents.remove_blobs(&first);
        assert!(contents.blobs.get(&format!("{second}new")).is_some());
        assert!(contents.blobs.get(&format!("{first}late")).is_none());
    }
}
