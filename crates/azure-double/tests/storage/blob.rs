use std::ffi::OsStr;
use std::fmt::Write as _;

use azure_double_provider::resources;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

use super::queue::{create_account, create_accounts};
use super::{BIN, Instance, send};
use crate::support::instance::Answer;

pub(super) const ACCOUNT: &str = "blobfixture";
const VERSION: &str = "2026-10-06";
const DATE: &str = "Thu, 01 Jan 2026 00:00:00 GMT";

/// The headers Shared Key signs by name, in the order of its string to sign
/// (<https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key>).
const SIGNED: [&str; 11] = [
    "content-encoding",
    "content-language",
    "content-length",
    "content-md5",
    "content-type",
    "date",
    "if-modified-since",
    "if-match",
    "if-none-match",
    "if-unmodified-since",
    "range",
];

/// Starts Blob Storage, creates [`ACCOUNT`] through Resource Manager, and returns the instance
/// and the account's first key.
fn start() -> (Instance, hmac::Key) {
    let server = Instance::start(BIN, &["--blob-port", "0"]);
    let keys = create_account(&server, ACCOUNT);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    (server, key)
}

/// Sends a Blob Storage request with `headers`, signed with Shared Key as [`ACCOUNT`] with `key`.
pub(super) fn request(
    server: &Instance,
    key: &hmac::Key,
    target: (&str, &str),
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    request_at(server, VERSION, key, target, headers, body)
}

/// [`request`] at the service version `version`.
fn request_at(
    server: &Instance,
    version: &str,
    key: &hmac::Key,
    (method, path): (&str, &str),
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let length = body.len().to_string();
    let mut all: Vec<(String, String)> = headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), (*value).to_owned()))
        .collect();
    all.push(("x-ms-date".to_owned(), DATE.to_owned()));
    all.push(("x-ms-version".to_owned(), version.to_owned()));
    all.push(("content-length".to_owned(), length));
    let value = |name: &str| {
        all.iter()
            .find(|(header, _)| header == name)
            .map_or("", |(_, value)| value.as_str())
    };
    let mut canonical = format!("{method}\n");
    for name in SIGNED {
        let signed = match (name, value(name)) {
            ("content-length", "0") => "",
            (_, value) => value,
        };
        writeln!(canonical, "{signed}").expect("writing to a String succeeds");
    }
    let mut azure: Vec<_> = all
        .iter()
        .filter(|(name, _)| name.starts_with("x-ms-"))
        .collect();
    azure.sort();
    for (name, value) in azure {
        writeln!(canonical, "{name}:{value}").expect("writing to a String succeeds");
    }
    let (resource, query) = path.split_once('?').unwrap_or((path, ""));
    write!(canonical, "/{ACCOUNT}{resource}").expect("writing to a String succeeds");
    let mut fields: Vec<_> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name, resources::decode(value)))
        .collect();
    fields.sort_unstable();
    for (name, value) in fields {
        write!(canonical, "\n{name}:{value}").expect("writing to a String succeeds");
    }
    let tag = hmac::sign(key, canonical.as_bytes());
    let auth = format!("SharedKey {ACCOUNT}:{}", STANDARD.encode(tag.as_ref()));
    let mut sent: Vec<(&str, &str)> = all
        .iter()
        .filter(|(name, _)| name != "content-length")
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    sent.push(("Authorization", &auth));
    send(server.port("blob"), method, path, &sent, body)
}

pub(super) fn assert_error(answer: &Answer, status: u16, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(
        answer.header("x-ms-error-code"),
        Some(code),
        "{}",
        answer.head
    );
}

// covers: storage Container_Create
// covers: storage Service_ListContainersSegment
// covers: storage Container_Delete
#[test]
fn container_lifecycle_and_errors() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)]| {
        request(&server, &key, (method, path), headers, b"")
    };
    let created = call("PUT", "/blobfixture/reports?restype=container", &[]);
    assert_eq!(created.status, 201, "{}", created.text());
    assert!(
        created
            .header("etag")
            .is_some_and(|tag| tag.starts_with('"'))
    );
    assert!(created.header("last-modified").is_some());
    assert_eq!(
        call("PUT", "/blobfixture/archive?restype=container", &[]).status,
        201
    );
    assert_error(
        &call("PUT", "/blobfixture/reports?restype=container", &[]),
        409,
        "ContainerAlreadyExists",
    );
    assert_error(
        &call("PUT", "/blobfixture/Invalid_Name?restype=container", &[]),
        400,
        "InvalidResourceName",
    );

    let listed = call("GET", "/blobfixture?comp=list&prefix=rep", &[]);
    assert_eq!(listed.status, 200);
    let text = listed.text();
    assert!(text.contains("<Name>reports</Name>"), "{text}");
    assert!(
        !text.contains("archive") && !text.contains("Invalid_Name"),
        "{text}"
    );
    assert!(
        text.contains("<Etag>") && text.contains("<Last-Modified>"),
        "{text}"
    );

    let first = call("GET", "/blobfixture?comp=list&maxresults=1", &[]).text();
    assert!(first.contains("<Name>archive</Name>"), "{first}");
    assert!(
        first.contains("<NextMarker>reports</NextMarker>"),
        "{first}"
    );
    let second = call("GET", "/blobfixture?comp=list&marker=reports", &[]).text();
    assert!(second.contains("<Name>reports</Name>") && !second.contains("archive"));

    assert_eq!(
        call("DELETE", "/blobfixture/reports?restype=container", &[]).status,
        202
    );
    assert!(
        !call("GET", "/blobfixture?comp=list", &[])
            .text()
            .contains("reports")
    );
    assert_error(
        &call("DELETE", "/blobfixture/reports?restype=container", &[]),
        404,
        "ContainerNotFound",
    );
}

