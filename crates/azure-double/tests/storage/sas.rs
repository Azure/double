//! Requests to Blob Storage that a shared access signature in the address authorizes.
//! `tests/acceptance/storage/javascript/azure-exchanges.json` holds Azure's answers, which the
//! acceptance suite compares in full. These tests pin what its patterns replace, such as the times
//! in a refusal, and the requests that no released client makes.

use azure_double_provider::resources;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;

use super::blob::{ACCOUNT, assert_error, request};
use super::queue::create_account;
use super::{BIN, Instance, send};
use crate::support::instance::{Answer, send_to};

const BLOB: &str = "/blobfixture/reports/a.txt";
const LIST: &str = "/blobfixture/reports?restype=container&comp=list";
const BLOCK: (&str, &str) = ("x-ms-blob-type", "BlockBlob");
const VERSION: (&str, &str) = ("x-ms-version", "2026-10-06");

/// An instance at 2026-01-02T03:04:05Z whose container `reports` holds the blob `a.txt`, and the
/// account's two keys.
struct Fixture {
    server: Instance,
    keys: [hmac::Key; 2],
}

impl Fixture {
    fn start() -> Self {
        let server = Instance::start(BIN, &["--blob-port", "0"]);
        let keys = create_account(&server, ACCOUNT);
        let keys = [&keys[0], &keys[1]].map(|key| hmac::Key::new(hmac::HMAC_SHA256, key));
        server.run_json(&["time", "set", "--instant", "2026-01-02T03:04:05Z"]);
        let fixture = Self { server, keys };
        let container = "/blobfixture/reports?restype=container";
        assert_eq!(fixture.owner("PUT", container, &[], b"").status, 201);
        assert_eq!(fixture.owner("PUT", BLOB, &[BLOCK], b"line").status, 201);
        fixture
    }

    /// Sends a request signed with Shared Key.
    fn owner(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        request(&self.server, &self.keys[0], (method, path), headers, body)
    }

    /// Sends a request with no `Authorization` header.
    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        send(self.server.port("blob"), method, path, headers, body)
    }

    /// Sends `method` to `path` with the signature `sas`, as a released client does.
    fn signed(&self, method: &str, path: &str, sas: &str) -> Answer {
        let (headers, body): (&[_], &[u8]) = if method == "PUT" && !path.contains("restype") {
            (&[VERSION, BLOCK], b"more")
        } else {
            (&[VERSION], b"")
        };
        self.send(method, &with(path, sas), headers, body)
    }

    fn content(&self, path: &str) -> String {
        body(&self.owner("GET", path, &[], b""))
    }
}

fn body(answer: &Answer) -> String {
    String::from_utf8_lossy(&answer.body).into_owned()
}

/// `path` with the query parameters `sas` after its own.
fn with(path: &str, sas: &str) -> String {
    let separator = if path.contains('?') { '&' } else { '?' };
    format!("{path}{separator}{sas}")
}

/// The query parameters `fields` with the signature that `key` makes of them for `resource`, a
/// path without percent-encoding, as
/// <https://learn.microsoft.com/en-us/rest/api/storageservices/create-service-sas#version-2020-12-06-and-later>
/// gives the string to sign.
fn sas(key: &hmac::Key, resource: &str, fields: &str) -> String {
    let value = |name: &str| {
        fields
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(field, _)| *field == name)
            .map(|(_, value)| resources::decode(value))
            .unwrap_or_default()
    };
    let text = [
        value("sp"),
        value("st"),
        value("se"),
        format!("/blob{resource}"),
        value("si"),
        value("sip"),
        value("spr"),
        value("sv"),
        value("sr"),
        String::new(),
        value("ses"),
        value("rscc"),
        value("rscd"),
        value("rsce"),
        value("rscl"),
        value("rsct"),
    ]
    .join("\n");
    let signature = STANDARD.encode(hmac::sign(key, text.as_bytes()).as_ref());
    let signature = signature
        .replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D");
    format!("{fields}&sig={signature}")
}

/// Fields that are valid at the fixture's time, for the resource kind `sr` with `permissions`.
fn fields(sr: &str, permissions: &str) -> String {
    format!("sv=2026-10-06&se=2026-01-02T04%3A04%3A05Z&sr={sr}&sp={permissions}")
}

