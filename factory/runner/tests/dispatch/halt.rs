//! A failed attempt that another attempt can't fix stops its step instead of spending the
//! step's remaining attempts.
use crate::executable_copy::copy_executable;
use crate::shipped::{production_inputs, repo};
use crate::support::{BUILD, Scratch, text};
use serde_json::{Value, json};
use std::{fs, process::Output};

/// One build step that reads the run input `scope`, retries itself, and has three attempts.
/// Its check exits 5 naming an input when the output asks for one.
const NEEDS: &str = r#"
name: flow
inputs: [scope]
required_checks: [scenarios]
start: build
steps:
  - id: build
    kind: agent
    agent: Rowan
    inputs: [scope]
    output_schema: result.schema.json
    validation: [needs, needs, build.json, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: build }
    limits: { attempts: 3, minutes: 5, spending: 5 }
    after_interruption: { mode: rerun }
"#;

/// A failed output the agent can fix.
const WRONG: &str = "{\"build\": 0}\n";

/// A scratch run of `NEEDS` with a copy of this binary as the check program `needs`.
fn needs(test: &str) -> Scratch {
    let scratch = Scratch::new(test);
    fs::write(scratch.work.join("flow.yaml"), NEEDS).unwrap();
    let dir = scratch.root.join("checks");
    fs::create_dir_all(&dir).unwrap();
    let name = format!("needs{}", std::env::consts::EXE_SUFFIX);
    copy_executable(&std::env::current_exe().unwrap(), &dir.join(name));
    scratch.use_checks(&dir);
    scratch
}

/// The block `out` ended the run with, after asserting that it blocked the run at the build.
fn blocked(out: &Output, cause: &str) -> Value {
    let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    assert_eq!(out.status.code(), Some(3), "{shown}");
    let last: Value = serde_json::from_str(text(&out.stdout).lines().last().unwrap()).unwrap();
    let block = last["blocked"].clone();
    assert_eq!(
        (&block["step"], &block["cause"]),
        (&json!("build"), &json!(cause)),
        "{shown}"
    );
    block
}

/// A check that finds what only the run input `scope` fixes blocks the run after the first
/// attempt, naming `scope` and the finding, instead of retrying the agent. Supplying a new
/// `scope` lets the run go on.
pub(crate) fn input_only_finding_blocks_on_the_input() {
    let scratch = needs("input-only");
    scratch.answers(&json!({
        "build": [{ "output": "{\"needs\": \"scope\"}\n", "spent": 1 }, { "output": BUILD, "spent": 1 }],
    }));
    let block = blocked(&scratch.start("input-only", "20"), "missing-input");
    assert_eq!(scratch.dispatched_steps(), ["build"]);
    let when = block["resume_when"].as_str().unwrap();
    assert!(when.starts_with("a corrected `scope`: "), "{when}");
    assert!(
        when.contains("`scope` names nothing this step can build"),
        "{when}"
    );

    fs::write(scratch.work.join("scope.txt"), "gadgets\n").unwrap();
    scratch.ok("input-only", "supply", &["--input", "scope=scope.txt"]);
    let out = scratch.resume("input-only");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["build", "build"]);
}

