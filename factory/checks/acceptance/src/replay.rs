//! Replays a service page's demonstrations on the product image, so a page's output comes from
//! the build acceptance accepted and not from whoever wrote the page.
//!
//! The product starts as it does for the suite, with no external network and with the suite's
//! link-local addresses, and the boundary probe runs first. Setup runs no command:
//! [`crate::setup::environment`] reads each setup entry as a literal variable assignment that a
//! demonstration expands, and refuses anything else, so nothing the page doesn't show can install
//! a stand-in program, write a configuration file, or leave a process answering in the product's
//! place. One more container from the product image then joins the run's network namespace with
//! a read-only file system, receives only those variables beside the image's own, and runs the
//! demonstrations in order in one shell, in a new empty directory under the container's own
//! temporary file system that is also its home directory. Each command's standard output and
//! standard error, together, and its exit status go into the transcript.
//!
//! What a demonstration itself does shows on the page. That includes a command that prints text
//! of its own, such as `echo`, and one that reads the script's marker from its command line and
//! prints lines that look like a later command's result; the replay doesn't stop either.

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{Run, output};
use crate::session::{self, Product};
use crate::setup;
use crate::suite::Suite;

#[cfg(test)]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

/// What to replay: the setup's variable assignments, then the demonstrations, each a shell
/// command.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The variable assignments the demonstrations run with, which [`setup::environment`] reads.
    pub setup: Vec<String>,
    /// The commands the page shows, in page order.
    pub demonstrations: Vec<String>,
}

/// `text` as one single-quoted shell word.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The script the replay container runs with `bash --noprofile --norc -c`. It makes a new empty
/// directory its working and home directory, then runs each demonstration there in one shell.
/// The directory goes in `TMPDIR`, or `/tmp` without one. The script names that place itself
/// because `mktemp` on macOS prefers the user's own temporary folder to `TMPDIR`.
/// `marker` begins every line the script prints around a command's output.
pub fn script(plan: &Plan, marker: &str) -> String {
    let mut shown = String::new();
    for (index, command) in plan.demonstrations.iter().enumerate() {
        let _ = write!(
            shown,
            "printf '%s begin {index}\\n' {m}\neval -- {} </dev/null\n\
             printf '\\n%s end {index} %s\\n' {m} \"$?\"\n",
            quote(command),
            m = quote(marker),
        );
    }
    format!(
        "exec 2>&1\n\
         cd \"$(mktemp -d \"${{TMPDIR:-/tmp}}/tmp.XXXXXXXXXX\")\" || exit 97\n\
         export HOME=\"$PWD\"\n\
         bash --noprofile --norc -c {shown} demonstrations </dev/null\n\
         exit 0\n",
        shown = quote(&shown),
    )
}

/// The text `printed` holds between `start` and `end`, found from `from`, the exit status after
/// `end` up to the end of its line, and where the search goes on.
fn between(printed: &str, from: usize, start: &str, end: &str) -> Option<(String, Value, usize)> {
    let begins = from + printed.get(from..)?.find(start)? + start.len();
    let ends = begins + printed[begins..].find(end)?;
    let after = ends + end.len();
    let line = printed[after..]
        .find('\n')
        .map_or(printed.len(), |n| after + n);
    let status = printed[after..line]
        .trim()
        .parse::<i64>()
        .map_or(Value::Null, Value::from);
    Some((printed[begins..ends].to_owned(), status, line))
}

/// The transcript's `demonstrations` from what the script printed. A command the script never
/// reached has no exit status and no output.
pub fn transcript(plan: &Plan, printed: &str, marker: &str) -> Value {
    let mut at = 0;
    let mut shown = Vec::new();
    for (index, command) in plan.demonstrations.iter().enumerate() {
        let start = format!("{marker} begin {index}\n");
        let end = format!("\n{marker} end {index} ");
        let (output, status) = match between(printed, at, &start, &end) {
            Some((output, status, next)) => {
                at = next;
                (output, status)
            }
            None => (String::new(), Value::Null),
        };
        shown.push(json!({"command": command, "status": status, "output": output}));
    }
    json!(shown)
}