#[test]
fn either_account_key_signs_for_a_blob_or_its_container() {
    let fixture = Fixture::start();
    for key in &fixture.keys {
        for (resource, sr) in [(BLOB, "b"), ("/blobfixture/reports", "c")] {
            let signature = sas(key, resource, &fields(sr, "r"));
            let answer = fixture.signed("GET", BLOB, &signature);
            assert_eq!(answer.status, 200, "{}", answer.text());
            assert_eq!(body(&answer), "line");
            assert_eq!(fixture.signed("HEAD", BLOB, &signature).status, 200);
        }
    }
    let list = sas(&fixture.keys[0], "/blobfixture/reports", &fields("c", "l"));
    let listed = fixture.signed("GET", LIST, &list);
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("<Name>a.txt</Name>"));
    let timed = fixture.signed("GET", &format!("{LIST}&timeout=30&prefix=b"), &list);
    assert_eq!(timed.status, 200, "{}", timed.text());
    assert!(!timed.text().contains("a.txt"));
}

#[test]
fn a_signature_covers_the_decoded_blob_name() {
    let fixture = Fixture::start();
    let path = "/blobfixture/reports/a%20b/c%2B%C3%A9.txt";
    let signature = sas(
        &fixture.keys[0],
        "/blobfixture/reports/a b/c+é.txt",
        &fields("b", "rw"),
    );
    assert_eq!(fixture.signed("PUT", path, &signature).status, 201);
    assert_eq!(body(&fixture.signed("GET", path, &signature)), "more");
}

/// A program that follows a signed address sends no `x-ms-version`, so `sv` names the version.
#[test]
fn a_signature_names_the_version_when_the_request_does_not() {
    let fixture = Fixture::start();
    for version in ["2026-02-06", "2026-10-06"] {
        let fields = fields("b", "r").replace("2026-10-06", version);
        let path = with(BLOB, &sas(&fixture.keys[0], BLOB, &fields));
        let answer = fixture.send("GET", &path, &[], b"");
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(answer.header("x-ms-version"), Some(version));
        for named in ["2026-02-06", "2026-10-06"] {
            let answer = fixture.send("GET", &path, &[("x-ms-version", named)], b"");
            assert_eq!(answer.status, 200, "{}", answer.text());
            assert_eq!(answer.header("x-ms-version"), Some(named));
        }
        let other = fixture.send("GET", &path, &[("x-ms-version", "2021-12-02")], b"");
        assert_error(&other, 501, "NotImplemented");
    }
}

#[test]
fn create_permission_writes_only_a_new_blob() {
    let fixture = Fixture::start();
    let new = "/blobfixture/reports/new.txt";
    let create = sas(&fixture.keys[0], new, &fields("b", "c"));
    assert_eq!(fixture.signed("PUT", new, &create).status, 201);
    let path = with(new, &create);
    for headers in [
        &[VERSION, BLOCK][..],
        &[VERSION, BLOCK, ("if-none-match", "*")],
    ] {
        let again = fixture.send("PUT", &path, headers, b"again");
        assert_error(&again, 403, "UnauthorizedBlobOverwrite");
        let text = again.text();
        let message = "<Message>This request is not authorized to perform blob overwrites.\n";
        assert!(text.contains(message), "{text}");
        assert_eq!(again.header("x-ms-version"), Some("2026-10-06"));
    }
    assert_eq!(fixture.content(new), "more");

    for permissions in ["w", "cw"] {
        let signature = sas(&fixture.keys[0], new, &fields("b", permissions));
        let answer = fixture.signed("PUT", new, &signature);
        assert_eq!(answer.status, 201, "{}", answer.text());
    }
    let conditional = [VERSION, BLOCK, ("if-none-match", "*")];
    let write = with(new, &sas(&fixture.keys[0], new, &fields("b", "w")));
    let answer = fixture.send("PUT", &write, &conditional, b"again");
    assert_error(&answer, 409, "BlobAlreadyExists");
}

