//! Runs the built example executables with the listener the example provider declares, and names
//! that listener with `--host` in the commands that filter requests and set fault rules.

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "../../azure-double/tests/support/child.rs"]
mod child;
#[path = "../../azure-double/tests/support/instance.rs"]
#[expect(
    dead_code,
    reason = "these tests use only part of the shared instance helper"
)]
mod instance;
#[path = "../../azure-double/tests/support/unseeded.rs"]
mod unseeded;

use instance::Instance;
use serde_json::json;

/// The example executable with the fault provider.
const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example-with-faults");
const PATH: &str = "/example/v1.0/listener";

#[test]
fn request_list_filters_by_a_declared_listener() {
    let server = Instance::start(BIN, &["--example-port", "0"]);
    assert_eq!(server.send("example", "GET", PATH, &[]).status, 200);
    assert_eq!(server.send("graph", "GET", PATH, &[]).status, 501);

    for name in ["example", "EXAMPLE"] {
        let logged = server.run_json(&["request", "list", "--host", name]);
        let rows = logged.as_array().expect("a list of requests");
        assert_eq!(rows.len(), 1, "{logged}");
        assert_eq!(rows[0]["host"], "example", "{logged}");
        assert_eq!(rows[0]["answeredBy"], "route:listener", "{logged}");
        assert_eq!(rows[0]["path"], PATH, "{logged}");
        assert_eq!(rows[0]["status"], 200, "{logged}");
    }
}

#[test]
fn a_fault_rule_answers_on_a_declared_listener() {
    let server = Instance::start(BIN, &["--example-port", "0"]);
    let rule = server.run_json(&[
        "fault",
        "set",
        "--name",
        "example-busy",
        "--host",
        "example",
        "--path",
        PATH,
        "--status",
        "503",
        "--body",
        r#"{"error":"busy"}"#,
        "--count",
        "1",
    ]);
    assert_eq!(rule["host"], "example", "{rule}");

    assert_eq!(
        server.send("graph", "GET", PATH, &[]).status,
        501,
        "the rule answers only its own listener"
    );
    let busy = server.send("example", "GET", PATH, &[]);
    assert_eq!(busy.status, 503, "{}", busy.text());
    assert_eq!(busy.json(), json!({"error": "busy"}));
    assert_eq!(server.send("example", "GET", PATH, &[]).status, 200);
}

/// The commands, their help, and the portal's choices offer the listeners this executable
/// declares, even while the opt-in one is off.
#[test]
fn a_host_input_offers_only_the_listeners_the_executable_declares() {
    let server = Instance::start(BIN, &[]);
    assert!(server.ready["endpoints"].get("example").is_none());
    assert_eq!(
        server.run_json(&["request", "list", "--host", "example"]),
        json!([])
    );

    let listing = server.send("portal", "GET", "/api/management", &[]).json();
    for (words, required) in [
        (["request", "list"], &[][..]),
        (
            ["fault", "set"],
            &["--name", "x", "--path", "/", "--count", "1"][..],
        ),
    ] {
        let help = server.run(&[words[0], words[1], "--help"]);
        let help = String::from_utf8(help.stdout).expect("UTF-8 help");
        assert!(help.contains(", or example."), "{help}");
        assert!(!help.contains("queue"), "{help}");

        let command = format!("azure-double {} {}", words[0], words[1]);
        let choices = listing["operations"]
            .as_array()
            .expect("operations")
            .iter()
            .find(|operation| operation["command"] == command)
            .and_then(|operation| operation["input"].as_array())
            .and_then(|inputs| inputs.iter().find(|input| input["name"] == "host"))
            .and_then(|input| input["choices"].as_array())
            .expect("listener choices");
        assert!(
            choices.contains(&json!({"value": "example", "label": "Example"})),
            "{choices:?}"
        );
        // The example declares no Queue listener, and its stream listener carries no HTTP requests.
        for name in ["queue", "exampleStream"] {
            assert!(
                choices.iter().all(|choice| choice["value"] != name),
                "{choices:?}"
            );

            let refused = server.run(&[&words[..], &["--host", name], required].concat());
            assert!(!refused.status.success(), "{refused:?}");
            let error = String::from_utf8(refused.stderr).expect("UTF-8 error");
            assert!(error.contains(&format!("'{name}'")), "{error}");
            assert!(error.contains(", or example."), "{error}");
        }
    }
}
