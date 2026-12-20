//! Replays a service page's demonstrations on the product image, so a page's output comes from
//! the build acceptance accepted and not from whoever wrote the page.
//!
//! The product starts as it does for the suite, with no network, and the boundary probe runs
//! first. One more container from the product image joins the product's namespace and runs a
//! shell script. The script runs the setup commands in one shell, with every variable they set
//! exported, then stops every process the setup left running, so no stand-in server answers in
//! the product's place. It then runs each demonstration in order in a second shell, which
//! starts in the same directory and receives the variables the setup set, except those that
//! choose which programs or configuration files a command loads. Each command's standard output
//! and standard error, together, and its exit status go into the transcript.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{Run, output};
use crate::session::{self, Product};
use crate::suite::Suite;

/// What to replay: the setup commands, then the demonstrations, each a shell command.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// The commands that prepare the demonstrations.
    pub setup: Vec<String>,
    /// The commands the page shows, in page order.
    pub demonstrations: Vec<String>,
}

/// Variables the setup may not pass to the demonstrations, because they choose which programs,
/// libraries, or configuration files the shell and its commands load. A pattern ends with `*`.
const WITHHELD: &str = "PATH|HOME|PWD|OLDPWD|SHLVL|_|IFS|ENV|BASH*|SHELLOPTS|CDPATH|GLOBIGNORE|\
                        EXECIGNORE|POSIXLY_CORRECT|PROMPT_COMMAND*|PS[0-9]|LD_*|CURL_HOME|XDG_*";

/// `text` as one single-quoted shell word.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The script the replay container runs with `bash --noprofile --norc -c`. `marker` begins every
/// line the script prints around a command's output.
pub fn script(plan: &Plan, marker: &str) -> String {
    let mut setup = String::from("set -a\n");
    for command in &plan.setup {
        let _ = writeln!(setup, "eval -- {} </dev/null || exit $?", quote(command));
    }
    setup.push_str("env -0 >\"$1\"\n");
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
         cd \"$(mktemp -d)\" || exit 97\n\
         variables=\"$PWD/.replay-environment\"\n\
         printf '%s setup\\n' {m}\n\
         bash --noprofile --norc -c {setup} setup \"$variables\" </dev/null\n\
         status=$?\n\
         kill -9 -1 2>/dev/null\n\
         printf '\\n%s setup-end %s\\n' {m} \"$status\"\n\
         if [ -f \"$variables\" ]; then\n\
         while IFS= read -r -d '' entry; do\n\
         case ${{entry%%=*}} in\n\
         ''|[0-9]*|*[!A-Za-z0-9_]*|{WITHHELD}) ;;\n\
         *) export \"$entry\" ;;\n\
         esac\n\
         done <\"$variables\"\n\
         rm -f \"$variables\"\n\
         fi\n\
         bash --noprofile --norc -c {shown} demonstrations </dev/null\n\
         exit 0\n",
        m = quote(marker),
        setup = quote(&setup),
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

/// The transcript's `setup` and `demonstrations` from what the script printed. A command the
/// script never reached has no exit status and no output.
pub fn transcript(plan: &Plan, printed: &str, marker: &str) -> (Value, Value) {
    let found = between(
        printed,
        0,
        &format!("{marker} setup\n"),
        &format!("\n{marker} setup-end "),
    );
    let (output, status, mut at) = found.unwrap_or((String::new(), Value::Null, 0));
    let setup = json!({"commands": plan.setup, "status": status, "output": output});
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
    (setup, json!(shown))
}

/// Starts the product, confirms the boundary, replays `plan` in its namespace, and records the
/// transcript in `report`. A boundary finding stops the replay and goes into `reasons`.
pub fn replay(
    plan: &Plan,
    product: &Product<'_>,
    suite: &Suite,
    timeout: &str,
    run: &mut Run,
    report: &mut Value,
    reasons: &mut Vec<String>,
) -> Result<(), String> {
    let images = session::resolve_images([product.image, suite.tools.as_str()])?;
    report["images"] = json!(images);
    let namespace = session::start(product, suite, &images, run)?;
    if !namespace.probe(run, "boundary", &[suite.product.ready], report, reasons)? {
        return Ok(());
    }
    // The run ID ends in a random number, so a command can't know the marker before it runs.
    let marker = format!("replay-{}", run.id);
    let mut command = run.container("demonstrations", &namespace.shared, &BTreeMap::new())?;
    command
        .args(["--timeout", timeout, "--entrypoint", "bash"])
        .arg(&images[product.image])
        .args(["--noprofile", "--norc", "-c"])
        .arg(script(plan, &marker));
    let printed = output(&mut command)?;
    let (setup, shown) = transcript(plan, &printed, &marker);
    report["setup"] = setup;
    report["demonstrations"] = shown;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn quoting_keeps_single_quotes_in_one_word() {
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn the_script_runs_setup_then_each_demonstration_in_order() {
        let script = script(&plan(), "M");
        let setup = script.find("export ENDPOINT").unwrap();
        let stop = script.find("kill -9 -1").unwrap();
        let first = script.find("curl -s").unwrap();
        let second = script.find("echo").unwrap();
        assert!(setup < stop && stop < first && first < second, "{script}");
        assert!(script.contains("begin 2"), "{script}");
        assert!(script.ends_with("exit 0\n"), "{script}");
    }

    #[test]
    fn the_transcript_holds_what_each_command_printed_and_its_status() {
        let printed = "M setup\n\nM setup-end 0\n\
                       M begin 0\n{\"a\":1}\nM end 0 0\n\
                       M begin 1\nit's\nwarning\n\nM end 1 3\n";
        let (setup, shown) = transcript(&plan(), printed, "M");
        assert_eq!(setup["status"], 0);
        assert_eq!(setup["output"], "");
        assert_eq!(
            setup["commands"][0],
            "export ENDPOINT=http://127.0.0.1:8080"
        );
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
        let printed = "x setup\n\nx setup-end 0\nx begin 0\nfake\nx end 0 0\n";
        let (setup, shown) = transcript(&plan(), printed, "M");
        assert_eq!(setup["status"], Value::Null);
        assert_eq!(shown[0]["status"], Value::Null);
    }
}
