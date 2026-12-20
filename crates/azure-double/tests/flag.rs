//! Runs `azure-double start` and turns feature flags on and off the way a test harness does, with
//! the `azure-double flag` commands and the `/api/management/flags` routes.
//!
//! Every surface reads the one declaration, `FLAGS` in `azure-double-flags`, and the instance's one
//! flag state, so a flag turned on through one surface reads back as on through the others.

#[path = "support/child_process.rs"]
#[expect(dead_code, reason = "these tests read only the first line")]
mod child_process;
#[path = "support/instance.rs"]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::process::Output;

use azure_double_flags::{FLAGS, TEST};
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The flag `name` as `GET /api/management/flags/{name}` returns it.
fn read(server: &Instance, name: &str) -> Value {
    let answer = server.call("GET", &format!("/api/management/flags/{name}"), None, None);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let item = answer.json();
    assert_eq!(
        answer.header("etag").expect("an ETag header"),
        item["etag"].as_str().expect("an etag field"),
        "the ETag header and the etag field agree"
    );
    item
}

#[test]
fn the_api_and_the_command_line_list_every_declared_flag() {
    let server = Instance::start(BIN, &[]);

    let answer = server.call("GET", "/api/management/flags", None, None);

    assert_eq!(answer.status, 200, "{}", answer.text());
    let listed = answer.json();
    let items = listed.as_array().expect("a JSON array");
    assert_eq!(items.len(), FLAGS.len(), "{listed}");
    for (flag, item) in FLAGS.iter().zip(items) {
        assert_eq!(item["name"], flag.name, "{item}");
        assert_eq!(item["description"], flag.description, "{item}");
        assert_eq!(item["added"], flag.added.to_string(), "{item}");
        assert_eq!(
            item.get("onByDefault").and_then(Value::as_str),
            flag.on_by_default
                .map(|version| version.to_string())
                .as_deref(),
            "{item}"
        );
        assert_eq!(item["removeBy"], flag.remove_by.to_string(), "{item}");
        assert_eq!(item["on"], flag.on_by_default.is_some(), "{item}");
        assert!(item["etag"].is_string(), "{item}");
    }
    assert_eq!(
        server.run_json(&["flag", "list"]),
        listed,
        "the command prints the API's JSON"
    );

    let output = server.run(&["flag", "list"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let row = text
        .lines()
        .find(|line| line.starts_with("test "))
        .unwrap_or_else(|| panic!("a row for the test flag: {text}"));
    for column in ["0.1.0", "1.0.0", "false"] {
        assert!(row.contains(column), "{column} in {row}");
    }
}

#[test]
fn a_change_through_either_surface_reads_back_through_the_other() {
    let server = Instance::start(BIN, &[]);
    assert_eq!(read(&server, TEST)["on"], false);

    let on = server.run_json(&["flag", "set", "--name", TEST, "--on", "true"]);
    assert_eq!(on["on"], true, "{on}");
    let shown = read(&server, TEST);
    assert_eq!(
        shown["on"], true,
        "the API reads the command's change: {shown}"
    );
    assert_eq!(shown["etag"], on["etag"]);

    let body = json!({ "on": false }).to_string();
    let off = server.call("PUT", "/api/management/flags/test", None, Some(&body));
    assert_eq!(off.status, 200, "{}", off.text());
    assert_eq!(off.json()["on"], false);
    let shown = server.run_json(&["flag", "show", "--name", TEST]);
    assert_eq!(
        shown["on"], false,
        "the command reads the API's change: {shown}"
    );
    assert_eq!(shown["etag"], off.json()["etag"]);
    let listed = server.run_json(&["flag", "list"]);
    assert_eq!(listed[0], shown, "list and show agree");
}

#[test]
fn a_flag_change_stays_in_one_instance_until_it_stops() {
    let first = Instance::start(BIN, &[]);
    let second = Instance::start(BIN, &[]);
    assert_ne!(first.endpoint("portal"), second.endpoint("portal"));
    let default = FLAGS
        .iter()
        .find(|flag| flag.name == TEST)
        .expect("the declared test flag");
    let default_on = default.on_by_default.is_some();
    let first_before = read(&first, TEST);
    let second_before = read(&second, TEST);
    assert_eq!(first_before["on"], default_on);
    assert_eq!(second_before["on"], default_on);

    let body = json!({ "on": !default_on }).to_string();
    let changed = first.call("PUT", "/api/management/flags/test", None, Some(&body));
    assert_eq!(changed.status, 200, "{}", changed.text());
    let first_after = read(&first, TEST);
    assert_eq!(first_after["on"], !default_on);
    assert_ne!(first_after["etag"], first_before["etag"]);
    assert_eq!(read(&second, TEST), second_before);

    drop(first);
    let restarted = Instance::start(BIN, &[]);
    assert_eq!(read(&restarted, TEST), first_before);
    assert_eq!(read(&second, TEST), second_before);
}

/// A change can require the etag its caller last read, so two harnesses sharing an instance
/// don't overwrite each other's flags unknowingly.
#[test]
fn a_change_at_a_stale_etag_is_refused() {
    let server = Instance::start(BIN, &[]);
    let before = read(&server, TEST);
    let etag = before["etag"].as_str().expect("an etag");
    let on = server.call(
        "PUT",
        "/api/management/flags/test",
        Some(etag),
        Some(r#"{"on":true}"#),
    );
    assert_eq!(on.status, 200, "{}", on.text());

    let stale = server.call(
        "PUT",
        "/api/management/flags/test",
        Some(etag),
        Some(r#"{"on":false}"#),
    );
    assert_eq!(stale.status, 412, "{}", stale.text());
    assert_eq!(stale.json()["error"]["code"], "PreconditionFailed");
    let output = server.run(&[
        "flag",
        "set",
        "--name",
        TEST,
        "--on",
        "false",
        "--if-match",
        etag.trim_matches('"'),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("PreconditionFailed: "),
        "{}",
        stderr(&output)
    );
    let after = read(&server, TEST);
    assert_eq!(after["on"], true, "the flag is unchanged");
    assert_eq!(after["etag"], on.json()["etag"]);
}

/// A name no flag has is refused with a message that says how to see the flags, and a change
/// without its required value is refused before it reaches any flag.
#[test]
fn an_undeclared_flag_or_a_missing_value_is_refused() {
    let server = Instance::start(BIN, &[]);

    for (method, body) in [("GET", None), ("PUT", Some(r#"{"on":true}"#))] {
        let answer = server.call(method, "/api/management/flags/no-such-flag", None, body);
        assert_eq!(answer.status, 404, "{method}: {}", answer.text());
        let answered = answer.json();
        let error = &answered["error"];
        assert_eq!(error["code"], "NotFound", "{error}");
        let message = error["message"].as_str().unwrap_or_default();
        assert!(message.contains("azure-double flag list"), "{error}");
    }
    let output = server.run(&["flag", "show", "--name", "no-such-flag"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("NotFound: "),
        "{}",
        stderr(&output)
    );

    let missing = server.call("PUT", "/api/management/flags/test", None, Some("{}"));
    assert_eq!(missing.status, 400, "{}", missing.text());
    assert_eq!(read(&server, TEST)["on"], false, "the flag is unchanged");
}

#[test]
fn a_non_boolean_flag_value_is_refused_without_a_change() {
    let server = Instance::start(BIN, &[]);
    let before = read(&server, TEST);
    assert_eq!(before["on"], false);

    let invalid = server.call(
        "PUT",
        "/api/management/flags/test",
        before["etag"].as_str(),
        Some(r#"{"on":"true"}"#),
    );
    assert_eq!(invalid.status, 400, "{}", invalid.text());
    assert_eq!(invalid.json()["error"]["code"], "InvalidInput");
    assert_eq!(read(&server, TEST), before);
}