// covers: storage BlockBlob_Upload
// covers: storage Blob_Download
// covers: storage Blob_GetProperties
// covers: storage Blob_Delete
#[test]
fn block_blob_round_trip_overwrite_and_delete() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    assert_error(
        &call(
            "PUT",
            "/blobfixture/missing/file.txt",
            &[("x-ms-blob-type", "BlockBlob")],
            b"x",
        ),
        404,
        "ContainerNotFound",
    );
    assert_eq!(
        call("PUT", "/blobfixture/files?restype=container", &[], b"").status,
        201
    );
    let blob = "/blobfixture/files/greeting.txt";
    let first = [
        ("x-ms-blob-type", "BlockBlob"),
        ("x-ms-blob-content-type", "text/plain"),
        ("x-ms-meta-origin", "test"),
        ("If-None-Match", "*"),
    ];
    let uploaded = call("PUT", blob, &first, b"hello, world!");
    assert_eq!(uploaded.status, 201, "{}", uploaded.text());
    let etag = uploaded.header("etag").expect("an ETag").to_owned();

    let downloaded = call("GET", blob, &[], b"");
    assert_eq!(downloaded.status, 200);
    assert_eq!(downloaded.body, b"hello, world!");
    for (name, value) in [
        ("content-type", "text/plain"),
        ("content-length", "13"),
        ("etag", etag.as_str()),
        ("x-ms-blob-type", "BlockBlob"),
        ("x-ms-meta-origin", "test"),
    ] {
        assert_eq!(downloaded.header(name), Some(value), "{}", downloaded.head);
    }
    let properties = call("HEAD", blob, &[], b"");
    assert_eq!(properties.status, 200);
    assert_eq!(properties.body, b"");
    assert_eq!(properties.header("content-length"), Some("13"));
    assert_eq!(properties.header("etag"), Some(etag.as_str()));
    assert_eq!(properties.header("x-ms-meta-origin"), Some("test"));

    assert_error(
        &call("PUT", blob, &first, b"another payload"),
        409,
        "BlobAlreadyExists",
    );
    assert_eq!(call("GET", blob, &[], b"").body, b"hello, world!");
    let replaced = call(
        "PUT",
        blob,
        &[("x-ms-blob-type", "BlockBlob")],
        b"twenty bytes of text",
    );
    assert_eq!(replaced.status, 201);
    let new_etag = replaced.header("etag").expect("an ETag");
    assert_ne!(new_etag, etag);
    let downloaded = call("GET", blob, &[], b"");
    assert_eq!(downloaded.body, b"twenty bytes of text");
    assert_eq!(downloaded.header("etag"), Some(new_etag));
    assert_eq!(
        downloaded.header("content-type"),
        Some("application/octet-stream")
    );

    assert_eq!(call("DELETE", blob, &[], b"").status, 202);
    assert_error(&call("GET", blob, &[], b""), 404, "BlobNotFound");
    let missing = call("HEAD", blob, &[], b"");
    assert_error(&missing, 404, "BlobNotFound");
    assert_eq!(missing.body, b"");
    assert_eq!(missing.header("content-type"), None, "{}", missing.head);
    assert_error(&call("DELETE", blob, &[], b""), 404, "BlobNotFound");
}

// covers: storage Container_ListBlobFlatSegment
#[test]
fn blob_listing_filters_by_prefix() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    assert_eq!(
        call("PUT", "/blobfixture/files?restype=container", &[], b"").status,
        201
    );
    for name in [
        "logs/a.txt",
        "logs/b.txt",
        "logs/2026/c.txt",
        "logs/2026/01/d.txt",
        "data/c.txt",
    ] {
        let path = format!("/blobfixture/files/{name}");
        assert_eq!(
            call("PUT", &path, &[("x-ms-blob-type", "BlockBlob")], b"line").status,
            201
        );
    }
    let listed = call(
        "GET",
        "/blobfixture/files?restype=container&comp=list&prefix=logs/",
        &[],
        b"",
    );
    assert_eq!(listed.status, 200);
    let text = listed.text();
    assert!(text.contains("<Name>logs/a.txt</Name>"), "{text}");
    assert!(text.contains("<Name>logs/b.txt</Name>"), "{text}");
    assert!(text.contains("<Name>logs/2026/c.txt</Name>"), "{text}");
    assert!(text.contains("<Name>logs/2026/01/d.txt</Name>"), "{text}");
    assert!(!text.contains("data/c.txt"), "{text}");
    assert!(
        text.contains("<Content-Length>4</Content-Length>"),
        "{text}"
    );
    assert!(text.contains("<BlobType>BlockBlob</BlobType>"), "{text}");
    assert_eq!(
        call("GET", "/blobfixture/files/logs/a.txt", &[], b"").body,
        b"line"
    );
}

// covers: storage Container_GetProperties
// covers: storage Container_SetMetadata
#[test]
fn container_properties_and_metadata_are_read_and_replaced() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)]| {
        request(&server, &key, (method, path), headers, b"")
    };
    let container = "/blobfixture/reports?restype=container";
    let metadata = "/blobfixture/reports?restype=container&comp=metadata";
    for (method, path) in [("GET", container), ("GET", metadata), ("PUT", metadata)] {
        assert_error(&call(method, path, &[]), 404, "ContainerNotFound");
    }
    assert_error(
        &call("PUT", container, &[("x-ms-meta-1st", "x")]),
        400,
        "InvalidMetadata",
    );
    let created = call("PUT", container, &[("x-ms-meta-owner", "ana")]);
    assert_eq!(created.status, 201, "{}", created.text());
    let blob = "/blobfixture/reports/a.txt";
    let block = [("x-ms-blob-type", "BlockBlob")];
    assert_eq!(call("PUT", blob, &block).status, 201);

    for method in ["GET", "HEAD"] {
        let read = call(method, container, &[]);
        assert_eq!(read.status, 200, "{}", read.head);
        assert!(read.body.is_empty(), "{}", read.text());
        for (name, value) in [
            ("etag", created.header("etag")),
            ("last-modified", created.header("last-modified")),
            ("x-ms-meta-owner", Some("ana")),
            ("x-ms-lease-state", Some("available")),
            ("x-ms-lease-status", Some("unlocked")),
            ("x-ms-has-immutability-policy", Some("false")),
            ("x-ms-has-legal-hold", Some("false")),
            ("x-ms-blob-public-access", None),
        ] {
            assert_eq!(read.header(name), value, "{method} {name}: {}", read.head);
        }
    }

    let set = call("PUT", metadata, &[("x-ms-meta-team", "blue")]);
    assert_eq!(set.status, 200, "{}", set.text());
    assert_ne!(set.header("etag"), created.header("etag"));
    for path in [container, metadata] {
        let read = call("GET", path, &[]);
        assert_eq!(read.status, 200, "{}", read.head);
        assert_eq!(read.header("x-ms-meta-team"), Some("blue"), "{}", read.head);
        assert_eq!(read.header("x-ms-meta-owner"), None, "{}", read.head);
        assert_eq!(read.header("etag"), set.header("etag"));
    }
    // Get Container Metadata answers GET and HEAD with the metadata and the version, without
    // the container's system properties or a body.
    for method in ["GET", "HEAD"] {
        let read = call(method, metadata, &[]);
        assert_eq!(read.status, 200, "{method}: {}", read.head);
        assert!(read.body.is_empty(), "{method}: {}", read.text());
        for (name, value) in [
            ("etag", set.header("etag")),
            ("last-modified", set.header("last-modified")),
            ("x-ms-meta-team", Some("blue")),
            ("x-ms-lease-state", None),
            ("x-ms-lease-status", None),
            ("x-ms-has-immutability-policy", None),
            ("x-ms-has-legal-hold", None),
            ("x-ms-blob-public-access", None),
        ] {
            assert_eq!(read.header(name), value, "{method} {name}: {}", read.head);
        }
    }
    // New metadata keeps the container's blobs.
    assert_eq!(call("GET", blob, &[]).status, 200);
    assert_eq!(call("PUT", metadata, &[]).status, 200);
    assert_eq!(call("GET", metadata, &[]).header("x-ms-meta-team"), None);
    assert_error(
        &call("PUT", metadata, &[("x-ms-meta-1st", "x")]),
        400,
        "InvalidMetadata",
    );
    assert_eq!(call("DELETE", container, &[]).status, 202);
    assert_eq!(call("PUT", container, &[]).status, 201);
    assert_error(&call("GET", blob, &[]), 404, "BlobNotFound");
}