/// Permission `c` stages and commits the blocks of a new blob. `w` also replaces a blob.
#[test]
fn blocks_need_the_permissions_of_an_upload() {
    let fixture = Fixture::start();
    let list = b"<BlockList><Latest>MQ==</Latest></BlockList>";
    let write = |path: &str, permissions: &str, query: &str, body: &[u8]| {
        let signature = sas(&fixture.keys[0], path, &fields("b", permissions));
        let path = with(&format!("{path}?{query}"), &signature);
        fixture.send("PUT", &path, &[VERSION], body)
    };
    let stage = |path, permissions| write(path, permissions, "comp=block&blockid=MQ%3D%3D", b"one");
    let commit = |path, permissions| write(path, permissions, "comp=blocklist", list);

    let new = "/blobfixture/reports/new.txt";
    for refused in [stage(new, "rd"), commit(new, "rd")] {
        assert_error(&refused, 403, "AuthorizationPermissionMismatch");
    }
    assert_eq!(stage(new, "c").status, 201);
    assert_eq!(commit(new, "c").status, 201);
    assert_eq!(fixture.content(new), "one");

    for refused in [stage(BLOB, "c"), commit(BLOB, "c")] {
        assert_error(&refused, 403, "UnauthorizedBlobOverwrite");
    }
    assert_eq!(stage(BLOB, "w").status, 201);
    assert_error(&commit(BLOB, "c"), 403, "UnauthorizedBlobOverwrite");
    assert_eq!(fixture.content(BLOB), "line");
    assert_eq!(commit(BLOB, "w").status, 201);
    assert_eq!(fixture.content(BLOB), "one");
}

/// Before <https://learn.microsoft.com/en-us/rest/api/storageservices/version-2026-04-06>,
/// permission `c` uploads a new blob but doesn't write its blocks. `sv` decides, not the version
/// of the request.
#[test]
fn create_permission_writes_no_blocks_in_an_earlier_version() {
    let fixture = Fixture::start();
    let new = "/blobfixture/reports/new.txt";
    let list = b"<BlockList><Latest>MQ==</Latest></BlockList>";
    let write = |permissions: &str, query: &str, headers: &[(&str, &str)], body: &[u8]| {
        let fields = fields("b", permissions).replace("2026-10-06", "2026-02-06");
        let signature = sas(&fixture.keys[0], new, &fields);
        let path = with(&format!("{new}{query}"), &signature);
        fixture.send("PUT", &path, headers, body)
    };
    let stage = "?comp=block&blockid=MQ%3D%3D";
    let commit = "?comp=blocklist";
    for version in ["2026-02-06", "2026-10-06"] {
        let version = [("x-ms-version", version)];
        for refused in [
            write("c", stage, &version, b"one"),
            write("c", commit, &version, list),
        ] {
            assert_error(&refused, 403, "AuthorizationPermissionMismatch");
        }
    }
    let version = ("x-ms-version", "2026-02-06");
    for permissions in ["w", "cw"] {
        assert_eq!(write(permissions, stage, &[version], b"one").status, 201);
        assert_eq!(write(permissions, commit, &[version], list).status, 201);
        assert_eq!(fixture.content(new), "one");
        assert_eq!(fixture.owner("DELETE", new, &[], b"").status, 202);
    }
    assert_eq!(write("c", "", &[version, BLOCK], b"more").status, 201);
    assert_eq!(fixture.content(new), "more");
}

#[test]
fn an_operation_needs_its_permission() {
    let fixture = Fixture::start();
    for (method, path, granted) in [
        ("GET", BLOB, "r"),
        ("HEAD", BLOB, "r"),
        ("GET", LIST, "l"),
        ("PUT", BLOB, "w"),
        ("DELETE", BLOB, "d"),
    ] {
        let others: String = "racwdl"
            .chars()
            .filter(|permission| !granted.contains(*permission))
            .filter(|permission| method != "PUT" || *permission != 'c')
            .collect();
        let sign = |permissions: &str| {
            let fields = fields("c", permissions);
            sas(&fixture.keys[0], "/blobfixture/reports", &fields)
        };
        let refused = fixture.signed(method, path, &sign(&others));
        assert_error(&refused, 403, "AuthorizationPermissionMismatch");
        assert_eq!(refused.header("x-ms-version"), Some("2026-10-06"));
        assert_eq!(fixture.content(BLOB), "line");
        if method != "HEAD" {
            let message =
                "This request is not authorized to perform this operation using this permission.\n";
            assert!(refused.text().contains(message), "{}", refused.text());
        }
        let allowed = fixture.signed(method, path, &sign(granted));
        assert!(allowed.status < 300, "{method} {path}: {}", allowed.text());
        assert_eq!(fixture.owner("PUT", BLOB, &[BLOCK], b"line").status, 201);
    }
}

