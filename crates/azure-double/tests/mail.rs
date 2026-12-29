//! Runs `azure-double start --service mail` and moves mail documents through the management API, up
//! to the largest document that an import request can carry.

use serde_json::{Value, json};

use crate::support::instance::{Answer, Instance, stderr};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const MAIL: &str = "/api/management/mail";
const ALEX: &str = "alex.lee@contoso.example";
const BLAIR: &str = "blair.ng@contoso.example";
/// The largest export that imports back: the 16 MiB an import request can send, less the 13 bytes
/// of `{"document":}` around the mail document.
const LARGEST_EXPORT: usize = 16 * 1024 * 1024 - 13;

/// Replaces the inbox of `address` with one message whose text is `length` bytes.
fn fill(server: &Instance, address: &str, length: usize) {
    let message = json!({
        "from": "azure-noreply@contoso.example",
        "subject": "Report",
        "text": "x".repeat(length),
        "receivedAt": "2025-03-01T09:00:00Z",
    });
    let document = json!({ "inboxes": [{ "address": address, "messages": [message] }] });
    let answer = import(server, &document.to_string());
    assert_eq!(answer.status, 200, "{}", answer.text());
}

/// Sends a mail document to the import of the management API.
fn import(server: &Instance, document: &str) -> Answer {
    let body = format!(r#"{{"document":{document}}}"#);
    server.call("POST", MAIL, None, Some(&body))
}

/// Exports every inbox through the management API, as the body of the reply.
fn export(server: &Instance) -> String {
    let answer = server.call("GET", MAIL, None, None);
    assert_eq!(answer.status, 200, "{}", answer.text());
    String::from_utf8(answer.body).expect("the export is text")
}

#[test]
fn an_export_is_refused_only_when_it_is_too_large_to_import_back() {
    let server = Instance::start(BIN, &["--service", "mail"]);
    let half = LARGEST_EXPORT / 2;
    fill(&server, ALEX, half);
    fill(&server, BLAIR, 0);
    let rest = LARGEST_EXPORT - export(&server).len();

    fill(&server, BLAIR, rest);
    let largest = export(&server);
    assert_eq!(largest.len(), LARGEST_EXPORT);
    fill(&server, ALEX, 0);
    fill(&server, BLAIR, 0);
    let answer = import(&server, &largest);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(
        export(&server) == largest,
        "the export imports back unchanged"
    );

    let larger = largest.replacen(r#""text":"x"#, r#""text":"xx"#, 1);
    assert_eq!(larger.len(), LARGEST_EXPORT + 1);
    let answer = import(&server, &larger);
    assert_eq!(answer.status, 413, "{}", answer.text());
    assert_eq!(answer.json()["error"]["code"], "TooLarge");

    fill(&server, BLAIR, rest + 1);
    let refused = server.call("GET", MAIL, None, None);
    let message = "The mail document is 16777204 bytes. An import takes at most 16 MiB (16777216 bytes) including its 13-byte wrapper, so this export would not import back. The inboxes are unchanged: read them with 'azure-double mail list --address <address>' and 'azure-double mail show', or delete messages to make the document smaller.";
    assert_eq!(refused.status, 413);
    assert_eq!(
        refused.json(),
        json!({ "error": { "code": "TooLarge", "message": message } })
    );
    let command = server.run(&["mail", "export"]);
    assert_eq!(command.status.code(), Some(1));
    assert_eq!(stderr(&command), format!("TooLarge: {message}\n"));
    assert!(command.stdout.is_empty(), "a refused export prints no mail");

    let kept = server.run_json(&["mail", "show", "--address", BLAIR, "--id", "1"]);
    assert_eq!(kept["text"].as_str().map(str::len), Some(rest + 1));
    let deleted = server.run(&["mail", "delete", "--address", BLAIR, "--id", "1"]);
    assert_eq!(deleted.status.code(), Some(0), "{}", stderr(&deleted));
    let smaller: Value = serde_json::from_str(&export(&server)).expect("the export is JSON");
    assert_eq!(smaller["inboxes"][0]["address"], ALEX);
    assert_eq!(
        smaller["inboxes"][0]["messages"][0]["text"]
            .as_str()
            .map(str::len),
        Some(half)
    );
    assert_eq!(
        smaller["inboxes"][1],
        json!({ "address": BLAIR, "messages": [] })
    );
}