/// A check that can't provision its environment blocks the run without using an attempt, even
/// when the step has attempts left. Resuming checks the same output again with no new dispatch,
/// and `revalidate` records nothing for such a check. What a parked check reported stays with
/// the result, once.
pub(crate) fn unprovisioned_check_parks_and_rechecks_the_same_output() {
    let scratch = needs("unprovisioned");
    let missing = scratch.work.join("cache-missing");
    fs::write(&missing, "report: `late` failed once\n").unwrap();
    scratch.answers(&json!({ "build": [{ "output": BUILD, "spent": 1 }] }));
    let first = scratch.start("unprovisioned", "20");
    for out in [first, scratch.resume("unprovisioned")] {
        let block = blocked(&out, "environment");
        let when = block["resume_when"].as_str().unwrap();
        assert!(when.contains("lacks crate diffy 0.5.2"), "{when}");
        assert_eq!(scratch.status("unprovisioned")["results"], json!([]));
        assert_eq!(scratch.dispatched_steps(), ["build"]);
    }
    let out = scratch.invoke("unprovisioned", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    let said = text(&out.stderr);
    assert!(said.contains("repair the environment"), "{said}");
    fs::remove_file(&missing).unwrap();
    let out = scratch.resume("unprovisioned");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["build"]);
    let results = scratch.status("unprovisioned")["results"].clone();
    assert_eq!(results.as_array().unwrap().len(), 1, "{results}");
    assert_eq!(results[0]["attempt"], 1, "{results}");
    assert_eq!(results[0]["reports"], json!(["`late` failed once"]));

    fs::write(&missing, "").unwrap();
    let out = scratch.invoke("unprovisioned", "revalidate", &[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert_eq!(scratch.status("unprovisioned")["results"], results);
}

/// A command step whose command can't provision its environment blocks the same way, and runs
/// the same attempt again on resume.
pub(crate) fn unprovisioned_command_step_parks_without_an_attempt() {
    let scratch = needs("unprovisioned-command");
    let flow = NEEDS.replace(
        "    kind: agent\n    agent: Rowan\n",
        "    kind: command\n    command: [needs, needs, build.json, build.json]\n",
    );
    let flow = flow.replace(
        "needs, needs, build.json, \"{output}\"",
        "needs, needs, empty, \"{output}\"",
    );
    fs::write(scratch.work.join("flow.yaml"), flow).unwrap();
    fs::write(scratch.work.join("empty"), "").unwrap();
    let missing = scratch.work.join("cache-missing");
    fs::write(&missing, "").unwrap();
    blocked(&scratch.start("unprovisioned-command", "20"), "environment");
    assert_eq!(
        scratch.status("unprovisioned-command")["results"],
        json!([])
    );
    fs::remove_file(&missing).unwrap();
    let out = scratch.resume("unprovisioned-command");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let results = scratch.status("unprovisioned-command")["results"].clone();
    assert_eq!(results[0]["attempt"], 1, "{results}");
}

/// An attempt that returns the same output as the attempt before it, and gets the same findings,
/// stops the step before a third attempt, naming both attempts and the repeated finding.
pub(crate) fn repeated_output_and_findings_stop_retrying() {
    let scratch = needs("repeated");
    let wrong = json!({ "output": WRONG, "spent": 1 });
    scratch.answers(&json!({
        "build": [wrong, wrong, { "output": BUILD, "spent": 1 }],
    }));
    let block = blocked(&scratch.start("repeated", "20"), "attempts");
    assert_eq!(scratch.dispatched_steps(), ["build", "build"]);
    let when = block["resume_when"].as_str().unwrap();
    assert!(
        when.contains("attempts 1 and 2 returned the same output"),
        "{when}"
    );
    assert!(when.contains("differs from `build.json`"), "{when}");
}

/// An evaluation whose `output_failure` transition leads back to itself is compared the same
/// way: the same rejected output twice stops it before a third attempt.
pub(crate) fn repeated_own_output_failure_stops_retrying() {
    let scratch = Scratch::new("repeated-own");
    let flow = NEEDS
        .replace("needs, needs, build.json", "graded, graded, build.json")
        .replace(
            "failure: build }",
            "failure: blocked, output_failure: build }",
        );
    fs::write(scratch.work.join("flow.yaml"), flow).unwrap();
    let dir = scratch.root.join("checks");
    fs::create_dir_all(&dir).unwrap();
    let name = format!("graded{}", std::env::consts::EXE_SUFFIX);
    copy_executable(&std::env::current_exe().unwrap(), &dir.join(name));
    scratch.use_checks(&dir);
    let own = json!({ "output": "{\"verdict\": \"own\"}\n", "spent": 1 });
    scratch.answers(&json!({ "build": [own, own, own] }));
    blocked(&scratch.start("repeated-own", "20"), "attempts");
    assert_eq!(scratch.dispatched_steps(), ["build", "build"]);
}

/// A finding the agent can fix still retries the step: each attempt returns something different,
/// and the third passes.
pub(crate) fn fixable_finding_still_retries() {
    let scratch = needs("fixable");
    scratch.answers(&json!({
        "build": [
            { "output": WRONG, "spent": 1 },
            { "output": "{\"build\": 2}\n", "spent": 1 },
            { "output": BUILD, "spent": 1 },
        ],
    }));
    let out = scratch.start("fixable", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["build", "build", "build"]);
}

/// An agent that reports it is blocked on a run input the step reads, and whose check fails,
/// blocks the run on that input after the first attempt. A block report that names no such input
/// leaves the step to retry.
pub(crate) fn blocked_reply_naming_an_input_blocks_on_it() {
    let scratch = needs("reply-blocked");
    scratch.answers(&json!({
        "build": [
            { "output": WRONG, "spent": 1, "say": { "blocked": "`scope` lists no widget" } },
            { "output": BUILD, "spent": 1 },
        ],
    }));
    let block = blocked(&scratch.start("reply-blocked", "20"), "missing-input");
    assert_eq!(scratch.dispatched_steps(), ["build"]);
    let when = block["resume_when"].as_str().unwrap();
    assert!(
        when.starts_with(
            "a corrected `scope`: the step's agent reported \"Blocked: `scope` lists no widget\""
        ),
        "{when}"
    );

    let scratch = needs("reply-unnamed");
    scratch.answers(&json!({
        "build": [
            { "output": WRONG, "spent": 1, "say": { "blocked": "the build tool is missing" } },
            { "output": BUILD, "spent": 1 },
        ],
    }));
    let out = scratch.start("reply-unnamed", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["build", "build"]);
}

/// A build step with the production build-the-fake step's inputs blocks on `target-base` when
/// its agent's block report names that input, as for a fix outside the paths the build may
/// change.
pub(crate) fn build_blocked_on_target_base_blocks_on_it() {
    let inputs = production_inputs(&repo(), "build-the-fake");
    let flow = NEEDS
        .replace("inputs: [scope]", &format!("inputs: {inputs}"))
        .replace("limits: { attempts: 3", "limits: { attempts: 2");
    let scratch = needs("target-base");
    fs::write(scratch.work.join("flow.yaml"), &flow).unwrap();
    let reason = "the fix is outside the paths this step may change, so `target-base` blocks it";
    scratch.answers(&json!({
        "build": [
            { "output": WRONG, "spent": 1, "say": { "blocked": reason } },
            { "output": BUILD, "spent": 1 },
        ],
    }));
    let mut args = ["--workflow", "flow.yaml", "--budget", "20"]
        .map(String::from)
        .to_vec();
    for name in inputs.trim_matches(['[', ']']).split(", ") {
        args.extend(["--input".to_owned(), format!("{name}=scope.txt")]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let block = blocked(&scratch.launch("target-base", &args), "missing-input");
    assert_eq!(scratch.dispatched_steps(), ["build"]);
    let when = block["resume_when"].as_str().unwrap();
    assert!(when.starts_with("a corrected `target-base`: "), "{when}");
}