#[test]
fn a_container_signature_does_not_create_or_delete_the_container() {
    let fixture = Fixture::start();
    let container = "/blobfixture/reports";
    let signature = sas(&fixture.keys[0], container, &fields("c", "racwdl"));
    let path = "/blobfixture/reports?restype=container";
    for method in ["PUT", "DELETE"] {
        let refused = fixture.signed(method, path, &signature);
        assert_error(&refused, 403, "AuthorizationFailure");
        let message = "<Message>This request is not authorized to perform this operation.\n";
        assert!(refused.text().contains(message), "{}", refused.text());
    }
    assert_eq!(fixture.content(BLOB), "line");
}

/// Each refusal has Azure's recorded `AuthenticationErrorDetail`, and names no service version and
/// no client request ID.
#[test]
fn a_refused_signature_says_what_is_wrong_with_it() {
    let fixture = Fixture::start();
    let key = &fixture.keys[0];
    let wrong = &hmac::Key::new(hmac::HMAC_SHA256, &[7; 64]);
    let window = |start: &str, end: &str| {
        let start = if start.is_empty() {
            String::new()
        } else {
            format!("st=2026-01-02T{start}Z&")
        };
        format!("sv=2026-10-06&{start}se=2026-01-02T{end}Z&sr=b&sp=r")
    };
    let mismatch = |resource: &str, sr: &str| {
        format!(
            "Signature did not match. String to sign used was r\n\n2026-01-02T04:04:05Z\n\
             /blob{resource}\n\n\n\n2026-10-06\n{sr}\n\n\n\n\n\n\n</"
        )
    };
    let expired = "Signed expiry time [Fri, 02 Jan 2026 02:04:05 GMT] must be after signed start \
                   time [Fri, 02 Jan 2026 03:04:";
    let reversed = "Signed expiry time [Fri, 02 Jan 2026 02:04:05 GMT] must be after signed start \
                    time [Fri, 02 Jan 2026 02:30:00 GMT]</";
    let past = "Signature not valid in the specified time frame: Start [Fri, 02 Jan 2026 01:04:05 \
                GMT] - Expiry [Fri, 02 Jan 2026 02:04:05 GMT] - Current [Fri, 02 Jan 2026 03:04:";
    let early = "Signature not valid in the specified time frame: Start [Fri, 02 Jan 2026 04:04:05 \
                 GMT] - Expiry [Fri, 02 Jan 2026 05:04:05 GMT] - Current [Fri, 02 Jan 2026 03:04:";
    let level = "The specified signed resource is not allowed for the this resource level</";
    let other = "/blobfixture/reports/other.txt";
    let valid = fields("b", "r");
    for (path, signature, detail) in [
        (BLOB, sas(key, BLOB, &window("", "02:04:05")), expired),
        (BLOB, sas(wrong, BLOB, &window("", "02:04:05")), expired),
        (
            BLOB,
            sas(key, BLOB, &window("02:30:00", "02:04:05")),
            reversed,
        ),
        (BLOB, sas(key, BLOB, &window("01:04:05", "02:04:05")), past),
        (BLOB, sas(key, BLOB, &window("04:04:05", "05:04:05")), early),
        (BLOB, sas(wrong, BLOB, &valid), &mismatch(BLOB, "b")),
        (BLOB, sas(key, other, &valid), &mismatch(BLOB, "b")),
        (
            BLOB,
            sas(key, "/blobfixture/other", &fields("c", "r")),
            &mismatch("/blobfixture/reports", "c"),
        ),
        (BLOB, format!("{valid}&sig=fixture"), &mismatch(BLOB, "b")),
        (LIST, sas(key, BLOB, &valid), level),
    ] {
        let path = with(path, &signature);
        let headers = [VERSION, ("x-ms-client-request-id", "trace-1")];
        let refused = fixture.send("GET", &path, &headers, b"");
        assert_error(&refused, 403, "AuthenticationFailed");
        assert_eq!(refused.header("server"), Some("Microsoft-HTTPAPI/2.0"));
        assert_eq!(refused.header("x-ms-version"), None, "{}", refused.head);
        assert_eq!(refused.header("x-ms-client-request-id"), None);
        let text = refused.text();
        let detail = format!("<AuthenticationErrorDetail>{detail}");
        assert!(text.contains(&detail), "{detail}: {text}");
        // No operation on a container has the method HEAD.
        if !path.starts_with(LIST) {
            let head = fixture.send("HEAD", &path, &headers, b"");
            assert_eq!((head.status, head.body.len()), (403, 0));
        }
    }
}

