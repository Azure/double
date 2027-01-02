//! Put Block and Put Block List.
//! `tests/acceptance/storage/javascript/azure-exchanges.json` holds Azure's answers, which the
//! acceptance suite compares in full. These tests pin what its patterns replace, such as the
//! entity tag, and the requests that no released client makes.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;

use ring::hmac;

use super::blob::{ACCOUNT, assert_error, request};
use super::queue::create_account;
use super::{BIN, HANG_LIMIT, Instance};
use crate::support::instance::Answer;

const BLOB: &str = "/blobfixture/reports/2026/a.txt";
const LIST: &str = "/blobfixture/reports?restype=container&comp=list";
const MIB: usize = 1024 * 1024;
const UPLOAD: (&str, &str) = ("x-ms-blob-type", "BlockBlob");

/// An instance with the container `reports`, and the account's first key.
struct Fixture {
    server: Instance,
    key: hmac::Key,
}

impl Fixture {
    fn start() -> Self {
        let server = Instance::start(BIN, &["--blob-port", "0"]);
        let keys = create_account(&server, ACCOUNT);
        let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
        let fixture = Self { server, key };
        let container = "/blobfixture/reports?restype=container";
        assert_eq!(fixture.send("PUT", container, &[], b"").status, 201);
        fixture
    }

    fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
        request(&self.server, &self.key, (method, path), headers, body)
    }

    /// Stages `content` as the block whose percent-encoded base64 ID is `id`.
    fn stage(&self, id: &str, content: &str) -> Answer {
        let path = format!("{BLOB}?comp=block&blockid={id}");
        self.send("PUT", &path, &[], content.as_bytes())
    }

    fn commit(&self, ids: &[&str]) -> Answer {
        self.send("PUT", &format!("{BLOB}?comp=blocklist"), &[], &list(ids))
    }

    fn content(&self) -> String {
        let answer = self.send("GET", BLOB, &[], b"");
        assert_eq!(answer.status, 200, "{}", answer.text());
        String::from_utf8_lossy(&answer.body).into_owned()
    }
}

fn list(ids: &[&str]) -> Vec<u8> {
    let mut xml = "<BlockList>".to_owned();
    for id in ids {
        write!(xml, "<Latest>{id}</Latest>").expect("writing to a String succeeds");
    }
    xml.push_str("</BlockList>");
    xml.into_bytes()
}

// covers: storage BlockBlob_StageBlock
// covers: storage BlockBlob_CommitBlockList
#[test]
fn staging_changes_nothing_that_a_read_returns_until_the_commit() {
    let fixture = Fixture::start();
    let set = |time: &str| {
        fixture.server.run_json(&["time", "set", "--instant", time]);
    };
    set("2026-01-02T03:04:05Z");
    assert_eq!(fixture.stage("MQ%3D%3D", "one").status, 201);
    assert_error(&fixture.send("GET", BLOB, &[], b""), 404, "BlobNotFound");
    let listed = fixture.send("GET", LIST, &[], b"").text();
    assert!(!listed.contains("a.txt"), "{listed}");

    let committed = fixture.commit(&["MQ=="]);
    assert_eq!(committed.status, 201, "{}", committed.text());
    let tag = committed.header("etag").expect("an entity tag").to_owned();
    set("2026-01-02T04:04:05Z");
    for id in ["Mg%3D%3D", "Mw%3D%3D"] {
        assert_eq!(fixture.stage(id, "two").status, 201);
    }
    let read = fixture.send("GET", BLOB, &[], b"");
    assert_eq!(read.body, b"one");
    assert_eq!(read.header("etag"), Some(&*tag));
    assert_eq!(read.header("content-md5"), None, "{}", read.head);
    let modified = read.header("last-modified").expect("a time").to_owned();
    assert!(
        modified.starts_with("Fri, 02 Jan 2026 03:04:"),
        "{modified}"
    );
    let listed = fixture.send("GET", LIST, &[], b"").text();
    let tag = tag.trim_matches('"');
    assert!(listed.contains(&format!("<Etag>{tag}</Etag>")), "{listed}");
    assert!(listed.contains("<Content-MD5 />"), "{listed}");

    let again = fixture.commit(&["Mg==", "MQ=="]);
    assert_eq!(again.status, 201, "{}", again.text());
    assert_ne!(again.header("etag"), committed.header("etag"));
    let read = fixture.send("GET", BLOB, &[], b"");
    assert_eq!(read.body, b"twoone");
    assert_eq!(read.header("etag"), again.header("etag"));
    let created = read.header("x-ms-creation-time").expect("a time");
    assert!(created.starts_with("Fri, 02 Jan 2026 03:04:"), "{created}");
    let modified = read.header("last-modified").expect("a time");
    assert!(
        modified.starts_with("Fri, 02 Jan 2026 04:04:"),
        "{modified}"
    );
}