// covers: storage Blob_SetMetadata
#[test]
fn blob_metadata_is_replaced() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    let blob = "/blobfixture/reports/a/b.txt";
    let metadata = "/blobfixture/reports/a/b.txt?comp=metadata";
    assert_error(&call("PUT", metadata, &[], b""), 404, "BlobNotFound");
    let first = [
        ("x-ms-blob-type", "BlockBlob"),
        ("x-ms-blob-content-type", "text/plain"),
        ("x-ms-meta-origin", "test"),
    ];
    let uploaded = call("PUT", blob, &first, b"ten bytes!");
    assert_eq!(uploaded.status, 201);

    let set = call("PUT", metadata, &[("x-ms-meta-reviewed", "yes")], b"");
    assert_eq!(set.status, 200, "{}", set.text());
    assert_eq!(set.header("x-ms-request-server-encrypted"), Some("false"));
    assert_ne!(set.header("etag"), uploaded.header("etag"));
    let read = call("GET", blob, &[], b"");
    assert_eq!(read.body, b"ten bytes!");
    for (name, value) in [
        ("etag", set.header("etag")),
        ("content-type", Some("text/plain")),
        ("x-ms-meta-reviewed", Some("yes")),
        ("x-ms-meta-origin", None),
    ] {
        assert_eq!(read.header(name), value, "{name}: {}", read.head);
    }
    assert_error(
        &call("PUT", metadata, &[("x-ms-meta-1st", "x")], b""),
        400,
        "InvalidMetadata",
    );
    assert_eq!(call("PUT", metadata, &[], b"").status, 200);
    let read = call("HEAD", blob, &[], b"");
    assert_eq!(read.header("x-ms-meta-reviewed"), None, "{}", read.head);
}

// covers: storage Blob_SetHTTPHeaders
#[test]
fn blob_content_headers_are_set_and_cleared() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    let blob = "/blobfixture/reports/a.txt";
    let properties = "/blobfixture/reports/a.txt?comp=properties";
    let list = "/blobfixture/reports?restype=container&comp=list";
    assert_error(&call("PUT", properties, &[], b""), 404, "BlobNotFound");
    let block = [
        ("x-ms-blob-type", "BlockBlob"),
        ("x-ms-meta-origin", "test"),
    ];
    let uploaded = call("PUT", blob, &block, b"ten bytes!");
    assert_eq!(uploaded.status, 201);

    let values = [
        ("content-type", "Content-Type", "text/csv"),
        ("content-encoding", "Content-Encoding", "identity"),
        ("content-language", "Content-Language", "en-US"),
        ("content-disposition", "Content-Disposition", "inline"),
        ("cache-control", "Cache-Control", "no-cache"),
        ("content-md5", "Content-MD5", "AAAAAAAAAAAAAAAAAAAAAA=="),
    ];
    let names = values.map(|(name, ..)| format!("x-ms-blob-{name}"));
    let headers: Vec<_> = names
        .iter()
        .zip(values)
        .map(|(name, (_, _, value))| (name.as_str(), value))
        .collect();
    let set = call("PUT", properties, &headers, b"");
    assert_eq!(set.status, 200, "{}", set.text());
    assert_ne!(set.header("etag"), uploaded.header("etag"));
    for method in ["GET", "HEAD"] {
        let read = call(method, blob, &[], b"");
        assert_eq!(read.header("etag"), set.header("etag"));
        assert_eq!(read.header("x-ms-meta-origin"), Some("test"));
        for (name, _, value) in values {
            assert_eq!(read.header(name), Some(value), "{method}: {}", read.head);
        }
    }
    let listed = call("GET", list, &[], b"").text();
    for (_, element, value) in values {
        let part = format!("<{element}>{value}</{element}>");
        assert!(listed.contains(&part), "{part}: {listed}");
    }

    let bad = [("x-ms-blob-content-md5", "not an MD5")];
    assert_error(&call("PUT", properties, &bad, b""), 400, "InvalidMd5");
    assert_eq!(
        call("GET", blob, &[], b"").header("etag"),
        set.header("etag")
    );
    // A property the request leaves out is cleared. A download still names a content type: Get
    // Blob's default when the blob has none, which the blob's properties don't return.
    let only = [("x-ms-blob-cache-control", "max-age=60")];
    assert_eq!(call("PUT", properties, &only, b"").status, 200);
    for method in ["GET", "HEAD"] {
        let read = call(method, blob, &[], b"");
        assert_eq!(read.status, 200, "{method}: {}", read.head);
        assert_eq!(read.header("cache-control"), Some("max-age=60"));
        let content_type = (method == "GET").then_some("application/octet-stream");
        assert_eq!(
            read.header("content-type"),
            content_type,
            "{method}: {}",
            read.head
        );
        for name in [
            "content-encoding",
            "content-language",
            "content-disposition",
            "content-md5",
        ] {
            assert_eq!(read.header(name), None, "{method} {name}: {}", read.head);
        }
    }
    assert_eq!(call("GET", blob, &[], b"").body, b"ten bytes!");
    let read = call("GET", blob, &[("x-ms-range", "bytes=0-2")], b"");
    assert_eq!(read.status, 206, "{}", read.head);
    assert_eq!(read.body, b"ten");
    for (name, value) in [
        ("content-type", Some("application/octet-stream")),
        ("x-ms-blob-content-md5", None),
    ] {
        assert_eq!(read.header(name), value, "{name}: {}", read.head);
    }
    let listed = call("GET", list, &[], b"").text();
    assert!(
        listed.contains("<Content-Type />") && listed.contains("<Content-MD5 />"),
        "{listed}"
    );
}