#[test]
fn a_signature_stops_working_when_the_service_clock_reaches_its_end() {
    let fixture = Fixture::start();
    let signature = sas(&fixture.keys[0], BLOB, &fields("b", "r"));
    assert_eq!(fixture.signed("GET", BLOB, &signature).status, 200);
    let time = ["time", "set", "--instant", "2026-01-02T04:04:05Z"];
    fixture.server.run_json(&time);
    let refused = fixture.signed("GET", BLOB, &signature);
    assert_error(&refused, 403, "AuthenticationFailed");
}

#[test]
fn a_signature_for_an_account_that_does_not_exist_is_refused() {
    let fixture = Fixture::start();
    let path = "/missingaccount/reports/a.txt";
    let signature = sas(&fixture.keys[0], path, &fields("b", "r"));
    let refused = fixture.signed("GET", path, &signature);
    assert_error(&refused, 403, "AuthenticationFailed");
    assert!(
        !refused.text().contains("String to sign"),
        "{}",
        refused.text()
    );
}

/// Azure accepts or refuses each of these in a way that Azure Double doesn't emulate.
#[test]
fn a_signature_that_is_not_emulated_is_not_implemented() {
    let fixture = Fixture::start();
    let valid = fields("b", "r");
    for changed in [
        valid.replace("sv=2026-10-06", "sv=2021-12-02"),
        valid.replace("sv=2026-10-06&", ""),
        valid.replace("sr=b", "sr=bs"),
        valid.replace("sr=b", "sr=d&sdd=1"),
        valid.replace("&sr=b", ""),
        valid.replace("&sr=b", "&ss=b&srt=o"),
        valid.replace("sp=r", "sp="),
        valid.replace("&sp=r", ""),
        valid.replace("sp=r", "sp=wr"),
        valid.replace("sp=r", "sp=rr"),
        valid.replace("sp=r", "sp=rl"),
        valid.replace("sp=r", "sp=r%3F"),
        valid.replace("se=2026-01-02T04%3A04%3A05Z", "se="),
        valid.replace("&se=2026-01-02T04%3A04%3A05Z", ""),
        valid.replace("T04%3A04%3A05Z", ""),
        valid.replace("T04%3A04%3A05Z", "T04%3A04Z"),
        valid.replace("05Z", "05.5Z"),
        valid.replace("05Z", "05%2B00%3A00"),
        valid.replace("2026-01-02T", "2026-02-30T"),
        valid.replace("02T04", "02t04"),
        valid.replace("02T04", "02%2004"),
        valid.replace("02T04", "02_04"),
        valid.replace("2026-01-02T04%3A04%3A05Z", "2026-06-30T23%3A59%3A60Z"),
        valid.replace("04%3A04%3A05Z", "05%3A04%3A05%2B01%3A00"),
        valid.replace(
            "2026-01-02T04%3A04%3A05Z",
            "9999-12-31T23%3A59%3A59-01%3A00",
        ),
        format!("{valid}&st=2026-01-02T04%3A00%3A05%2B01%3A00"),
        format!("{valid}&st=9999-12-31T23%3A59%3A59-01%3A00"),
        valid.replace("2026-01-02T04%3A04%3A05Z", "1969-12-31T23%3A59%3A59Z"),
        format!("{valid}&st=1969-12-31T23%3A59%3A59Z"),
        format!("{valid}&st=2026-01-02t03%3A00%3A05Z"),
        format!("{valid}&st=2026-01-02%2003%3A00%3A05Z"),
        format!("{valid}&st=2026-01-02_03%3A00%3A05Z"),
        format!("{valid}&st=2025-12-31T23%3A59%3A60Z"),
        format!("{valid}&st=soon"),
        format!("{valid}&si=policy"),
        format!("{valid}&sip=127.0.0.1"),
        format!("{valid}&spr=https"),
        format!("{valid}&ses=scope"),
        format!("{valid}&rscd="),
        format!("{valid}&rscd=a%0Ab"),
        format!("{valid}&rsct=caf%C3%A9"),
        format!("{valid}&skoid=fixture"),
        format!("{valid}&snapshot=2026-01-02T03:04:05.0000000Z"),
        format!("{valid}&sp=r"),
    ] {
        let answer = fixture.signed("GET", BLOB, &sas(&fixture.keys[0], BLOB, &changed));
        assert_eq!(answer.status, 501, "{changed}: {}", answer.text());
        assert_error(&answer, 501, "NotImplemented");
    }
    // Permission `t` is for one blob.
    let signature = sas(&fixture.keys[0], "/blobfixture/reports", &fields("c", "rt"));
    assert_error(
        &fixture.signed("GET", BLOB, &signature),
        501,
        "NotImplemented",
    );
    // Listing containers takes an account signature.
    let containers = "/blobfixture?comp=list";
    let signature = sas(&fixture.keys[0], "/blobfixture", &fields("c", "l"));
    let answer = fixture.signed("GET", containers, &signature);
    assert_error(&answer, 501, "NotImplemented");
}