/// The staged blocks set the length of the IDs in a list, or the committed ones when none is
/// staged. A refused list keeps them all.
#[test]
fn a_list_names_ids_of_one_length() {
    let fixture = Fixture::start();
    assert_error(&fixture.commit(&["MQ=="]), 400, "InvalidBlockList");
    assert_eq!(fixture.stage("MQ%3D%3D", "one").status, 201);
    assert_eq!(fixture.commit(&["MQ=="]).status, 201);
    assert_error(&fixture.commit(&["MTI="]), 400, "InvalidBlobOrBlock");

    assert_eq!(fixture.stage("MTI%3D", "two").status, 201);
    assert_error(&fixture.stage("Mg%3D%3D", "no"), 400, "InvalidBlobOrBlock");
    assert_error(&fixture.commit(&["MQ=="]), 400, "InvalidBlobOrBlock");
    assert_error(&fixture.commit(&["MTI=", "MQ=="]), 400, "InvalidBlockList");
    assert_error(&fixture.commit(&["MTM="]), 400, "InvalidBlockList");
    assert_eq!(fixture.content(), "one");
    assert_eq!(fixture.commit(&["MTI=", "MTI="]).status, 201);
    assert_eq!(fixture.content(), "twotwo");

    let uploaded = fixture.send("PUT", BLOB, &[UPLOAD], b"whole");
    assert_eq!(uploaded.status, 201, "{}", uploaded.text());
    assert_error(&fixture.commit(&["MTI="]), 400, "InvalidBlobOrBlock");
    assert_eq!(fixture.content(), "whole");
    assert_eq!(fixture.commit(&[]).status, 201);
    assert_eq!(fixture.content(), "");
    assert_error(&fixture.commit(&["MTI="]), 400, "InvalidBlockList");
}

/// The position is where the name in the closing tag starts, as in Azure's recorded answer.
#[test]
fn a_list_with_an_id_that_is_not_base64_says_where_it_is() {
    let fixture = Fixture::start();
    let path = format!("{BLOB}?comp=blocklist");
    let body = b"<BlockList>\n  <Latest>MQ==</Latest>\n  <Latest>a&amp;b</Latest>\n</BlockList>";
    let refused = fixture.send("PUT", &path, &[], body);
    assert_error(&refused, 400, "InvalidBlockId");
    let elements = "</Message><InvalidBlockId>a&amp;b</InvalidBlockId><LineNumber>3</LineNumber>\
                    <LinePosition>20</LinePosition></Error>";
    assert!(refused.text().ends_with(elements), "{}", refused.text());
}

/// Azure accepts or refuses each of these in a way that Azure Double doesn't emulate.
#[test]
fn block_requests_that_are_not_emulated_are_refused_and_change_nothing() {
    let fixture = Fixture::start();
    assert_eq!(fixture.stage("MQ%3D%3D", "one").status, 201);
    let block = &format!("{BLOB}?comp=block&blockid=MQ%3D%3D");
    let commit = &format!("{BLOB}?comp=blocklist");
    let one = &list(&["MQ=="]);
    let long = &list(&vec!["MQ=="; 50_001]);
    for (path, headers, body) in [
        (&format!("{BLOB}?comp=block"), &[][..], &b"two"[..]),
        (&format!("{BLOB}?comp=block&blockid="), &[], b"two"),
        (
            block,
            &[("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==")],
            b"two",
        ),
        (block, &[("x-ms-content-crc64", "AAAAAAAAAAA=")], b"two"),
        (block, &[("x-ms-lease-id", "lease")], b"two"),
        (block, &[("x-ms-copy-source", "http://127.0.0.1/b")], b"two"),
        (block, &[("if-none-match", "*")], b"two"),
        (&format!("{commit}&blockid=MQ%3D%3D"), &[], one),
        (commit, &[("if-none-match", "\"0x1\"")], one),
        (commit, &[("x-ms-blob-cache-control", "no-cache")], one),
        (commit, &[("content-md5", "AAAAAAAAAAAAAAAAAAAAAA==")], one),
        (commit, &[], b""),
        (commit, &[], b"<BlockList>"),
        (commit, &[], b"\xff"),
        (commit, &[], b"<Blocks><Latest>MQ==</Latest></Blocks>"),
        (commit, &[], b"<BlockList><Latest /></BlockList>"),
        (
            commit,
            &[],
            b"<BlockList><Latest><Id>MQ==</Id></Latest></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList><Committed>MQ==</Committed></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList><Uncommitted>MQ==</Uncommitted></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList>text<Latest>MQ==</Latest></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList><!-- --><Latest>MQ==</Latest></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList xmlns=\"urn:x\"><Latest>MQ==</Latest></BlockList>",
        ),
        (
            commit,
            &[],
            b"<BlockList><Latest a=\"b\">MQ==</Latest></BlockList>",
        ),
        (commit, &[], long),
    ] {
        let refused = fixture.send("PUT", path, headers, body);
        assert_error(&refused, 501, "NotImplemented");
    }
    // No Get Block List.
    let blocks = fixture.send("GET", commit, &[], b"");
    assert_error(&blocks, 501, "NotImplemented");
    assert_error(&fixture.send("GET", BLOB, &[], b""), 404, "BlobNotFound");

    let most = vec!["MQ=="; 50_000];
    assert_eq!(fixture.commit(&most).status, 201);
    assert_eq!(fixture.content(), "one".repeat(50_000));
}

