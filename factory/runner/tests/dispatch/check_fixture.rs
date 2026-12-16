//! `runner summary` prints, for each record the evidence check's tests use, exactly the run
//! section of the description those tests accept. The check takes each piece from the runner's
//! library, so this test ties the hand-written descriptions to what the command line prints.

use crate::support::{CLOCK, Scratch};
use std::{fs, process::Command};

/// The evidence check's fixtures: a name for each, its record, and the description that shows it.
const FIXTURES: [(&str, &str, &str); 2] = [
    (
        "completed",
        include_str!("../../../checks/evidence/tests/fixtures/record.json"),
        include_str!("../../../checks/evidence/tests/fixtures/body.md"),
    ),
    (
        "blocked",
        include_str!("../../../checks/evidence/tests/fixtures/blocked-record.json"),
        include_str!("../../../checks/evidence/tests/fixtures/blocked-body.md"),
    ),
];

/// The run each fixture records.
const RUN: &str = "queue-messages-1";

/// The home directory of the user the completed fixture's run belongs to. The summary runs with
/// it as its home directory and still shows no folder under it.
const HOME: &str = "/home/operator";

/// The commits the completed run's two actions produced, in place of the fixtures' placeholders.
const FIX: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";
const DOCS: &str = "9c1185a5c5e9fc54612808977ee8f548b2258d31";

/// For each fixture, `runner summary` with `/home/operator` as the home directory prints the
/// description's `### Workflow run` section through its last action, byte for byte.
pub(crate) fn summary_matches_the_evidence_check_fixture() {
    for (name, record, body) in FIXTURES {
        let scratch = Scratch::new(&format!("check-fixture-{name}"));
        let fill = |text: &str| {
            text.replace("<fix-commit>", FIX)
                .replace("<docs-commit>", DOCS)
        };
        let dir = scratch.state.join("runs").join(RUN).join("record");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("1.json"), fill(record)).unwrap();

        let out = Command::new(env!("CARGO_BIN_EXE_runner"))
            .arg("summary")
            .arg("--state")
            .arg(&scratch.state)
            .args(["--run", RUN])
            .env_remove("FACTORY_RUNNER_MINUTE")
            .env("HOME", HOME)
            .env("USERPROFILE", HOME)
            .env_remove(CLOCK)
            .output()
            .unwrap();
        let printed = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(printed, section(&fill(body)), "{name}");
    }
}

/// The description's `### Workflow run` section, up to the next second-level heading, with the
/// one final newline the command line prints.
fn section(body: &str) -> String {
    let start = body.find("### Workflow run").unwrap();
    let rest = &body[start..];
    let end = rest.find("\n## ").unwrap_or(rest.len());
    format!("{}\n", rest[..end].trim_end())
}