#[test]
fn a_ranged_read_returns_the_requested_bytes() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    let blob = "/blobfixture/reports/a.txt";
    let empty = "/blobfixture/reports/empty.txt";
    let block = [("x-ms-blob-type", "BlockBlob")];
    assert_eq!(call("PUT", blob, &block, b"ten bytes!").status, 201);
    assert_eq!(call("PUT", empty, &block, b"").status, 201);
    let md5 = Some("ffdNAsEtcPKwmh9woxYUXg==");

    for (headers, content, range) in [
        (&[("x-ms-range", "bytes=4-8")][..], "bytes", "bytes 4-8/10"),
        (&[("range", "bytes=0-2")], "ten", "bytes 0-2/10"),
        (&[("x-ms-range", "bytes=4-")], "bytes!", "bytes 4-9/10"),
        (&[("x-ms-range", "bytes=9-100")], "!", "bytes 9-9/10"),
        // `x-ms-range` wins over `Range`.
        (
            &[("range", "bytes=0-2"), ("x-ms-range", "bytes=4-8")],
            "bytes",
            "bytes 4-8/10",
        ),
    ] {
        let read = call("GET", blob, headers, b"");
        assert_eq!(read.status, 206, "{headers:?}: {}", read.text());
        assert_eq!(read.body, content.as_bytes(), "{headers:?}");
        let length = content.len().to_string();
        for (name, value) in [
            ("content-range", Some(range)),
            ("content-length", Some(length.as_str())),
            ("content-md5", None),
            ("x-ms-blob-content-md5", md5),
        ] {
            assert_eq!(read.header(name), value, "{name}: {}", read.head);
        }
    }
    for (path, range) in [
        (blob, "bytes=10-"),
        (blob, "bytes=20-30"),
        (empty, "bytes=0-33554431"),
    ] {
        let refused = call("GET", path, &[("x-ms-range", range)], b"");
        assert_error(&refused, 416, "InvalidRange");
    }
    for range in ["bytes=-2", "bytes=4-2", "bytes=0-1,3-4", "items=0-1"] {
        let refused = call("GET", blob, &[("x-ms-range", range)], b"");
        assert_error(&refused, 501, "NotImplemented");
    }
    let whole = call("GET", blob, &[], b"");
    assert_eq!(whole.status, 200);
    assert_eq!(whole.header("content-md5"), md5);
    assert_eq!(whole.header("content-range"), None, "{}", whole.head);
    assert_eq!(whole.header("x-ms-blob-content-md5"), None);

    // The released clients send `If-Match` to read the rest of one version of a blob.
    let current = whole.header("etag").unwrap_or_default();
    let same = [("x-ms-range", "bytes=4-8"), ("if-match", current)];
    assert_eq!(call("GET", blob, &same, b"").status, 206);
    let list = format!("\"0x0\", {current}");
    let unquoted = current.trim_matches('"');
    for value in [list.as_str(), unquoted] {
        let read = call("GET", blob, &[("if-match", value)], b"");
        assert_eq!(read.status, 200, "{value}: {}", read.text());
    }
    let any = call("GET", blob, &[("if-match", "*")], b"");
    assert_error(&any, 501, "NotImplemented");
    assert_eq!(call("PUT", blob, &block, b"new content").status, 201);
    let refused = call("GET", blob, &same, b"");
    assert_error(&refused, 412, "ConditionNotMet");
}

#[test]
fn a_request_signed_with_another_key_is_refused() {
    let (server, _) = start();
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    assert_error(
        &request(&server, &wrong, ("GET", "/blobfixture?comp=list"), &[], b""),
        403,
        "AuthenticationFailed",
    );
}

#[test]
fn a_request_without_an_authorization_header_is_refused() {
    let (server, key) = start();
    let container = "/blobfixture/files?restype=container";
    let blob = "/blobfixture/files/logs/a.txt";
    let block: &[(&str, &str)] = &[("x-ms-blob-type", "BlockBlob")];
    let signed =
        |method, path, headers| request(&server, &key, (method, path), headers, b"").status;
    assert_eq!(signed("PUT", container, &[]), 201);
    assert_eq!(signed("PUT", blob, block), 201);
    for (method, path) in [
        ("GET", "/blobfixture?comp=list"),
        ("PUT", "/blobfixture/other?restype=container"),
        ("DELETE", container),
        ("GET", "/blobfixture/files?restype=container&comp=list"),
        ("PUT", blob),
        ("GET", blob),
        ("HEAD", blob),
        ("DELETE", blob),
    ] {
        let headers = [
            ("x-ms-date", DATE),
            ("x-ms-version", VERSION),
            ("x-ms-blob-type", "BlockBlob"),
        ];
        let answer = send(server.port("blob"), method, path, &headers, b"");
        assert_error(&answer, 401, "NoAuthenticationInformation");
        assert_eq!(answer.body.is_empty(), method == "HEAD", "{method} {path}");
        // Azure's recorded refusal, with where a caller signs in to the tenant of the account's
        // creator.
        assert!(
            method == "HEAD"
                || answer.text().contains(
                    "<Message>Server failed to authenticate the request. Please refer to the \
                     information in the www-authenticate header.\n"
                ),
            "{}",
            answer.text()
        );
        let challenge = answer.header("www-authenticate").expect("a challenge");
        assert!(
            challenge.starts_with("Bearer authorization_uri=http://localhost:")
                && challenge.ends_with("/oauth2/authorize resource_id=https://storage.azure.com"),
            "{challenge}"
        );
    }
    assert_eq!(
        signed("GET", blob, &[]),
        200,
        "a refused request changes nothing"
    );
}

#[test]
fn a_page_blob_upload_is_not_emulated() {
    let (server, key) = start();
    assert_eq!(
        request(
            &server,
            &key,
            ("PUT", "/blobfixture/files?restype=container"),
            &[],
            b""
        )
        .status,
        201
    );
    let page = request(
        &server,
        &key,
        ("PUT", "/blobfixture/files/page.bin"),
        &[("x-ms-blob-type", "PageBlob")],
        b"",
    );
    assert_error(&page, 501, "NotImplemented");
}