#[test]
fn a_list_with_an_invalid_metadata_name_is_refused() {
    let fixture = Fixture::start();
    let path = format!("{BLOB}?comp=blocklist");
    let refused = fixture.send("PUT", &path, &[("x-ms-meta-a-b", "value")], &list(&[]));
    assert_error(&refused, 400, "InvalidMetadata");
    assert_error(&fixture.send("GET", BLOB, &[], b""), 404, "BlobNotFound");
}

/// An upload and a block can be larger than the 16 MiB that other routes receive.
#[test]
fn an_upload_and_a_block_over_16_mib_are_kept() {
    let fixture = Fixture::start();
    let content = vec![b'x'; 16 * MIB + 1];
    let uploaded = fixture.send("PUT", BLOB, &[UPLOAD], &content);
    assert_eq!(uploaded.status, 201, "{}", uploaded.text());
    assert!(fixture.send("GET", BLOB, &[], b"").body == content);

    let block = format!("{BLOB}?comp=block&blockid=MQ%3D%3D");
    let staged = fixture.send("PUT", &block, &[], &content);
    assert_eq!(staged.status, 201, "{}", staged.text());
    assert_eq!(fixture.commit(&["MQ==", "MQ=="]).status, 201);
    let read = fixture.send("GET", BLOB, &[], b"");
    assert_eq!(read.body.len(), 2 * content.len());
}

/// A client that waits for `100 Continue` learns the limit without sending the body. Each address
/// of a blob has a limit of 256 MiB, and the other Storage addresses keep 16 MiB.
#[test]
fn only_the_address_of_a_blob_receives_256_mib() {
    let options = ["--blob-port", "0", "--queue-port", "0", "--table-port", "0"];
    let server = Instance::start(BIN, &options);
    for (host, method, path, limit) in [
        ("blob", "PUT", "/a/c/1", 256 * MIB),
        ("blob", "PUT", "/a/c/1/2", 256 * MIB),
        ("blob", "PUT", "/a/c/1/2/3", 256 * MIB),
        ("blob", "PUT", "/a/c/1/2/3/4", 256 * MIB),
        ("blob", "PUT", "/a/c", 16 * MIB),
        ("queue", "POST", "/a/q/messages", 16 * MIB),
        ("table", "POST", "/a/t", 16 * MIB),
    ] {
        for (length, expected) in [(limit, "HTTP/1.1 100"), (limit + 1, "HTTP/1.1 413")] {
            let port = server.port(host);
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the server accepts");
            stream
                .set_read_timeout(Some(HANG_LIMIT))
                .expect("the timeout is valid");
            write!(
                stream,
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
                 Content-Length: {length}\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n"
            )
            .expect("the head is sent");
            let mut status = [0; 12];
            stream
                .read_exact(&mut status)
                .expect("the server answers before the body");
            let status = String::from_utf8_lossy(&status);
            assert_eq!(status, expected, "{host} {path} {length}");
        }
    }
}

#[test]
fn metadata_needs_a_committed_blob_and_keeps_its_blocks() {
    let fixture = Fixture::start();
    let path = format!("{BLOB}?comp=metadata");
    let describe = || fixture.send("PUT", &path, &[("x-ms-meta-owner", "synthetic")], b"");
    assert_eq!(fixture.stage("MQ%3D%3D", "one").status, 201);
    assert_error(&describe(), 404, "BlobNotFound");
    assert_eq!(fixture.commit(&["MQ=="]).status, 201);
    assert_eq!(fixture.stage("Mg%3D%3D", "two").status, 201);

    let described = describe();

    assert_eq!(described.status, 200, "{}", described.text());
    let read = fixture.send("GET", BLOB, &[("range", "bytes=1-")], b"");
    assert_eq!(read.status, 206, "{}", read.text());
    assert_eq!(read.body, b"ne");
    assert_eq!(read.header("etag"), described.header("etag"));
    assert_eq!(read.header("x-ms-meta-owner"), Some("synthetic"));
    assert_eq!(read.header("x-ms-blob-content-md5"), None, "{}", read.head);
    assert_eq!(fixture.commit(&["MQ==", "Mg=="]).status, 201);
    assert_eq!(fixture.content(), "onetwo");
}