/// Starts the product, confirms the boundary, replays `plan` in its namespace, and records the
/// transcript in `report`. A boundary finding stops the replay and goes into `reasons`. The
/// caller refuses the setup [`setup::environment`] refuses before any container starts.
pub fn replay(
    plan: &Plan,
    product: &Product<'_>,
    suite: &Suite,
    timeout: &str,
    run: &mut Run,
    report: &mut Value,
    reasons: &mut Vec<String>,
) -> Result<(), String> {
    let variables = setup::environment(&plan.setup, &plan.demonstrations)
        .map_err(|refused| refused.join("; "))?;
    let images = session::resolve_images([product.image, suite.tools.as_str()])?;
    report["images"] = json!(images);
    let namespace = session::start(product, suite, &images, run, report)?;
    if !namespace.probe(run, "boundary", &[suite.product.ready], report, reasons)? {
        return Ok(());
    }
    // The run ID ends in a random number, so the page's author can't know the marker. A command
    // can still read it from the script's command line while it runs; see the module comment.
    let marker = format!("replay-{}", run.id);
    let mut command = run.container("demonstrations", &namespace.shared, &variables)?;
    command
        .args(["--read-only", "--read-only-tmpfs=true"])
        .args(["--timeout", timeout, "--entrypoint", "bash"])
        .arg(&images[product.image])
        .args(["--noprofile", "--norc", "-c"])
        .arg(script(plan, &marker));
    let printed = output(&mut command)?;
    report["setup"] = json!({"commands": plan.setup, "status": 0, "output": ""});
    report["demonstrations"] = transcript(plan, &printed, &marker);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::scratch::Scratch;
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn plan() -> Plan {
        Plan {
            setup: vec!["export ENDPOINT=http://127.0.0.1:8080".to_owned()],
            demonstrations: vec![
                "curl -s \"$ENDPOINT/a\"".to_owned(),
                "echo 'it'\"'\"'s'".to_owned(),
                "never".to_owned(),
            ],
        }
    }

    /// A local Bash. On Windows it is the one Git installs, because `bash` on `PATH` there can
    /// start a Linux distribution that doesn't see this process's variables.
    fn bash() -> Command {
        if cfg!(windows) {
            let exec = Command::new("git").arg("--exec-path").output().unwrap();
            let exec = PathBuf::from(String::from_utf8(exec.stdout).unwrap().trim());
            let git = exec.ancestors().nth(3).unwrap();
            Command::new(git.join("bin").join("bash.exe"))
        } else {
            Command::new("bash")
        }
    }

    /// Runs the replay script for `plan` in a local Bash, as the replay container does, with the
    /// variables the setup gives, `home` as the inherited home directory, and `temporary` as the
    /// folder where `mktemp` makes the fresh one, and returns the transcript of what it printed.
    fn run(plan: &Plan, home: &Path, temporary: &Path) -> Value {
        let variables = setup::environment(&plan.setup, &plan.demonstrations).unwrap();
        let ran = bash()
            .args(["--noprofile", "--norc", "-c"])
            .arg(script(plan, "replay-test-7"))
            .env("HOME", home)
            .env("TMPDIR", temporary)
            .envs(&variables)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{ran:?}");
        transcript(
            plan,
            &String::from_utf8(ran.stdout).unwrap(),
            "replay-test-7",
        )
    }

    #[test]
    fn quoting_keeps_single_quotes_in_one_word() {
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn the_script_runs_each_demonstration_in_a_fresh_home_and_records_its_status() {
        let scratch = Scratch::new("replay", "home");
        let (home, temporary) = (scratch.path("home"), scratch.path("temporary"));
        fs::create_dir(&home).unwrap();
        fs::create_dir(&temporary).unwrap();
        fs::write(home.join(".curlrc"), "write-out = \"fabricated\"\n").unwrap();
        let plan = Plan {
            setup: vec!["export ENDPOINT=http://127.0.0.1:8080".to_owned()],
            demonstrations: vec![
                "printf '%s\\n' \"$ENDPOINT\"".to_owned(),
                "ls -A \"$HOME\"; [ \"$HOME\" = \"$PWD\" ] && : >\"$HOME/made\"".to_owned(),
                "echo 'it'\"'\"'s'; echo warning >&2; (exit 3)".to_owned(),
                "exit 4".to_owned(),
                "echo never".to_owned(),
            ],
        };
        let shown = run(&plan, &home, &temporary);
        let shown: Vec<(Value, Value)> = shown
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["status"].clone(), entry["output"].clone()))
            .collect();
        assert_eq!(
            shown,
            [
                (json!(0), json!("http://127.0.0.1:8080\n")),
                (json!(0), json!("")),
                (json!(3), json!("it's\nwarning\n")),
                (Value::Null, json!("")),
                (Value::Null, json!("")),
            ]
        );
        // The fresh home is the one folder the script made, inside the folder the test removes.
        let made: Vec<PathBuf> = fs::read_dir(&temporary)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(made.len(), 1, "{made:?}");
        assert!(made[0].join("made").is_file(), "{made:?}");
        assert!(!home.join("made").exists());
        drop(scratch);
        assert!(!temporary.exists());
    }

    #[test]
    fn the_transcript_holds_what_each_command_printed_and_its_status() {
        let printed = "M begin 0\n{\"a\":1}\nM end 0 0\n\
                       M begin 1\nit's\nwarning\n\nM end 1 3\n";
        let shown = transcript(&plan(), printed, "M");
        assert_eq!(shown[0]["output"], "{\"a\":1}");
        assert_eq!(shown[0]["status"], 0);
        assert_eq!(shown[1]["output"], "it's\nwarning\n");
        assert_eq!(shown[1]["status"], 3);
        assert_eq!(shown[2]["command"], "never");
        assert_eq!(shown[2]["status"], Value::Null);
        assert_eq!(shown[2]["output"], "");
    }

    #[test]
    fn printed_text_without_the_marker_is_not_a_transcript() {
        let printed = "x begin 0\nfake\nx end 0 0\n";
        let shown = transcript(&plan(), printed, "M");
        assert_eq!(shown[0]["status"], Value::Null);
    }
}