#[test]
fn headers_azure_double_does_not_emulate_are_refused_and_change_nothing() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let container = "/blobfixture/reports?restype=container";
    let blob = "/blobfixture/reports/a.txt";
    let block = [("x-ms-blob-type", "BlockBlob")];
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    assert_eq!(call("PUT", blob, &block, b"ten bytes!").status, 201);

    for header in [
        ("x-ms-copy-source", "http://127.0.0.1/blobfixture/reports/b"),
        ("content-md5", "AAAAAAAAAAAAAAAAAAAAAA=="),
        ("content-encoding", "gzip"),
        ("x-ms-encryption-scope", "scope"),
    ] {
        let refused = call("PUT", blob, &[block[0], header], b"");
        assert_error(&refused, 501, "NotImplemented");
    }
    for (method, path, header) in [
        ("GET", blob, ("x-ms-range-get-content-md5", "true")),
        ("HEAD", blob, ("x-ms-range", "bytes=2-4")),
        ("DELETE", blob, ("x-ms-lease-id", "lease")),
        ("DELETE", container, ("if-unmodified-since", DATE)),
    ] {
        let refused = call(method, path, &[header], b"");
        assert_error(&refused, 501, "NotImplemented");
    }
    let kept = call("GET", blob, &[], b"").text();
    assert!(kept.ends_with("ten bytes!"), "{kept}");

    // Deleting a container deletes its blobs.
    assert_eq!(call("DELETE", container, &[], b"").status, 202);
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    assert_error(&call("GET", blob, &[], b""), 404, "BlobNotFound");
}

#[test]
fn listing_limits_and_prefixes_a_listing_cannot_carry_are_refused() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let block = [("x-ms-blob-type", "BlockBlob")];
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    let uploaded = call("PUT", "/blobfixture/reports/a.txt", &block, b"line");
    assert_eq!(
        uploaded.header("x-ms-request-server-encrypted"),
        Some("false"),
        "{}",
        uploaded.head
    );

    for list in [
        "/blobfixture?comp=list",
        "/blobfixture/reports?restype=container&comp=list",
    ] {
        for (limit, code) in [
            ("0", "OutOfRangeQueryParameterValue"),
            ("-1", "OutOfRangeQueryParameterValue"),
            ("many", "InvalidQueryParameterValue"),
        ] {
            let path = format!("{list}&maxresults={limit}");
            let refused = call("GET", &path, &[], b"");
            assert_error(&refused, 400, code);
            // The body names the parameter and its value, and the least value when the value is
            // a number.
            let named = format!(
                "</Message><QueryParameterName>maxresults</QueryParameterName>\
                 <QueryParameterValue>{limit}</QueryParameterValue>"
            );
            let text = refused.text();
            assert!(text.contains(&named), "{text}");
            assert_eq!(
                text.contains("<MinimumAllowed>1</MinimumAllowed><MaximumAllowed>"),
                code == "OutOfRangeQueryParameterValue",
                "{text}"
            );
        }
    }
    for name in ["a%01b", "a%0Db"] {
        let refused = call(
            "PUT",
            &format!("/blobfixture/reports/{name}"),
            &block,
            b"line",
        );
        assert_error(&refused, 501, "NotImplemented");
    }
    for query in ["prefix=a%01", "marker=a%01", "marker=a%EF%BF%BF"] {
        let path = format!("/blobfixture/reports?restype=container&comp=list&{query}");
        assert_error(&call("GET", &path, &[], b""), 501, "NotImplemented");
    }
}

