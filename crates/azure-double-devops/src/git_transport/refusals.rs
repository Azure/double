//! Requests that smart Git refuses, sent through the provider the way the server sends them. The
//! last test calls the listings of references directly.

use azure_double_ambient::Randomness;
use azure_double_provider::Bytes;
use azure_double_provider::http::{self, Method, StatusCode};
use serde_json::json;

use super::{MAX_PACKET, REQUEST, packet, receive, refs};
use crate::DevOps;
use crate::commits::ZERO;
use crate::git::Repository;
use crate::tests::{handle, repository};

const DISCOVERY: &str = "devops.git.discovery";
const UPLOAD: &str = "devops.git.uploadPack";
const RECEIVE: &str = "devops.git.receivePack";
const PUSH: &str = "application/x-git-receive-pack-request";
const VERSION: (&str, &str) = ("git-protocol", "version=2");
const UNKNOWN: &str = "0123456789abcdef0123456789abcdef01234567";

/// Sends one request to the smart Git routes of the repository `repo`, and returns the status and
/// the body as text.
fn send(
    provider: &DevOps,
    route: &'static str,
    (origin, uri): (&str, &str),
    headers: &[(&str, &str)],
    body: &[u8],
) -> (StatusCode, String) {
    let params = [
        ("organization", "contoso"),
        ("projectName", "demo"),
        ("repositoryName", "repo"),
    ];
    let method = if route == DISCOVERY {
        Method::GET
    } else {
        Method::POST
    };
    let mut request = http::Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = request
        .body(Bytes::copy_from_slice(body))
        .expect("the request is valid");
    let response = handle(provider, route, &params, origin, request);
    let text = String::from_utf8_lossy(response.body()).into_owned();
    (response.status(), text)
}

/// As [`send`], to the HTTPS listener.
fn git(
    provider: &DevOps,
    route: &'static str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (StatusCode, String) {
    send(
        provider,
        route,
        ("https://devops.test/", uri),
        headers,
        body,
    )
}

/// A provider with the project `demo` and its empty repository `repo`.
fn provider() -> DevOps {
    let provider = DevOps::new(Randomness::from_seed(1));
    repository(&provider);
    provider
}

/// Frames `lines` as packets, with `0001` and `0000` standing for the delimiter and the flush.
fn frame(lines: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines {
        match *line {
            "0000" | "0001" => out.extend_from_slice(line.as_bytes()),
            line => packet(&mut out, line.as_bytes()),
        }
    }
    out
}

#[test]
fn smart_git_needs_the_https_listener() {
    let target = ("http://devops.test/", "/?service=git-upload-pack");
    let (status, body) = send(&provider(), DISCOVERY, target, &[VERSION], b"");
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert!(
        body.contains("uses the Azure DevOps HTTPS listener"),
        "{body}"
    );
}

#[test]
fn discovery_refuses_other_versions_and_services() {
    let provider = provider();
    for (uri, headers, reason) in [
        (
            "/?service=git-upload-pack",
            &[][..],
            "require Git wire protocol version 2",
        ),
        (
            "/?service=git-upload-pack",
            &[("git-protocol", "version=1")][..],
            "require Git wire protocol version 2",
        ),
        (
            "/?service=git-upload-archive",
            &[VERSION][..],
            "serves only git-upload-pack",
        ),
    ] {
        let (status, body) = git(&provider, DISCOVERY, uri, headers, b"");
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
        assert!(body.contains(reason), "{body}");
    }
}