#[test]
fn a_signature_reads_a_range_whatever_the_host_header_names() {
    let fixture = Fixture::start();
    let signature = sas(&fixture.keys[0], BLOB, &fields("b", "r"));
    // `@actions/cache` restores this way from an address at `blob.core.windows.net`.
    for host in ["127.0.0.1:7407", "blobfixture.blob.core.windows.net:7407"] {
        let answer = send_to(
            "127.0.0.1",
            host,
            fixture.server.port("blob"),
            "GET",
            &with(BLOB, &signature),
            &[("range", "bytes=1-2")],
            b"",
        );
        assert_eq!(answer.status, 206, "{}", answer.text());
        assert_eq!(body(&answer), "in");
        assert_eq!(answer.header("content-range"), Some("bytes 1-2/4"));
    }
}

#[test]
fn a_signature_overrides_the_headers_of_a_read() {
    let fixture = Fixture::start();
    let overrides = "rscc=no-store&rscd=attachment%3B%20filename%3D%22a%20b.txt%22&rsce=identity\
                     &rscl=en&rsct=text%2Fhtml";
    let signed = format!("{}&{overrides}", fields("b", "r"));
    let signature = sas(&fixture.keys[0], BLOB, &signed);
    for (method, headers, status) in [
        ("GET", &[][..], 200),
        ("GET", &[("range", "bytes=1-2")], 206),
        ("HEAD", &[], 200),
    ] {
        let answer = fixture.send(method, &with(BLOB, &signature), headers, b"");
        assert_eq!(answer.status, status, "{}", answer.text());
        for (header, value) in [
            ("cache-control", "no-store"),
            ("content-disposition", "attachment; filename=\"a b.txt\""),
            ("content-encoding", "identity"),
            ("content-language", "en"),
            ("content-type", "text/html"),
        ] {
            assert_eq!(answer.header(header), Some(value), "{method}: {header}");
        }
    }
    // The blob keeps its own headers, and the values are signed.
    let read = fixture.signed("GET", BLOB, &sas(&fixture.keys[0], BLOB, &fields("b", "r")));
    assert_eq!(read.header("content-disposition"), None);
    let changed = signature.replace("a%20b.txt", "c.txt");
    assert_error(
        &fixture.signed("GET", BLOB, &changed),
        403,
        "AuthenticationFailed",
    );
    let refused = fixture.signed("GET", "/blobfixture/reports/none.txt", &{
        sas(&fixture.keys[0], "/blobfixture/reports/none.txt", &signed)
    });
    assert_error(&refused, 404, "BlobNotFound");
    assert_eq!(refused.header("content-type"), Some("application/xml"));
}

#[test]
fn metadata_and_content_properties_need_the_write_permission() {
    let fixture = Fixture::start();
    for (permissions, status) in [("rc", 403), ("w", 200)] {
        let signature = sas(&fixture.keys[0], BLOB, &fields("b", permissions));
        for (component, header) in [
            ("metadata", ("x-ms-meta-owner", "synthetic")),
            ("properties", ("x-ms-blob-content-type", "text/plain")),
        ] {
            let path = with(&format!("{BLOB}?comp={component}"), &signature);
            let answer = fixture.send("PUT", &path, &[VERSION, header], b"");
            assert_eq!(answer.status, status, "{component}: {}", answer.text());
        }
    }
    let read = fixture.owner("HEAD", BLOB, &[], b"");
    assert_eq!(read.header("x-ms-meta-owner"), Some("synthetic"));
    assert_eq!(read.header("content-type"), Some("text/plain"));
}
