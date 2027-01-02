//! The Blob Storage operations selected from the pinned Blob Storage REST specification: containers
//! and block blobs uploaded in a single request or as blocks, their metadata and content properties,
//! and ranged reads.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::SystemTime;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::{HeaderMap, HeaderValue, Method, StatusCode};
use azure_double_provider::routes::RouteId;
use azure_double_provider::{Bytes, Call, Host, Request, Response, resources, routes};
use azure_double_state::{Precondition, PreconditionFailed, Store, Version, Versioned};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest as _, Md5};

use super::accounts::Accounts;
use super::blocks::{self, Block};
use super::sas::ServiceSas;
use super::wire::{
    self, DECLARATION, Metadata, Query, element, empty, error, set_header, set_metadata,
    text_element, valid_name,
};

/// The service versions that released clients send: `Azure.Storage.Blobs` 12.30.2 and
/// `@azure/storage-blob` 12.34.0 send `2026-10-06`, and `@azure/storage-blob` 12.31.0, which
/// `@actions/cache` 6.3.0 requires, sends `2026-02-06`.
pub(super) const API_VERSIONS: [&str; 2] = ["2026-02-06", "2026-10-06"];
/// The most items a list page holds, which Azure also uses when `maxresults` is absent or larger.
const PAGE_LIMIT: usize = 5000;
/// The content type of a blob uploaded without one, as
/// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#request-headers-all-blob-types)
/// documents.
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
/// The `Server` header of an answer from Blob Storage.
const SERVER: &str = "Windows-Azure-Blob/1.0 Microsoft-HTTPAPI/2.0";
/// What Azure answers for each container and blob of a new account. Azure Double emulates no
/// lease, access tier, encryption scope, immutability policy, or legal hold, so none of them
/// changes. `ServerEncrypted` is the exception: Azure answers true, and Azure Double keeps blobs in
/// memory and doesn't encrypt them.
const CONTAINER_DEFAULTS: [(&str, &str, &str); 7] = [
    ("LeaseStatus", "x-ms-lease-status", "unlocked"),
    ("LeaseState", "x-ms-lease-state", "available"),
    (
        "DefaultEncryptionScope",
        "x-ms-default-encryption-scope",
        "$account-encryption-key",
    ),
    (
        "DenyEncryptionScopeOverride",
        "x-ms-deny-encryption-scope-override",
        "false",
    ),
    (
        "HasImmutabilityPolicy",
        "x-ms-has-immutability-policy",
        "false",
    ),
    ("HasLegalHold", "x-ms-has-legal-hold", "false"),
    (
        "ImmutableStorageWithVersioningEnabled",
        "x-ms-immutable-storage-with-versioning-enabled",
        "false",
    ),
];
/// The blob properties that
/// [Set Blob Properties](https://learn.microsoft.com/en-us/rest/api/storageservices/set-blob-properties)
/// sets, each by the response header that returns it. A request sets one with `x-ms-blob-` before
/// that name, and clears each one that it leaves out.
const CONTENT_PROPERTIES: [&str; 6] = [
    "content-type",
    "content-encoding",
    "content-language",
    "content-md5",
    "cache-control",
    "content-disposition",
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
        #[route(GET, "/{account}/{container}", operation = "Container_GetProperties")]
        #[route(HEAD, "/{account}/{container}")]
        #[route(PUT, "/{account}/{container}", operation = "Container_SetMetadata")]
        Container { account, container } = "container",
        #[route(PUT, "/{account}/{container}/{blob}", operation = "BlockBlob_Upload")]
        #[route(PUT, "/{account}/{container}/{blob}", operation = "BlockBlob_StageBlock")]
        #[route(PUT, "/{account}/{container}/{blob}", operation = "BlockBlob_CommitBlockList")]
        #[route(PUT, "/{account}/{container}/{blob}", operation = "Blob_SetHTTPHeaders")]
        #[route(PUT, "/{account}/{container}/{blob}", operation = "Blob_SetMetadata")]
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

/// The largest body, in bytes, of an upload to a blob. `@azure/storage-blob` sends up to this size
/// in one request unless its caller sets `maxSingleShotSize`. Azure accepts larger uploads.
pub(super) const UPLOAD_LIMIT: usize = 256 * 1024 * 1024;

/// Whether `route` is the address of a blob, which receives Put Blob and Put Block.
pub(super) fn takes_uploads(route: RouteId) -> bool {
    let (account, container, blob) = ("", "", "");
    let (blob1, blob2, blob3) = ("", "", "");
    [
        BlobRoute::Blob {
            account,
            container,
            blob,
        },
        BlobRoute::Blob2 {
            account,
            container,
            blob1,
            blob,
        },
        BlobRoute::Blob3 {
            account,
            container,
            blob1,
            blob2,
            blob,
        },
        BlobRoute::Blob4 {
            account,
            container,
            blob1,
            blob2,
            blob3,
            blob,
        },
    ]
    .iter()
    .any(|upload| upload.id() == route)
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
        BlobRoute::Container { .. } => {
            let (action, component, parameters): (_, _, &'static [&'static str]) =
                match (method, query.get("comp").map(String::as_str)) {
                    (&Method::PUT, None) => ("create-container", None, &["restype"]),
                    (&Method::PUT, Some("metadata")) => (
                        "set-container-metadata",
                        Some("metadata"),
                        &["restype", "comp"],
                    ),
                    (&Method::DELETE, _) => ("delete-container", None, &["restype"]),
                    (&Method::GET, Some("list")) => (
                        "list-blobs",
                        Some("list"),
                        &["restype", "comp", "prefix", "marker", "maxresults"],
                    ),
                    (&Method::GET | &Method::HEAD, None) => ("get-container", None, &["restype"]),
                    (&Method::GET | &Method::HEAD, Some("metadata")) => (
                        "get-container-metadata",
                        Some("metadata"),
                        &["restype", "comp"],
                    ),
                    _ => return None,
                };
            (action, Some("container"), component, parameters)
        }
        BlobRoute::Blob { .. }
        | BlobRoute::Blob2 { .. }
        | BlobRoute::Blob3 { .. }
        | BlobRoute::Blob4 { .. } => match (method, query.get("comp").map(String::as_str)) {
            (&Method::PUT, Some("properties")) => {
                ("set-blob-properties", None, Some("properties"), &["comp"])
            }
            (&Method::PUT, Some("metadata")) => {
                ("set-blob-metadata", None, Some("metadata"), &["comp"])
            }
            (&Method::PUT, Some("block")) => {
                ("stage-block", None, Some("block"), &["comp", "blockid"])
            }
            (&Method::PUT, Some("blocklist")) => {
                ("commit-block-list", None, Some("blocklist"), &["comp"])
            }
            (&Method::PUT, _) => ("upload", None, None, &[]),
            (&Method::GET, _) => ("download", None, None, &[]),
            (&Method::HEAD, _) => ("properties", None, None, &[]),
            (&Method::DELETE, _) => ("delete-blob", None, None, &[]),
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
    /// Whether the request may replace a blob.
    overwrites: bool,
}

/// The stored containers and blobs.
pub(super) struct Contents {
    /// Each account's containers, keyed by the account name, a slash, and the container name.
    containers: Store<Container>,
    /// Each blob with its staged blocks, keyed by its container's scope and the blob name.
    blobs: Store<Stored>,
}

#[derive(Clone)]
struct Container {
    modified: SystemTime,
    metadata: Metadata,
    /// The version of the write that created the container, once a later write replaced it.
    created_by: Option<Version>,
}

/// What one name in a container holds. One entry has both the blob and its staged blocks, so every
/// change to them is one write.
struct Stored {
    /// The blob that requests read, or `None` while the name has only staged blocks.
    blob: Option<Blob>,
    /// The version of the write that stored `blob`, or `None` when that write stored this entry.
    /// Staging a block doesn't change the blob's entity tag.
    version: Option<Version>,
    staged: Vec<Block>,
}

#[derive(Clone)]
struct Blob {
    content: Bytes,
    /// The [`CONTENT_PROPERTIES`] that the blob has. An upload sets its content type, and the
    /// base64 MD5 of its content, which
    /// [Put Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/put-blob#response)
    /// computes. A blob made from a block list has no MD5.
    properties: BTreeMap<&'static str, HeaderValue>,
    /// The blocks that make the content, or `None` for a blob uploaded in a single request.
    blocks: Option<Vec<Block>>,
    metadata: Metadata,
    created: SystemTime,
    modified: SystemTime,
}

impl Stored {
    /// The entry that a write of `blob` stores, which keeps no staged block.
    fn written(blob: Blob) -> Self {
        Self {
            blob: Some(blob),
            version: None,
            staged: Vec::new(),
        }
    }

    /// The entry that staging `block` stores, which keeps the blob in `entry` and its version.
    fn with_block(entry: Option<&Versioned<Self>>, block: &Block) -> Result<Self, Response> {
        let existing = entry.and_then(current);
        Ok(Self {
            staged: blocks::stage(entry.map_or(&[], |entry| &entry.value.staged), block)?,
            blob: existing.map(|(blob, _)| blob.clone()),
            version: existing.map(|(_, version)| version),
        })
    }
}

/// The blob in `entry` and the version that its entity tag names.
fn current(entry: &Versioned<Stored>) -> Option<(&Blob, Version)> {
    let blob = entry.value.blob.as_ref()?;
    Some((blob, entry.value.version.unwrap_or(entry.version)))
}

impl Blob {
    /// The property that the response header `name` returns, or an empty text without it.
    fn property(&self, name: &str) -> String {
        let value = self.properties.get(name);
        value
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    }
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

    /// Completes an answer as Azure sends it, after the response has its `x-ms-request-id`.
    pub(super) fn finish(&self, call: &Call<'_>, response: &mut Response) {
        wire::finish(call, response, SERVER, self.clock.now());
    }

    fn answer(&self, call: &Call<'_>, route: BlobRoute<'_>) -> Response {
        let request = call.request;
        let Some(query) = wire::query(request) else {
            return not_modeled(request);
        };
        let Some((action, parameters)) = operation(route, request.method(), &query) else {
            return not_modeled(request);
        };
        if !wire::shared_access_signature(request, &query) {
            return self.serve(call, route, (action, parameters), &query, None);
        }
        // Only an account signature, which Azure Double doesn't emulate, lists containers.
        let Some(sas) =
            ServiceSas::parse(&query, parameters).filter(|_| action != "list-containers")
        else {
            return not_modeled(request);
        };
        let mut response = self.serve(call, route, (action, parameters), &query, Some(&sas));
        if !request.headers().contains_key("x-ms-version") {
            set_header(&mut response, "x-ms-version", sas.version());
        }
        if matches!(action, "download" | "properties") && response.status().is_success() {
            sas.override_headers(&mut response);
        }
        response
    }

    /// Authorizes the request with `sas`, or with its `Authorization` header when there is none,
    /// and answers it.
    fn serve(
        &self,
        call: &Call<'_>,
        route: BlobRoute<'_>,
        (action, parameters): (&str, &[&str]),
        query: &Query,
        sas: Option<&ServiceSas<'_>>,
    ) -> Response {
        let request = call.request;
        let [account, name, blob_name] = captured(route);
        let authorized = match sas {
            Some(sas) => self.accounts.authorize_signed(
                call,
                action,
                [&account, &name, &blob_name],
                sas,
                self.clock.now(),
            ),
            None => self
                .accounts
                .authorize(call, Host::Blob, action, &account, query),
        };
        let incarnation = match authorized {
            Ok(incarnation) => incarnation,
            Err(refused) => return refused,
        };
        // A signature's version, which was checked, is the request's when no header names one.
        // https://learn.microsoft.com/en-us/rest/api/storageservices/versioning-for-the-azure-storage-services
        let signed_version = sas.is_some() && !request.headers().contains_key("x-ms-version");
        if !signed_version
            && !API_VERSIONS.contains(&wire::header(request.headers(), "x-ms-version"))
        {
            return error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!(
                    "Azure Double emulates Blob Storage only at x-ms-version {}.",
                    API_VERSIONS.join(" or ")
                ),
            );
        }
        // `ServiceSas::parse` checked the parameters of a request with a signature.
        if (sas.is_none()
            && query
                .keys()
                .any(|name| name != "timeout" && !parameters.contains(&name.as_str())))
            || !wire::modeled_timeout(query)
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
            overwrites: sas.is_none_or(ServiceSas::overwrites),
        };
        if action == "list-containers" {
            return blob.list_containers(call, &account, query);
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
            "create-container" => blob.create_container(request, &container),
            "get-container" => blob.get_container(&container, true),
            "get-container-metadata" => blob.get_container(&container, false),
            "set-container-metadata" => blob.set_container_metadata(request, &container),
            "delete-container" => blob.delete_container(&container),
            "list-blobs" => blob.list_blobs(call, &container, query),
            "stage-block" => blob.stage_block(request, query, &container, &blob_name),
            "commit-block-list" => blob.commit_block_list(request, &container, &blob_name),
            _ => blob.blob(request, action, &container, &blob_name),
        }
    }
}

