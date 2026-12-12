//! Checks the built-in `management` command group of the `azure-double` executable.

use std::env;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_azure-double"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double starts")
}

/// The checked-in reference in `docs/` matches what this build's declarations generate.
#[test]
fn reference_page() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/management-reference.md");
    let output = run(&["management", "reference"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let generated = String::from_utf8(output.stdout).expect("UTF-8");
    if env::var_os("UPDATE_REFERENCE").is_some() {
        fs::write(&file, &generated).expect("the reference is written");
    }
    let saved = fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        saved == generated,
        "{} is stale. Regenerate it with UPDATE_REFERENCE=1 cargo test -p azure-double --test management reference_page, and commit the result.",
        file.display()
    );

    let output = run(&["management", "reference", "--output", "json"]);
    assert_eq!(output.status.code(), Some(0));
    let listing: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(listing, json!({ "operations": [] }));
}

/// The group explains itself and rejects what it doesn't know, the way every group does.
#[test]
fn management_group_help_and_usage_errors() {
    for args in [&["management"][..], &["management", "--help"]] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        let help = String::from_utf8(output.stdout).expect("UTF-8");
        assert!(
            help.starts_with("Usage: azure-double management reference"),
            "{help}"
        );
    }
    for (args, expected) in [
        (
            &["management", "nonesuch"][..],
            "Unknown management command or option \"nonesuch\"",
        ),
        (
            &["management", "reference", "--output", "yaml"],
            "Unsupported output format \"yaml\"",
        ),
        (
            &["management", "reference", "--output"],
            "Missing a value for \"--output\"",
        ),
        (
            &["management", "reference", "extra"],
            "Unexpected argument \"extra\"",
        ),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(output.stdout, b"", "{args:?}");
        assert_eq!(
            String::from_utf8(output.stderr).expect("UTF-8"),
            format!("{expected}. Run 'azure-double management --help' for usage.\n"),
            "{args:?}"
        );
    }
}

/// Without declared operations, the help lists the `management` group and no management
/// commands.
#[test]
fn help_without_operations_lists_no_management_commands() {
    let help = String::from_utf8(run(&["--help"]).stdout).expect("UTF-8");
    assert!(
        help.lines()
            .any(|line| line.trim_start().starts_with("management ")),
        "{help}"
    );
    assert!(!help.contains("Management commands:"), "{help}");
}