#[test]
fn upload_pack_refuses_requests_that_git_does_not_send() {
    let provider = provider();
    let typed = [VERSION, ("content-type", REQUEST)];
    let refs = frame(&["command=ls-refs", "0001", "0000"]);
    for (uri, headers) in [("/?depth=1", &typed[..]), ("/", &typed[..1])] {
        let (status, body) = git(&provider, UPLOAD, uri, headers, &refs);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("without query parameters"), "{body}");
    }
    let brotli = [typed[0], typed[1], ("content-encoding", "br")];
    let (status, body) = git(&provider, UPLOAD, "/", &brotli, &refs);
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert!(body.contains("accept only gzip content encoding"), "{body}");

    for bad in [
        &b"0001"[..],
        b"zzzz",
        b"0002",
        &frame(&["ls-refs", "0001", "0000"]),
        &frame(&["command=ls-refs", "object-format=sha256", "0001", "0000"]),
        &frame(&["command=ls-refs", "0001", "0001"]),
    ] {
        let (status, body) = git(&provider, UPLOAD, "/", &typed, bad);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("invalid packet framing"), "{body}");
    }

    let want = format!("want {UNKNOWN}");
    for (command, argument, expected, reason) in [
        ("object-info", "size", 501, "only ls-refs and fetch"),
        ("ls-refs", "unborn", 501, "ls-refs argument is not"),
        ("fetch", "wait-for-done", 501, "fetch argument is not"),
        ("fetch", "want main", 501, "only full object IDs"),
        ("fetch", "deepen 1", 501, "only full object IDs"),
        ("fetch", "done", 400, "a commit reachable from a branch"),
        ("fetch", &want, 400, "a commit reachable from a branch"),
    ] {
        let request = frame(&[&format!("command={command}"), "0001", argument, "0000"]);
        let (status, body) = git(&provider, UPLOAD, "/", &typed, &request);
        assert_eq!(status.as_u16(), expected, "{argument}: {body}");
        assert!(body.contains(reason), "{argument}: {body}");
    }
}

#[test]
fn receive_pack_refuses_requests_that_git_does_not_send() {
    let provider = provider();
    let typed = [("content-type", PUSH)];
    let create = format!("{ZERO} {UNKNOWN} refs/heads/main\0");
    for (uri, headers) in [("/?force=true", &typed[..]), ("/", &[][..])] {
        let body = frame(&[&create, "0000"]);
        let (status, body) = git(&provider, RECEIVE, uri, headers, &body);
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body.contains("without query parameters"), "{body}");
    }
    let brotli = [typed[0], ("content-encoding", "br")];
    let (status, body) = git(&provider, RECEIVE, "/", &brotli, b"0000");
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert!(body.contains("accept only gzip content encoding"), "{body}");
    let bad = frame(&[&format!("{create}push-options"), "0000"]);
    let (status, body) = git(&provider, RECEIVE, "/", &typed, &bad);
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("invalid commands or capabilities"), "{body}");
}

/// A pack that can't be read fails every command, and the reply says so only to a client that
/// asked for a report.
#[test]
fn receive_pack_reports_a_bad_pack_for_each_command() {
    let provider = provider();
    let typed = [("content-type", PUSH)];
    let second = format!("{ZERO} {UNKNOWN} refs/heads/topic");
    for (capabilities, expected) in [
        (
            "report-status",
            &[
                "unpack the pack is truncated\n",
                "ng refs/heads/main unpacker error\n",
                "ng refs/heads/topic unpacker error\n",
                "0000",
            ][..],
        ),
        ("", &[][..]),
    ] {
        let first = format!("{ZERO} {UNKNOWN} refs/heads/main\0{capabilities}");
        let mut request = frame(&[&first, &second, "0000"]);
        request.extend_from_slice(b"PACK");
        let (status, body) = git(&provider, RECEIVE, "/", &typed, &request);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body.as_bytes(), frame(expected));
    }
    let (_status, body) = git(&provider, DISCOVERY, "/?service=git-receive-pack", &[], b"");
    assert!(!body.contains("refs/heads/"), "{body}");
    assert!(body.contains(&format!("{ZERO} capabilities^{{}}\0report-status")));
}

#[test]
fn a_branch_name_longer_than_a_packet_is_refused() {
    let name = format!("refs/heads/{}", "a".repeat(MAX_PACKET));
    let mut repository = Repository::default();
    repository.refs.insert(name.clone(), UNKNOWN.to_owned());
    let refused = |response: azure_double_provider::Response, reason: &str| {
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = String::from_utf8_lossy(response.body()).into_owned();
        assert!(body.contains(reason), "{body}");
    };
    refused(receive::advertise(&repository), "A branch name exceeds");
    refused(refs(&repository, &[]), "A branch name exceeds");
    repository.metadata = json!({ "defaultBranch": name });
    refused(
        refs(&repository, &["symrefs", "peel"]),
        "The default branch name exceeds",
    );
}