#[test]
fn a_prefix_xml_cannot_carry_is_listed_and_echoed_encoded() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let block = [("x-ms-blob-type", "BlockBlob")];
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    for name in ["a%EF%BF%BEb", "a%EF%BF%BFb", "ab"] {
        let path = format!("/blobfixture/reports/{name}");
        assert_eq!(call("PUT", &path, &block, b"line").status, 201);
    }

    for scalar in ["%EF%BF%BE", "%EF%BF%BF"] {
        let prefix = format!("a{scalar}");
        let echoed = format!(r#"<Prefix Encoded="true">{prefix}</Prefix>"#);
        let blobs = call(
            "GET",
            &format!("/blobfixture/reports?restype=container&comp=list&prefix={prefix}"),
            &[],
            b"",
        );
        assert_eq!(blobs.status, 200);
        let blobs = blobs.text();
        assert!(blobs.contains(&echoed), "{blobs}");
        assert!(
            blobs.contains(&format!(r#"<Name Encoded="true">{prefix}b</Name>"#)),
            "{blobs}"
        );
        assert_eq!(blobs.matches("<Name").count(), 1, "{blobs}");

        let containers = call(
            "GET",
            &format!("/blobfixture?comp=list&prefix={prefix}"),
            &[],
            b"",
        );
        assert_eq!(containers.status, 200);
        let containers = containers.text();
        assert!(containers.contains(&echoed), "{containers}");
        assert!(!containers.contains("<Name>"), "{containers}");
    }
}

#[test]
fn a_name_xml_cannot_carry_is_listed_encoded_and_paged_over() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let block = [("x-ms-blob-type", "BlockBlob")];
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    for name in ["a%EF%BF%BFb", "z"] {
        let path = format!("/blobfixture/reports/{name}");
        assert_eq!(call("PUT", &path, &block, b"line").status, 201);
    }

    let list = "/blobfixture/reports?restype=container&comp=list&maxresults=1";
    let page = |path: &str| call("GET", path, &[], b"").text();

    let first = page(list);
    assert!(
        first.contains(r#"<Name Encoded="true">a%EF%BF%BFb</Name>"#),
        "{}",
        first
    );
    assert!(first.contains("<NextMarker>z</NextMarker>"), "{}", first);

    assert_eq!(
        call("PUT", "/blobfixture/reports/z%EF%BF%BE", &block, b"line").status,
        201
    );
    let second = page(&format!("{list}&marker=z"));
    let marker = "encoded:z%EF%BF%BE";
    assert!(
        second.contains(&format!("<NextMarker>{marker}</NextMarker>")),
        "{}",
        second
    );
    let marker = marker.replace('%', "%25").replace(':', "%3A");
    let third = page(&format!("{list}&marker={marker}"));
    assert!(
        third.contains(r#"<Name Encoded="true">z%EF%BF%BE</Name>"#),
        "{}",
        third
    );
}

#[test]
fn a_name_that_starts_like_an_encoded_marker_is_listed_and_paged_unchanged() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let block = [("x-ms-blob-type", "BlockBlob")];
    let container = "/blobfixture/reports?restype=container";
    assert_eq!(call("PUT", container, &[], b"").status, 201);
    for name in ["a", "encoded:%2541"] {
        let path = format!("/blobfixture/reports/{name}");
        assert_eq!(call("PUT", &path, &block, b"line").status, 201);
    }

    let list = "/blobfixture/reports?restype=container&comp=list&maxresults=1";
    let first = call("GET", list, &[], b"").text();
    let marker = "encoded:encoded%3A%2541";
    assert!(
        first.contains(&format!("<NextMarker>{marker}</NextMarker>")),
        "{first}"
    );
    let marker = marker.replace('%', "%25").replace(':', "%3A");
    let second = call("GET", &format!("{list}&marker={marker}"), &[], b"").text();
    assert!(second.contains("<Name>encoded:%41</Name>"), "{second}");
}

// `@azure/storage-blob` 12.31.0, which `@actions/cache` requires, sends an earlier service version.
#[test]
fn the_service_version_of_an_earlier_javascript_blob_sdk_is_accepted() {
    let (server, key) = start();
    let container = "/blobfixture/reports?restype=container";
    let list = "/blobfixture/reports?restype=container&comp=list";
    let blob = "/blobfixture/reports/a.txt";
    let staged = "/blobfixture/reports/a.txt?comp=block&blockid=MQ%3D%3D";
    let committed = "/blobfixture/reports/a.txt?comp=blocklist";
    let blocks: &[u8] = b"<BlockList><Latest>MQ==</Latest></BlockList>";
    let block = [("x-ms-blob-type", "BlockBlob")];
    for version in ["2026-02-06", "2026-10-06"] {
        for (method, path, headers, body, status) in [
            ("PUT", container, &[][..], &b""[..], 201),
            ("PUT", blob, &block, b"ten bytes!", 201),
            ("GET", blob, &[], b"", 200),
            ("HEAD", blob, &[], b"", 200),
            ("PUT", staged, &[], b"one", 201),
            ("PUT", committed, &[], blocks, 201),
            ("GET", list, &[], b"", 200),
            ("DELETE", blob, &[], b"", 202),
            ("DELETE", container, &[], b"", 202),
        ] {
            let answer = request_at(&server, version, &key, (method, path), headers, body);
            let call = format!("{version} {method} {path}");
            assert_eq!(answer.status, status, "{call}: {}", answer.text());
            assert_eq!(answer.header("x-ms-version"), Some(version), "{call}");
        }
    }
    for version in ["2025-07-05", "2026-04-06", ""] {
        let refused = request_at(&server, version, &key, ("PUT", container), &[], b"");
        assert_error(&refused, 501, "NotImplemented");
        let text = refused.text();
        assert!(text.contains("2026-02-06 or 2026-10-06."), "{text}");
        assert_eq!(refused.header("x-ms-version"), None, "{version}");
    }
}

#[test]
fn responses_carry_request_ids_and_the_content_md5() {
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let container = "/blobfixture/reports?restype=container&timeout=90";
    let traced = [("x-ms-client-request-id", "trace-1")];
    let created = call("PUT", container, &traced, b"");
    assert_eq!(created.status, 201, "{}", created.text());
    assert_eq!(created.header("x-ms-client-request-id"), Some("trace-1"));
    assert_eq!(created.header("x-ms-version"), Some("2026-10-06"));
    let again = call("PUT", container, &[], b"");
    assert_error(&again, 409, "ContainerAlreadyExists");
    assert_eq!(again.header("x-ms-client-request-id"), None);
    let first = created.header("x-ms-request-id").expect("a request id");
    assert!(
        again
            .header("x-ms-request-id")
            .is_some_and(|id| id != first)
    );
    let longest = "a".repeat(1024);
    let longer = "a".repeat(1025);
    for (id, returned) in [
        (longest.as_str(), Some(longest.as_str())),
        (longer.as_str(), None),
        ("two words", None),
    ] {
        let answer = call("PUT", container, &[("x-ms-client-request-id", id)], b"");
        assert_eq!(answer.header("x-ms-client-request-id"), returned);
    }

    let blob = "/blobfixture/reports/a.txt?timeout=30";
    let md5 = Some("ffdNAsEtcPKwmh9woxYUXg==");
    let block = [("x-ms-blob-type", "BlockBlob")];
    let uploaded = call("PUT", blob, &block, b"ten bytes!");
    assert_eq!(uploaded.status, 201, "{}", uploaded.text());
    assert_eq!(uploaded.header("content-md5"), md5);
    for method in ["GET", "HEAD"] {
        assert_eq!(call(method, blob, &[], b"").header("content-md5"), md5);
    }
    let list = "/blobfixture/reports?restype=container&comp=list";
    let listed = call("GET", list, &[], b"");
    assert!(
        listed
            .text()
            .contains("<Content-MD5>ffdNAsEtcPKwmh9woxYUXg==</Content-MD5>"),
        "{}",
        listed.text()
    );
}

#[test]
fn a_timeout_that_is_not_a_positive_integer_is_not_implemented() {
    let (server, key) = start();
    let call = |method: &str, path: &str| request(&server, &key, (method, path), &[], b"");
    for timeout in ["0", "-1", "soon"] {
        let path = format!("/blobfixture/reports?restype=container&timeout={timeout}");
        assert_error(&call("PUT", &path), 501, "NotImplemented");
    }
    let read = "/blobfixture/reports/a.txt?timeout=0";
    assert_error(&call("GET", read), 501, "NotImplemented");
}

#[test]
fn post_requests_are_not_implemented() {
    let (server, _) = start();
    for (method, path) in [
        ("POST", "/blobfixture?comp=batch"),
        (
            "POST",
            "/blobfixture/?restype=service&comp=userdelegationkey",
        ),
        ("POST", "/blobfixture/reports?restype=container&comp=batch"),
        ("POST", "/blobfixture/reports/a.txt?comp=query"),
        ("POST", "/blobfixture/reports/a/b.txt"),
    ] {
        let answer = send(server.port("blob"), method, path, &[], b"");
        assert_error(&answer, 501, "NotImplemented");
        assert!(answer.header("x-ms-request-id").is_some());
    }
}

/// Each answer has the headers and the body that Azure's answer has in
/// `tests/acceptance/storage/blob/azure-exchanges.json`, which the acceptance suite compares in
/// full. This test pins the parts of a blob's and an error's answers that the suite's patterns
/// replace: the byte order mark, the request ID, and the time's form.
#[test]
fn answers_have_the_form_of_azures_recorded_answers() {
    const SERVER: Option<&str> = Some("Windows-Azure-Blob/1.0 Microsoft-HTTPAPI/2.0");
    const BOM: char = '\u{feff}';
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    server.run_json(&["time", "set", "--instant", "2026-01-02T03:04:05Z"]);
    let container = "/blobfixture/form?restype=container";
    let created = call("PUT", container, &[], b"");
    assert_eq!(created.status, 201, "{}", created.text());
    assert_eq!(created.header("server"), SERVER);

    let again = call("PUT", container, &[], b"");
    let id = again.header("x-ms-request-id").expect("a request ID");
    // The service clock runs on from the time set, so the test reads the time's form.
    let text = String::from_utf8_lossy(&again.body);
    let (start, rest) = text.split_once("Time:").expect("a time");
    let (time, end) = rest.split_at(28);
    assert_eq!(
        start,
        format!(
            "{BOM}<?xml version=\"1.0\" encoding=\"utf-8\"?><Error><Code>ContainerAlreadyExists</Code>\
             <Message>The specified container already exists.\nRequestId:{id}\n"
        )
    );
    assert!(
        time.starts_with("2026-01-02T03:04:") && time.ends_with('Z') && time.as_bytes()[19] == b'.',
        "{time}"
    );
    assert_eq!(end, "</Message></Error>");
    // Azure's recording holds 178, with placeholders for the 36-character ID and the 28-character
    // time.
    assert_eq!(again.header("content-length"), Some("230"));
    assert_eq!(again.header("server"), SERVER);
    let invalid = call(
        "PUT",
        "/blobfixture/Invalid_Name?restype=container",
        &[],
        b"",
    );
    assert!(
        invalid
            .text()
            .contains("The specifed resource name contains invalid characters."),
        "{}",
        invalid.text()
    );

    let block = [("x-ms-blob-type", "BlockBlob")];
    let blob = "/blobfixture/form/greeting.txt";
    let uploaded = call("PUT", blob, &block, b"Hello, world!");
    assert_eq!(uploaded.header("x-ms-content-crc64"), Some("ND0aAGlVeJ8="));
    assert_eq!(
        uploaded.header("x-ms-request-server-encrypted"),
        Some("false")
    );
    for method in ["GET", "HEAD"] {
        let read = call(method, blob, &[], b"");
        for (name, value) in [
            ("x-ms-access-tier", "Hot"),
            ("x-ms-access-tier-inferred", "true"),
            ("x-ms-lease-state", "available"),
            ("x-ms-lease-status", "unlocked"),
            ("x-ms-server-encrypted", "false"),
            ("content-length", "13"),
        ] {
            assert_eq!(
                read.header(name),
                Some(value),
                "{method} {name}: {}",
                read.head
            );
        }
    }

    let deleted = call("DELETE", blob, &[], b"");
    assert_eq!(deleted.header("x-ms-delete-type-permanent"), Some("true"));
    let missing = call("HEAD", blob, &[], b"");
    assert_error(&missing, 404, "BlobNotFound");
    assert_eq!(missing.header("content-length"), None, "{}", missing.head);
    assert!(missing.body.is_empty(), "{}", missing.text());
}

/// A list starts with a byte order mark, comes in chunks, and gives each container and blob the
/// values of a new Azure account, as Azure's recorded lists do.
#[test]
fn lists_have_the_form_of_azures_recorded_lists() {
    const BOM: char = '\u{feff}';
    let (server, key) = start();
    let call = |method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]| {
        request(&server, &key, (method, path), headers, body)
    };
    let block = [("x-ms-blob-type", "BlockBlob")];
    let none = call("GET", "/blobfixture?comp=list", &[], b"").text();
    assert!(none.contains("<Containers />"), "{none}");
    assert_eq!(
        call("PUT", "/blobfixture/form?restype=container", &[], b"").status,
        201
    );
    let none = call(
        "GET",
        "/blobfixture/form?restype=container&comp=list",
        &[],
        b"",
    )
    .text();
    assert!(none.contains("<Blobs />"), "{none}");
    let blob = "/blobfixture/form/greeting.txt";
    assert_eq!(call("PUT", blob, &block, b"Hello, world!").status, 201);
    let host = format!("127.0.0.1:{}", server.port("blob"));
    let containers = call("GET", "/blobfixture?comp=list", &[], b"");
    assert_eq!(containers.header("transfer-encoding"), Some("chunked"));
    assert_eq!(
        containers.header("content-length"),
        None,
        "{}",
        containers.head
    );
    assert!(
        containers.body.ends_with(b"\r\n0\r\n\r\n"),
        "the last chunk"
    );
    let text = containers.text();
    for part in [
        format!(
            "{BOM}<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <EnumerationResults ServiceEndpoint=\"http://{host}/blobfixture/\">"
        ),
        "<Etag>\"0x".to_owned(),
        "<LeaseStatus>unlocked</LeaseStatus><LeaseState>available</LeaseState>\
         <DefaultEncryptionScope>$account-encryption-key</DefaultEncryptionScope>\
         <DenyEncryptionScopeOverride>false</DenyEncryptionScopeOverride>\
         <HasImmutabilityPolicy>false</HasImmutabilityPolicy><HasLegalHold>false</HasLegalHold>\
         <ImmutableStorageWithVersioningEnabled>false</ImmutableStorageWithVersioningEnabled>\
         </Properties>"
            .to_owned(),
        "</Containers><NextMarker /></EnumerationResults>".to_owned(),
    ] {
        assert!(text.contains(&part), "{part}: {text}");
    }
    let blobs = call(
        "GET",
        "/blobfixture/form?restype=container&comp=list",
        &[],
        b"",
    );
    assert_eq!(blobs.header("transfer-encoding"), Some("chunked"));
    let text = blobs.text();
    for part in [
        "<Content-Type>application/octet-stream</Content-Type><Content-Encoding />\
         <Content-Language /><Content-CRC64 /><Content-MD5>bNNVbesNpUvKBgtMOUeYOQ==</Content-MD5>\
         <Cache-Control /><Content-Disposition /><BlobType>BlockBlob</BlobType>\
         <AccessTier>Hot</AccessTier><AccessTierInferred>true</AccessTierInferred>\
         <LeaseStatus>unlocked</LeaseStatus><LeaseState>available</LeaseState>\
         <ServerEncrypted>false</ServerEncrypted></Properties><OrMetadata /></Blob>",
        "<Etag>0x",
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?><EnumerationResults ",
        "</Blobs><NextMarker /></EnumerationResults>",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

/// A refusal says that the signature differs only when the listener compared it.
#[test]
fn a_refusal_without_a_comparison_does_not_blame_the_signature() {
    let server = Instance::start(BIN, &["--blob-port", "0"]);
    let [keys, _] = create_accounts(&server, [ACCOUNT, "secondaccount"]);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let undated = format!("GET{}/{ACCOUNT}/{ACCOUNT}\ncomp:list", "\n".repeat(12));
    let signature = STANDARD.encode(hmac::sign(&key, undated.as_bytes()));
    let own = format!("SharedKey {ACCOUNT}:{signature}");
    let other = format!("SharedKey anotheraccount:{signature}");
    let second = format!("SharedKey secondaccount:{signature}");
    let date = ("x-ms-date", DATE);
    for (account, headers, unknown) in [
        (ACCOUNT, vec![("Authorization", own.as_str())], false),
        (ACCOUNT, vec![date, ("Authorization", &other)], true),
        (ACCOUNT, vec![date, ("Authorization", &second)], false),
        (
            "anotheraccount",
            vec![date, ("Authorization", &other)],
            true,
        ),
    ] {
        let path = format!("/{account}?comp=list");
        let refused = send(server.port("blob"), "GET", &path, &headers, b"");
        assert_error(&refused, 403, "AuthenticationFailed");
        let text = refused.text();
        for part in [
            "AuthenticationErrorDetail",
            "Cannot find the claimed account",
        ] {
            assert_eq!(text.contains(part), unknown, "{part}: {text}");
        }
        assert!(!text.contains("MAC signature"), "{text}");
    }
}

/// The headers whose values a refused signature's answer redacts. The `sig` parameter is the other
/// secret.
const SECRET_HEADERS: [&str; 7] = [
    "X-Ms-Copy-Source",
    "x-ms-copy-source-authorization",
    "x-ms-encryption-key",
    "x-ms-file-rename-source",
    "x-ms-previous-snapshot-url",
    "x-ms-rename-source",
    "x-ms-source-encryption-key",
];
const SECRET: &str = "c3ludGhldGljLWtleQ==";

/// The answer to a request whose signature is refused, with [`SECRET`] in each secret header and in
/// `Sig`.
fn refused_with_secrets(server: &Instance) -> String {
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let headers = SECRET_HEADERS.map(|name| (name, SECRET));
    let path = "/blobfixture/form/file.txt?Sig=c3ludGhldGljLWtleQ%3D%3D";
    let refused = request(server, &wrong, ("PUT", path), &headers, b"");
    assert_error(&refused, 403, "AuthenticationFailed");
    assert!(!refused.head.contains(SECRET), "{}", refused.head);
    refused.text()
}

/// A refused signature's answer redacts each value that is a secret, and says that it did, that the
/// string isn't the signed one, and how to show the secrets.
#[test]
fn a_refused_signature_redacts_secrets_and_says_so() {
    let (server, _) = start();
    let text = refused_with_secrets(&server);
    assert!(!text.contains(SECRET), "{text}");
    for name in SECRET_HEADERS {
        let line = format!("\n{}:{{redacted by Azure Double}}\n", name.to_lowercase());
        assert!(text.contains(&line), "{line}: {text}");
    }
    assert!(
        text.contains(
            "\nsig:{redacted by Azure Double}'. Azure Double redacted the secrets in this string, \
             so it isn't the string that was signed. To show them, start Azure Double with \
             AZURE_DOUBLE_SHOW_SECRETS=1.</AuthenticationErrorDetail>"
        ),
        "{text}"
    );
}

/// `AZURE_DOUBLE_SHOW_SECRETS=1` shows the whole string that was signed, as Azure does.
#[test]
fn show_secrets_turns_off_the_redaction() {
    let server = Instance::start_with(
        BIN,
        &["--blob-port", "0"],
        &[("AZURE_DOUBLE_SHOW_SECRETS", OsStr::new("1"))],
    );
    create_account(&server, ACCOUNT);
    let text = refused_with_secrets(&server);
    for name in SECRET_HEADERS {
        let line = format!("\n{}:{SECRET}\n", name.to_lowercase());
        assert!(text.contains(&line), "{line}: {text}");
    }
    let end = format!("\nsig:{SECRET}'.</AuthenticationErrorDetail>");
    assert!(text.contains(&end), "{text}");
    assert!(!text.contains("redacted"), "{text}");
}

/// A refused signature's answer shows every value that isn't a known secret, such as metadata and a
/// key's hash, and then says nothing about redaction.
#[test]
fn a_refused_signature_shows_other_values() {
    let (server, _) = start();
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let headers = [
        ("x-ms-encryption-key-sha256", "aGFzaA=="),
        ("x-ms-meta-note", "a note"),
    ];
    let path = "/blobfixture/form/file.txt?unknown=value";
    let refused = request(&server, &wrong, ("PUT", path), &headers, b"");
    assert_error(&refused, 403, "AuthenticationFailed");
    let text = refused.text();
    for part in [
        "\nx-ms-encryption-key-sha256:aGFzaA==\nx-ms-meta-note:a note\n",
        "\nunknown:value'.</AuthenticationErrorDetail>",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!text.contains("redacted"), "{text}");
}

/// XML can't hold most control characters, so an error that quotes one still parses.
#[test]
fn an_error_that_quotes_a_control_character_is_valid_xml() {
    let (server, _) = start();
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let path = "/blobfixture?comp=list&prefix=%01%1F%09%EF%BF%BF";
    let refused = request(&server, &wrong, ("GET", path), &[], b"");
    assert_error(&refused, 403, "AuthenticationFailed");
    let text = refused.text();
    assert!(
        text.contains("prefix:\u{fffd}\u{fffd}\t\u{fffd}'"),
        "{text}"
    );
}

/// A refused signature gets Azure's recorded answer: no service version, no client request ID,
/// and the signature and the string that the listener signed.
#[test]
fn a_refused_signature_has_the_form_of_azures_recorded_refusal() {
    let (server, _) = start();
    let wrong = hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let traced = [("x-ms-client-request-id", "trace-1")];
    let refused = request(
        &server,
        &wrong,
        ("GET", "/blobfixture?comp=list"),
        &traced,
        b"",
    );
    assert_error(&refused, 403, "AuthenticationFailed");
    assert_eq!(refused.header("server"), Some("Microsoft-HTTPAPI/2.0"));
    assert_eq!(refused.header("x-ms-version"), None, "{}", refused.head);
    assert_eq!(refused.header("x-ms-client-request-id"), None);
    let text = refused.text();
    for part in [
        "Make sure the value of Authorization header is formed correctly including the signature.\nRequestId:",
        "<AuthenticationErrorDetail>The MAC signature found in the HTTP request '",
        "' is not the same as any computed signature. Server used following string to sign: \
         'GET\n\n\n\n\n\n\n\n\n\n\n\nx-ms-client-request-id:trace-1\n\
         x-ms-date:Thu, 01 Jan 2026 00:00:00 GMT\nx-ms-version:2026-10-06\n\
         /blobfixture/blobfixture\ncomp:list'.</AuthenticationErrorDetail></Error>",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}