impl BlobRequest<'_> {
    fn create_container(&self, request: &Request, key: &str) -> Response {
        let Some(metadata) = wire::metadata(request.headers()) else {
            return invalid_metadata();
        };
        let modified = self.clock.now();
        match self.contents.create_container(key, modified, metadata) {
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

    /// The container's metadata and entity tag, and with `properties` its system properties.
    fn get_container(&self, key: &str, properties: bool) -> Response {
        let Some(entry) = self.contents.containers.get(key) else {
            return container_missing();
        };
        let mut response = empty(StatusCode::OK);
        set_version(&mut response, entry.version, entry.value.modified);
        set_metadata(&mut response, &entry.value.metadata);
        if properties {
            for (_, header, value) in CONTAINER_DEFAULTS {
                set_header(&mut response, header, value);
            }
        }
        response
    }

    fn set_container_metadata(&self, request: &Request, key: &str) -> Response {
        let Some(metadata) = wire::metadata(request.headers()) else {
            return invalid_metadata();
        };
        let containers = &self.contents.containers;
        // Another write between the read and the write makes this one read again.
        while let Some(entry) = containers.get(key) {
            let modified = self.clock.now();
            let container = Container {
                modified,
                metadata: metadata.clone(),
                created_by: Some(lifetime(&entry)),
            };
            if let Ok(version) =
                containers.put(key, container, Precondition::Matches(entry.version))
            {
                let mut response = empty(StatusCode::OK);
                set_version(&mut response, version, modified);
                return response;
            }
        }
        container_missing()
    }

    /// Applies `change` to the blob at `key` as a write to it, and answers 200 with its new
    /// entity tag. The staged blocks stay.
    fn change_blob(&self, key: &str, change: impl Fn(&mut Blob)) -> Response {
        let blobs = &self.contents.blobs;
        while let Some(entry) = blobs.get(key) {
            let Some((blob, _)) = current(&entry) else {
                break;
            };
            let mut blob = blob.clone();
            change(&mut blob);
            let modified = self.clock.now();
            blob.modified = modified;
            let changed = Stored {
                staged: entry.value.staged.clone(),
                ..Stored::written(blob)
            };
            if let Ok(version) = blobs.put(key, changed, Precondition::Matches(entry.version)) {
                let mut response = empty(StatusCode::OK);
                set_version(&mut response, version, modified);
                return response;
            }
        }
        blob_missing()
    }

    fn set_blob_metadata(&self, request: &Request, key: &str) -> Response {
        let Some(metadata) = wire::metadata(request.headers()) else {
            return invalid_metadata();
        };
        let mut response = self.change_blob(key, |blob| blob.metadata.clone_from(&metadata));
        if response.status() == StatusCode::OK {
            set_header(&mut response, "x-ms-request-server-encrypted", "false");
        }
        response
    }

    fn set_blob_properties(&self, request: &Request, key: &str) -> Response {
        let properties: BTreeMap<_, _> = CONTENT_PROPERTIES
            .into_iter()
            .filter_map(|name| {
                let value = request.headers().get(format!("x-ms-blob-{name}"))?;
                (!value.is_empty()).then(|| (name, value.clone()))
            })
            .collect();
        let md5_is_invalid = properties.get("content-md5").is_some_and(|value| {
            !STANDARD
                .decode(value)
                .is_ok_and(|digest| digest.len() == 16)
        });
        if md5_is_invalid {
            return error(
                StatusCode::BAD_REQUEST,
                "InvalidMd5",
                "The MD5 value specified in the request is invalid. The MD5 value must be 128 bits and Base64-encoded.",
            );
        }
        self.change_blob(key, |blob| blob.properties.clone_from(&properties))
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
            r#"{DECLARATION}<EnumerationResults ServiceEndpoint="{}">"#,
            wire::service_endpoint(call, Host::Blob, account)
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
            for (field, _, value) in CONTAINER_DEFAULTS {
                element(&mut body, field, value);
            }
            body.push_str("</Properties></Container>");
            containers.push_str(&body);
        }
        body.push_str(&wire::group("Containers", &containers));
        page.next.finish(&mut body);
        wire::listing(StatusCode::OK, &body)
    }

    fn list_blobs(&self, call: &Call<'_>, container: &str, query: &Query) -> Response {
        let Some(generation) = self.contents.generation(container) else {
            return container_missing();
        };
        let scope = scope(container, generation);
        let snapshot = self.contents.blobs.snapshot();
        let entries = snapshot
            .iter()
            .filter_map(|(key, entry)| Some((key.strip_prefix(&scope)?, current(entry)?)));
        let (account, name) = container.split_once('/').unwrap_or_default();
        let mut body = format!(
            r#"{DECLARATION}<EnumerationResults ServiceEndpoint="{}" ContainerName="{name}">"#,
            wire::service_endpoint(call, Host::Blob, account)
        );
        let page = Page::new(query, entries, &mut body);
        let mut blobs = String::new();
        for (name, (blob, version)) in page.items {
            let mut body = String::new();
            body.push_str("<Blob>");
            encodable_element(&mut body, "Name", name);
            body.push_str("<Properties>");
            for (field, value) in [
                ("Creation-Time", httpdate::fmt_http_date(blob.created)),
                ("Last-Modified", httpdate::fmt_http_date(blob.modified)),
                ("Etag", etag(version)),
                ("Content-Length", blob.content.len().to_string()),
                ("Content-Type", blob.property("content-type")),
                ("Content-Encoding", blob.property("content-encoding")),
                ("Content-Language", blob.property("content-language")),
                ("Content-CRC64", String::new()),
                ("Content-MD5", blob.property("content-md5")),
                ("Cache-Control", blob.property("cache-control")),
                ("Content-Disposition", blob.property("content-disposition")),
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
        body.push_str(&wire::group("Blobs", &blobs));
        page.next.finish(&mut body);
        wire::listing(StatusCode::OK, &body)
    }

    fn blob(&self, request: &Request, action: &str, container: &str, name: &str) -> Response {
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
            "set-blob-metadata" => self.set_blob_metadata(request, key),
            "set-blob-properties" => self.set_blob_properties(request, key),
            "download" => {
                let Ok(range) = requested_range(request) else {
                    return not_modeled(request);
                };
                let entry = self.contents.blobs.get(key);
                let Some((blob, version)) = entry.as_ref().and_then(current) else {
                    return blob_missing();
                };
                let current = etag(version);
                let mut wanted = request.headers().get_all("if-match").iter().peekable();
                // The listed values are alternatives, each with or without quotes.
                let matches = |value: &HeaderValue| {
                    value.to_str().is_ok_and(|list| {
                        list.split(',').map(str::trim).any(|tag| {
                            let quoted =
                                tag.strip_prefix('"').and_then(|tag| tag.strip_suffix('"'));
                            quoted.unwrap_or(tag) == current
                        })
                    })
                };
                if wanted.peek().is_some() && !wanted.any(matches) {
                    return error(
                        StatusCode::PRECONDITION_FAILED,
                        "ConditionNotMet",
                        "The condition specified using HTTP conditional header(s) is not met.",
                    );
                }
                download(blob, version, range)
            }
            _ => self
                .contents
                .blobs
                .get(key)
                .as_ref()
                .and_then(current)
                .map_or_else(blob_missing, |(blob, version)| read(blob, version)),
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
        let Some(metadata) = wire::metadata(headers) else {
            return invalid_metadata();
        };
        let now = self.clock.now();
        let content_md5 = STANDARD.encode(Md5::digest(request.body()));
        let digest = HeaderValue::from_str(&content_md5).expect("base64 is a header value");
        let blob = Blob {
            content: request.body().clone(),
            properties: BTreeMap::from([
                (
                    "content-type",
                    media_type(headers, &["x-ms-blob-content-type", "content-type"]),
                ),
                ("content-md5", digest),
            ]),
            blocks: None,
            metadata,
            created: now,
            modified: now,
        };
        let stored = self.contents.change(container, generation, name, |entry| {
            let existing = entry.and_then(|entry| entry.value.blob.as_ref());
            self.replaceable(headers, existing)?;
            Ok(Stored::written(Blob {
                created: existing.map_or(now, |blob| blob.created),
                ..blob.clone()
            }))
        });
        match stored {
            Ok(version) => {
                let mut response = write_answer(request);
                set_version(&mut response, version, now);
                set_header(&mut response, "content-md5", &content_md5);
                response
            }
            Err(refused) => refused,
        }
    }

    fn stage_block(
        &self,
        request: &Request,
        query: &Query,
        container: &str,
        name: &str,
    ) -> Response {
        let Some(id) = query.get("blockid").filter(|id| !id.is_empty()) else {
            return not_modeled(request);
        };
        let block = match Block::new(id, request.body().clone()) {
            Ok(block) => block,
            Err(refused) => return refused,
        };
        let Some(generation) = self.contents.generation(container) else {
            return container_missing();
        };
        let staged = self.contents.change(container, generation, name, |entry| {
            let existing = entry.and_then(|entry| entry.value.blob.as_ref());
            self.replaceable(request.headers(), existing)?;
            Stored::with_block(entry, &block)
        });
        match staged {
            Ok(_) => write_answer(request),
            Err(refused) => refused,
        }
    }

    fn commit_block_list(&self, request: &Request, container: &str, name: &str) -> Response {
        let headers = request.headers();
        let ids = match blocks::listed(request.body()) {
            Some(Ok(ids)) => ids,
            Some(Err(refused)) => return refused,
            None => return not_modeled(request),
        };
        let Some(metadata) = wire::metadata(headers) else {
            return invalid_metadata();
        };
        let Some(generation) = self.contents.generation(container) else {
            return container_missing();
        };
        let now = self.clock.now();
        let stored = self.contents.change(container, generation, name, |entry| {
            let (existing, staged) = entry.map_or((None, &[][..]), |entry| {
                (entry.value.blob.as_ref(), &entry.value.staged)
            });
            self.replaceable(headers, existing)?;
            let committed = existing.map_or(Some(&[][..]), |blob| blob.blocks.as_deref());
            let (content, blocks) = blocks::commit(&ids, staged, committed)?;
            Ok(Stored::written(Blob {
                content,
                // `Content-Type` describes the list.
                properties: BTreeMap::from([(
                    "content-type",
                    media_type(headers, &["x-ms-blob-content-type"]),
                )]),
                blocks: Some(blocks),
                metadata: metadata.clone(),
                created: existing.map_or(now, |blob| blob.created),
                modified: now,
            }))
        });
        match stored {
            Ok(version) => {
                let mut response = write_answer(request);
                set_version(&mut response, version, now);
                response
            }
            Err(refused) => refused,
        }
    }

    /// Refuses a write over `existing` that the request's signature or its `If-None-Match: *`
    /// doesn't allow.
    fn replaceable(&self, headers: &HeaderMap, existing: Option<&Blob>) -> Result<(), Response> {
        if existing.is_none() {
            Ok(())
        } else if !self.overwrites {
            Err(error(
                StatusCode::FORBIDDEN,
                "UnauthorizedBlobOverwrite",
                "This request is not authorized to perform blob overwrites.",
            ))
        } else if headers.contains_key("if-none-match") {
            Err(error(
                StatusCode::CONFLICT,
                "BlobAlreadyExists",
                "The specified blob already exists.",
            ))
        } else {
            Ok(())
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
        Some(lifetime(&self.containers.get(key)?))
    }

    fn create_container(
        &self,
        key: &str,
        modified: SystemTime,
        metadata: Metadata,
    ) -> Result<Version, PreconditionFailed> {
        let container = Container {
            modified,
            metadata,
            created_by: None,
        };
        self.containers.put(key, container, Precondition::Absent)
    }

    /// Deletes the container at `key` with its blobs. Returns whether there was one, which is
    /// `false` when another request deleted the container this one read.
    fn delete_container(&self, key: &str) -> bool {
        let Some(generation) = self.generation(key) else {
            return false;
        };
        // New metadata changes the entry's version but not its lifetime, so a delete that loses
        // to such a write reads again.
        while let Some(entry) = self.containers.get(key)
            && lifetime(&entry) == generation
        {
            let current = Precondition::Matches(entry.version);
            if self.containers.delete(key, current).is_ok() {
                self.remove_blobs(&scope(key, generation));
                return true;
            }
        }
        false
    }

    /// Stores what `next` makes of the entry `name` in the lifetime `generation` of the container
    /// at `key`, and runs `next` again when another write changed the entry first. Keeps nothing
    /// when `next` refuses or that lifetime ended.
    fn change(
        &self,
        key: &str,
        generation: Version,
        name: &str,
        next: impl Fn(Option<&Versioned<Stored>>) -> Result<Stored, Response>,
    ) -> Result<Version, Response> {
        let blob_key = format!("{}{name}", scope(key, generation));
        let stored = loop {
            let entry = self.blobs.get(&blob_key);
            let precondition = entry.as_ref().map_or(Precondition::Absent, |entry| {
                Precondition::Matches(entry.version)
            });
            let value = match next(entry.as_ref()) {
                Ok(value) => value,
                Err(refused) => break Err(refused),
            };
            if let Ok(version) = self.blobs.put(&blob_key, value, precondition) {
                break Ok(version);
            }
        };
        // A delete removes the container before its blobs. So when the container is still here,
        // the delete that ends it later also removes this blob.
        if self.generation(key) == Some(generation) {
            return stored;
        }
        if let Ok(version) = stored {
            // The delete's cleanup may have run before this write, so remove it here.
            let _ = self.blobs.delete(&blob_key, Precondition::Matches(version));
        }
        Err(container_missing())
    }

    fn remove_blobs(&self, scope: &str) {
        for (key, _) in self.blobs.snapshot().iter() {
            if key.starts_with(scope) {
                let _ = self.blobs.delete(key, Precondition::Exists);
            }
        }
    }
}

/// The version of the write that created the container in `entry`.
fn lifetime(entry: &Versioned<Container>) -> Version {
    entry.value.created_by.unwrap_or(entry.version)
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
    let commit = action == "commit-block-list";
    let write = upload || commit || action == "stage-block";
    let properties = action == "set-blob-properties";
    let metadata = matches!(
        action,
        "upload"
            | "commit-block-list"
            | "create-container"
            | "set-container-metadata"
            | "set-blob-metadata"
    );
    match name {
        "x-ms-version"
        | "x-ms-date"
        | "x-ms-client-request-id"
        | "x-ms-return-client-request-id" => false,
        "x-ms-blob-type" => !upload,
        "x-ms-blob-content-type" => !(upload || commit || properties),
        // Only the overwrite check that `If-None-Match: *` makes is emulated.
        "if-none-match" => !((upload || commit) && value == "*"),
        "range" | "x-ms-range" => action != "download",
        // No source shows what `*` means for a download.
        "if-match" => {
            action != "download"
                || value
                    .to_str()
                    .is_ok_and(|list| list.split(',').any(|tag| tag.trim() == "*"))
        }
        "content-md5"
        | "content-encoding"
        | "content-language"
        | "content-disposition"
        | "cache-control" => write,
        _ if name.starts_with("x-ms-meta-") => !metadata,
        _ if name
            .strip_prefix("x-ms-blob-")
            .is_some_and(|property| CONTENT_PROPERTIES.contains(&property)) =>
        {
            !properties
        }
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

/// The first byte that a request asks for, and the last one unless it asks for the rest.
type ByteRange = (u64, Option<u64>);

/// The range that `x-ms-range`, or else `Range`, asks for, or `Err` for a value in another form
/// than the two that
/// [the range header](https://learn.microsoft.com/en-us/rest/api/storageservices/specifying-the-range-header-for-blob-service-operations)
/// documents.
fn requested_range(request: &Request) -> Result<Option<ByteRange>, ()> {
    let headers = request.headers();
    let Some(value) = headers.get("x-ms-range").or_else(|| headers.get("range")) else {
        return Ok(None);
    };
    let offset = |text: &str| {
        let digits = text.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| text.parse::<u64>().ok()).flatten().ok_or(())
    };
    let (first, last) = value
        .to_str()
        .ok()
        .and_then(|value| value.strip_prefix("bytes=")?.split_once('-'))
        .ok_or(())?;
    let first = offset(first)?;
    let last = (!last.is_empty()).then(|| offset(last)).transpose()?;
    if last.is_some_and(|last| last < first) {
        return Err(());
    }
    Ok(Some((first, last)))
}

/// The blob's content, or the part of it in `range`. A blob without a content type is sent as
/// `application/octet-stream`, the default that
/// [Get Blob](https://learn.microsoft.com/en-us/rest/api/storageservices/get-blob#response-headers)
/// documents, though the blob's properties don't name one.
fn download(blob: &Blob, version: Version, range: Option<ByteRange>) -> Response {
    let mut response = read(blob, version);
    if !response.headers().contains_key("content-type") {
        set_header(&mut response, "content-type", DEFAULT_CONTENT_TYPE);
    }
    let Some((first, last)) = range else {
        *response.body_mut() = blob.content.clone();
        return response;
    };
    let size = blob.content.len();
    let Some(start) = usize::try_from(first).ok().filter(|start| *start < size) else {
        return error(
            StatusCode::RANGE_NOT_SATISFIABLE,
            "InvalidRange",
            "The range specified is invalid for the current size of the resource.",
        );
    };
    let end = last
        .and_then(|last| usize::try_from(last).ok())
        .map_or(size, |last| last.saturating_add(1).min(size));
    *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    *response.body_mut() = blob.content.slice(start..end);
    set_header(&mut response, "content-length", &(end - start).to_string());
    set_header(
        &mut response,
        "content-range",
        &format!("bytes {start}-{}/{size}", end - 1),
    );
    // A ranged answer names the digest of the whole blob apart from `Content-MD5`.
    if let Some(digest) = response.headers_mut().remove("content-md5") {
        response
            .headers_mut()
            .insert("x-ms-blob-content-md5", digest);
    }
    response
}

/// The headers that describe a blob, which a read without content answers alone.
fn read(blob: &Blob, version: Version) -> Response {
    let mut response = empty(StatusCode::OK);
    set_version(&mut response, version, blob.modified);
    set_header(
        &mut response,
        "content-length",
        &blob.content.len().to_string(),
    );
    for (name, value) in &blob.properties {
        response.headers_mut().insert(*name, value.clone());
    }
    set_header(&mut response, "x-ms-blob-type", "BlockBlob");
    set_header(
        &mut response,
        "x-ms-creation-time",
        &httpdate::fmt_http_date(blob.created),
    );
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

/// The answer to a write, with the checksum of the request's body.
fn write_answer(request: &Request) -> Response {
    let mut response = empty(StatusCode::CREATED);
    set_header(
        &mut response,
        "x-ms-content-crc64",
        &STANDARD.encode(crc64(request.body()).to_le_bytes()),
    );
    // Azure answers true for every blob. Azure Double keeps blobs in memory and doesn't encrypt
    // them.
    set_header(&mut response, "x-ms-request-server-encrypted", "false");
    response
}

/// The content type of a written blob: the first of the headers `names` that has a value.
fn media_type(headers: &HeaderMap, names: &[&str]) -> HeaderValue {
    names
        .iter()
        .filter_map(|name| headers.get(*name))
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or(HeaderValue::from_static(DEFAULT_CONTENT_TYPE))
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

fn container_missing() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "ContainerNotFound",
        "The specified container does not exist.",
    )
}

fn invalid_metadata() -> Response {
    error(
        StatusCode::BAD_REQUEST,
        "InvalidMetadata",
        "The metadata specified is invalid. It has characters that are not permitted.",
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
            content: Bytes::new(),
            properties: BTreeMap::new(),
            blocks: None,
            metadata: Metadata::new(),
            created: SystemTime::UNIX_EPOCH,
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    fn create(contents: &Contents) -> Version {
        contents
            .create_container(CONTAINER, SystemTime::UNIX_EPOCH, Metadata::new())
            .expect("create the container")
    }

    fn upload(contents: &Contents, generation: Version, name: &str) -> bool {
        contents
            .change(CONTAINER, generation, name, |_| Ok(Stored::written(blob())))
            .is_ok()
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
    fn a_delete_whose_container_gets_new_metadata_still_removes_it_and_its_blobs() {
        let contents = contents();
        let generation = create(&contents);
        assert!(upload(&contents, generation, "a"));
        // The metadata write lands between the delete's read and its write.
        let writing = Rc::clone(&contents);
        arm(move || {
            let container = Container {
                modified: SystemTime::UNIX_EPOCH,
                metadata: Metadata::new(),
                created_by: Some(generation),
            };
            writing
                .containers
                .put(CONTAINER, container, Precondition::Exists)
                .unwrap();
        });

        assert!(contents.delete_container(CONTAINER));

        assert_eq!(contents.generation(CONTAINER), None);
        assert_eq!(stored(&contents), Vec::<String>::new());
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

    /// Stages a block with the one-byte `id`, which is also its content.
    fn stage(contents: &Contents, generation: Version, id: &str) -> bool {
        let block = Block::new(&STANDARD.encode(id), Bytes::copy_from_slice(id.as_bytes()))
            .expect("a valid block");
        contents
            .change(CONTAINER, generation, "blocks", |entry| {
                Stored::with_block(entry, &block)
            })
            .is_ok()
    }

    /// The entry that [`stage`] writes.
    fn entry(contents: &Contents, generation: Version) -> Versioned<Stored> {
        let key = format!("{}blocks", scope(CONTAINER, generation));
        contents.blobs.get(&key).expect("an entry")
    }

    #[test]
    fn blocks_staged_at_the_same_time_are_all_kept() {
        let contents = contents();
        let generation = create(&contents);
        assert!(stage(&contents, generation, "1"));
        // Another request stages a block between this one's read of the entry and its write.
        let other = Rc::clone(&contents);
        arm(move || assert!(stage(&other, generation, "2")));

        assert!(stage(&contents, generation, "3"));

        let ids = ["1", "2", "3"].map(|id| id.as_bytes().to_vec());
        let (content, _) = blocks::commit(&ids, &entry(&contents, generation).value.staged, None)
            .expect("all three blocks");
        assert_eq!(content, "123");
    }

    #[test]
    fn a_block_staged_during_an_upload_keeps_the_uploaded_blob_and_its_version() {
        let contents = contents();
        let generation = create(&contents);
        assert!(stage(&contents, generation, "1"));
        let other = Rc::clone(&contents);
        arm(move || assert!(upload(&other, generation, "blocks")));

        assert!(stage(&contents, generation, "2"));

        let entry = entry(&contents, generation);
        let (_, version) = current(&entry).expect("the uploaded blob");
        assert!(version < entry.version);
        // The upload dropped the first block.
        assert_eq!(entry.value.staged.len(), 1);
    }

    #[test]
    fn a_block_staged_after_its_container_is_deleted_is_not_kept() {
        let contents = contents();
        let generation = create(&contents);
        let deleting = Rc::clone(&contents);
        arm(move || assert!(deleting.delete_container(CONTAINER)));

        assert!(!stage(&contents, generation, "1"));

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
