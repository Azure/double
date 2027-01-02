//! `runner run` behavior through the CLI, with the stand-in as the dispatch program.
use crate::support::{BUILD, FLOW, PLAN, Scratch, start_args, text};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn read(path: &Value) -> String {
    fs::read_to_string(path.as_str().unwrap()).unwrap()
}

fn results<'a>(status: &'a Value, step: &str) -> Vec<&'a Value> {
    status["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|result| result["step"] == step)
        .collect()
}

/// The prompt is the step's template with each input replaced by its retained file, and the
/// record cites the expanded prompt the agent received.
pub(crate) fn dispatch_uses_runner_work_order() {
    let scratch = Scratch::new("order");
    scratch.prompt("plan", "Plan for `{input:scope}`.\n");
    scratch.prompt("build", "Build `{input:plan}` for `{input:scope}`.\n");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.start("order", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let orders = scratch.dispatches();
    let (plan, build) = (&orders[0], &orders[1]);
    assert_eq!(read(&plan["inputs"]["scope"]), "widgets\n");
    assert_eq!(read(&build["inputs"]["plan"]), PLAN);
    let scope = plan["inputs"]["scope"].as_str().unwrap();
    assert_eq!(read(&plan["prompt"]), format!("Plan for `{scope}`.\n"));
    let planned = build["inputs"]["plan"].as_str().unwrap();
    let expected = format!("Build `{planned}` for `{scope}`.\n");
    assert_eq!(read(&build["prompt"]), expected);
    assert_eq!(
        (&plan["agent"], &plan["attempt"], &plan["reserved"]),
        (&json!("Sage"), &json!(1), &json!(3))
    );

    let status = scratch.status("order");
    let cited = results(&status, "build")[0]["prompt"].as_str().unwrap();
    let recorded = fs::read_to_string(scratch.state.join(cited)).unwrap();
    assert_eq!(
        recorded, expected,
        "the record cites the prompt the agent got"
    );
}

/// A one-step flow in the scratch work folder whose step validates with `validation`, a YAML list.
fn one_step(scratch: &Scratch, validation: &str) {
    let flow = format!(
        "name: flow
inputs: [scope]
required_checks: [scenarios]
start: only
steps:
  - id: only
    kind: agent
    agent: Sage
    inputs: [scope]
    output_schema: result.schema.json
    validation: {validation}
    checks: [scenarios]
    transitions: {{ success: complete, failure: only }}
    limits: {{ attempts: 1, minutes: 5, spending: 3 }}
    after_interruption: {{ mode: rerun }}
"
    );
    fs::write(scratch.work.join("flow.yaml"), flow).unwrap();
}

/// A prompt that cites `{check}` gets the step's validation command as an agent runs it on a
/// draft: each input at its retained file, `{output}` at a draft path in the worktree, and
/// `--draft` last.
pub(crate) fn dispatch_renders_the_step_check() {
    let scratch = Scratch::new("check");
    one_step(
        &scratch,
        "[git, diff, --no-index, --quiet, \"{input:scope}\", \"{output}\"]",
    );
    scratch.prompt("only", "Write `{draft}`.\nRun {check}\nDone.\n");
    scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
    let out = scratch.start("check", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let order = &scratch.dispatches()[0];
    let scope = order["inputs"]["scope"].as_str().unwrap();
    let prompt = read(&order["prompt"]);
    let command = prompt
        .lines()
        .find_map(|line| line.strip_prefix("Run "))
        .unwrap();
    let words: Vec<&str> = command.split(' ').collect();
    let draft = words[words.len() - 2];
    assert!(
        Path::new(draft).ends_with("target/factory-draft/only.json"),
        "{prompt}"
    );
    assert_eq!(Path::new(words[0]).file_stem().unwrap(), "git");
    assert!(Path::new(words[0]).is_absolute(), "{prompt}");
    assert_eq!(
        words[1..words.len() - 2],
        ["diff", "--no-index", "--quiet", scope]
    );
    assert_eq!(words[words.len() - 1], "--draft");
    assert!(
        prompt.starts_with(&format!("Write `{draft}`.\n")),
        "{prompt}"
    );
}

/// A step check whose program and arguments the scratch tree passes for the answer `widgets`.
const SCOPE_CHECK: &str = "[git, diff, --no-index, --quiet, \"{input:scope}\", \"{output}\"]";

/// A template whose draft check is a section of its own between two others.
const SECTIONED: &str = "Intro.\n\n## Check your draft\nWrite `{draft}`.\nRun {check}\nThen reply.\n\n\
                         ## Output\nReturn it.\n";

/// Writes agent `name`'s definition where the runner reads it in the scratch working tree.
fn define_agent(scratch: &Scratch, name: &str, text: &str) {
    let dir = scratch.work.join("factory/com.github.copilot/agents");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{name}.agent.md")), text).unwrap();
}

/// A step whose agent has no definition in the working tree gets its draft check section as
/// the template has it, with `{check}` and `{draft}` rendered.
pub(crate) fn agent_without_a_definition_gets_the_draft_check() {
    let scratch = Scratch::new("undefined-agent");
    one_step(&scratch, SCOPE_CHECK);
    scratch.prompt("only", SECTIONED);
    scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
    let out = scratch.start("undefined", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let prompt = read(&scratch.dispatches()[0]["prompt"]);
    let draft = prompt
        .lines()
        .find_map(|line| line.strip_prefix("Write `")?.strip_suffix("`."))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        Path::new(draft).ends_with("target/factory-draft/only.json"),
        "{prompt}"
    );
    assert!(
        prompt.starts_with("Intro.\n\n## Check your draft\nWrite `"),
        "{prompt}"
    );
    assert!(
        prompt.ends_with(" --draft\nThen reply.\n\n## Output\nReturn it.\n"),
        "{prompt}"
    );
}

/// The agent of a `read_only` step runs no command, so its prompt leaves out the draft check
/// section, and its work order says it only reads.
pub(crate) fn a_read_only_step_gets_no_draft_check() {
    let scratch = Scratch::new("read-only");
    one_step(&scratch, SCOPE_CHECK);
    let flow = scratch.work.join("flow.yaml");
    let text = fs::read_to_string(&flow).unwrap();
    let step = "    agent: Sage\n";
    assert!(text.contains(step), "{text}");
    fs::write(
        &flow,
        text.replace(step, &format!("{step}    read_only: true\n")),
    )
    .unwrap();
    scratch.prompt("only", SECTIONED);
    scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
    let out = scratch.start("read-only", "20");
    assert!(
        out.status.success(),
        "{}",
        crate::support::text(&out.stderr)
    );
    let order = &scratch.dispatches()[0];
    assert_eq!(order["read_only"], true);
    assert_eq!(read(&order["prompt"]), "Intro.\n\n## Output\nReturn it.\n");
}

/// An agent whose definition grants Copilot's `shell` group, as definitions did before they
/// named tools, can run the draft check, so its prompt keeps the section.
pub(crate) fn agent_granted_the_shell_group_gets_the_draft_check() {
    let scratch = Scratch::new("shell-group");
    one_step(&scratch, SCOPE_CHECK);
    scratch.prompt("only", SECTIONED);
    define_agent(
        &scratch,
        "sage",
        "---\ndescription: \"Writes scenarios.\"\ntools: [read, shell]\n---\n\n# Sage\n",
    );
    scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
    let out = scratch.start("shell-group", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let prompt = read(&scratch.dispatches()[0]["prompt"]);
    assert!(prompt.contains("## Check your draft\n"), "{prompt}");
}

/// A step whose agent's definition the agent reader rejects, one that lists its tools as a
/// block or lists none, fails the run with the reader's error, which names the definition, and
/// the agent never runs.
pub(crate) fn rejected_agent_definition_fails_the_dispatch() {
    for (case, tools) in [("block", "tools:\n  - shell\n"), ("untooled", "")] {
        let scratch = Scratch::new(&format!("rejected-agent-{case}"));
        one_step(&scratch, SCOPE_CHECK);
        scratch.prompt("only", SECTIONED);
        define_agent(
            &scratch,
            "sage",
            &format!("---\ndescription: \"Writes scenarios.\"\n{tools}---\n\n# Sage\n"),
        );
        scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
        let out = scratch.start("rejected", "20");
        let shown = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
        assert!(!out.status.success(), "{case}: {shown}");
        assert!(
            shown.contains("sage.agent.md")
                && shown.contains("must list its tools, such as tools: [Read, Grep]"),
            "{case}: {shown}"
        );
        assert!(scratch.dispatches().is_empty(), "{case}: {shown}");
    }
}

/// The rendered `{check}` is one shell command whatever the path holds: a folder with a space and
/// a `$` reaches the check as the same words, and the check finds the draft there.
#[cfg(unix)]
pub(crate) fn rendered_check_survives_a_shell() {
    let scratch = Scratch::new("shell $HOME `x` it's");
    one_step(
        &scratch,
        "[sh, -c, \"test -f \\\"$1\\\"\", sh, \"{output}\"]",
    );
    scratch.prompt("only", "Run {check}\n");
    scratch.answers(&json!({ "only": [{ "output": "widgets\n", "spent": 1 }] }));
    let out = scratch.start("shell", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));

    let order = &scratch.dispatches()[0];
    let prompt = read(&order["prompt"]);
    let command = prompt.strip_prefix("Run ").unwrap().trim_end();
    let sh = |script: &str| {
        std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(&scratch.work)
            .output()
            .unwrap()
    };
    let words = sh(&format!("printf '%s\\n' {command}"));
    let words = text(&words.stdout);
    let words: Vec<&str> = words.lines().collect();
    let draft = Path::new(words[words.len() - 2]);
    assert!(
        draft.ends_with("target/factory-draft/only.json"),
        "{prompt}"
    );
    // The runner names the worktree by its real path, which differs from the temporary folder's
    // path where that folder is reached through a link, as it is on macOS.
    let real = |path: &Path| path.canonicalize().unwrap();
    assert!(
        real(draft.parent().unwrap()).starts_with(real(&scratch.root)),
        "{words:?}"
    );
    fs::write(draft, "widgets\n").unwrap();
    let ran = sh(command);
    assert!(ran.status.success(), "{}\n{}", text(&ran.stderr), prompt);
}

/// A run takes every step to completion, records each check, and settles reported spending.
pub(crate) fn run_completes_a_workflow() {
    let scratch = Scratch::new("complete");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": "{\"build\": 0}\n", "spent": 1 }, { "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.start("done", "20");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(stdout.ends_with("run `done` is complete"), "{stdout}");
    assert_eq!(scratch.dispatched_steps(), ["plan", "build", "build"]);

    let status = scratch.status("done");
    assert_eq!(status["status"], "complete");
    assert_eq!(
        status["budget"],
        json!({ "authorized": 20, "spent": 7, "reserved": 0 })
    );
    let build = results(&status, "build");
    assert_eq!(
        (&build[0]["passed"], &build[1]["passed"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(status["repairs"].as_array().unwrap().len(), 1);
    assert_eq!(results(&status, "record")[0]["passed"], true);
}

/// `runner run` ends a run that a branch holds with the whole block from the step's checked
/// output: its cause, the items that need a decision, the input whose new version resumes the run,
/// and what clears it.
pub(crate) fn run_shows_a_held_block() {
    let scratch = Scratch::new("held");
    let schema =
        r#"{"type":"object","properties":{"held":{"type":"boolean"},"block":{"type":"object"}}}"#;
    fs::write(scratch.work.join("result.schema.json"), schema).unwrap();
    let block = json!({
        "cause": "The request names no outcome.",
        "items": [{ "id": "outcome", "needs": "an outcome" }],
        "input": "scope",
        "clears": "One `Outcome:` line in the scope.",
    });
    let plan = format!("{}\n", json!({ "held": true, "block": block }));
    fs::write(scratch.work.join("plan.json"), &plan).unwrap();
    let flow = FLOW.replacen(
        "    transitions: { success: build, failure: plan }\n",
        "    transitions:\n      success: build\n      failure: plan\n      branches:\n        \
         - when: /held\n          to: blocked\n          hold: /block\n",
        1,
    );
    fs::write(scratch.work.join("flow.yaml"), flow).unwrap();
    scratch.answers(&json!({ "plan": [{ "output": plan, "spent": 2 }] }));

    let out = scratch.start("held", "20");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    let line: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    let blocked = &line["blocked"];
    assert_eq!(
        (&blocked["step"], &blocked["resume_when"], &blocked["hold"]),
        (&json!("plan"), &json!("a new `scope` input"), &block)
    );
    assert_eq!(scratch.dispatched_steps(), ["plan"]);
}

/// Kills the runner while the dispatch program is still working on `build`.
pub(crate) fn kill_during_build(scratch: &Scratch, run: &str, budget: &str) {
    let mut child = scratch.spawn(run, budget);
    scratch.wait_while_running(&mut child, "started");
    child.kill().unwrap();
    child.wait().unwrap();
    scratch.release();
    scratch.wait_for("done");
    let status = scratch.status(run);
    assert_eq!(status["pending"]["step"], "build", "{status}");
}

/// After a kill, a resumed run reuses completed steps, starts a new attempt for the interrupted
/// one, and counts the interrupted reservation as spent.
pub(crate) fn resume_after_kill_skips_completed_steps() {
    let scratch = Scratch::new("resume");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    kill_during_build(&scratch, "killed", "20");

    let out = scratch.resume("killed");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build", "build"]);
    let attempts: Vec<Value> = scratch.dispatches()[1..]
        .iter()
        .map(|order| order["attempt"].clone())
        .collect();
    assert_eq!(attempts, [json!(1), json!(2)]);

    let status = scratch.status("killed");
    assert_eq!(status["status"], "complete");
    assert_eq!(results(&status, "plan").len(), 1, "plan ran once");
    let build = results(&status, "build");
    assert_eq!(build[0]["output"], Value::Null);
    assert_eq!(
        (&build[0]["spent"], &build[1]["passed"]),
        (&json!(5), &json!(true))
    );
    assert_eq!(status["budget"]["spent"], 11);
}

/// A workflow whose one step runs the flow workflow, which the runner reads from `flow.yaml`
/// beside it.
const CALLING: &str = r#"
name: calling
inputs: [scope]
required_checks: [scenarios]
start: delegate
steps:
  - id: delegate
    kind: workflow
    workflow: flow
    inputs: [scope]
    output_schema: result.schema.json
    validation: [git, hash-object, "{output}"]
    checks: [scenarios]
    transitions: { success: complete, failure: blocked }
    limits: { attempts: 1, minutes: 5, spending: 0 }
    after_interruption: { mode: rerun }
"#;

/// A run killed while a step of the workflow its call step runs is working resumes that step in
/// place: the called workflow's passed step is reused, the interrupted step starts its next
/// attempt under the same path and is charged from the run's budget, and the call step
/// completes the run with the called workflow's result.
pub(crate) fn called_step_resumes_in_place_after_a_kill() {
    let scratch = Scratch::new("called-resume");
    fs::write(scratch.work.join("calling.yaml"), CALLING).unwrap();
    scratch.answers(&json!({
        "delegate/plan": [{ "output": PLAN, "spent": 2 }],
        "delegate/build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    let start = [
        "--workflow",
        "calling.yaml",
        "--budget",
        "20",
        "--input",
        "scope=scope.txt",
    ];
    let mut child = scratch.spawn_with("called", &start);
    scratch.wait_while_running(&mut child, "started");
    child.kill().unwrap();
    child.wait().unwrap();
    scratch.release();
    scratch.wait_for("done");
    assert_eq!(
        scratch.status("called")["pending"]["step"],
        "delegate/build"
    );

    let out = scratch.resume("called");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        scratch.dispatched_steps(),
        ["delegate/plan", "delegate/build", "delegate/build"]
    );
    let status = scratch.status("called");
    assert_eq!(status["status"], "complete");
    assert_eq!(results(&status, "delegate/plan").len(), 1, "plan ran once");
    let build = results(&status, "delegate/build");
    assert_eq!(
        (
            &build[0]["interrupted"],
            &build[1]["attempt"],
            &build[1]["passed"]
        ),
        (&json!(true), &json!(2), &json!(true))
    );
    assert_eq!(results(&status, "delegate/record")[0]["passed"], true);
    let call = results(&status, "delegate");
    assert_eq!(call.len(), 1);
    assert_eq!(
        read_state(&scratch, &call[0]["output"]),
        read_state(&scratch, &results(&status, "delegate/record")[0]["output"])
    );
    assert_eq!(
        status["budget"],
        json!({ "authorized": 20, "spent": 11, "reserved": 0 })
    );
}

/// The file a record cites, relative to the state directory.
fn read_state(scratch: &Scratch, cited: &Value) -> String {
    fs::read_to_string(scratch.state.join(cited.as_str().unwrap())).unwrap()
}

/// Spending stays cumulative across restarts: a resumed run can't start work the remaining
/// authorization doesn't cover, and an operator authorization lets the same run continue.
pub(crate) fn resume_keeps_cumulative_spending() {
    let scratch = Scratch::new("spending");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "hang": true }, { "output": BUILD, "spent": 4 }],
    }));
    kill_during_build(&scratch, "window", "10");

    let out = scratch.resume("window");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let blocked: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    let decision = &blocked["blocked"]["decision"];
    assert_eq!(decision, &json!({ "needed": 5, "remaining": 3 }));
    assert_eq!(
        scratch.dispatched_steps(),
        ["plan", "build"],
        "no unpaid dispatch"
    );

    scratch.ok("window", "authorize", &["--amount", "2"]);
    let out = scratch.resume("window");
    assert!(out.status.success(), "{}", text(&out.stderr));
    let status = scratch.status("window");
    assert_eq!(
        status["budget"],
        json!({ "authorized": 12, "spent": 11, "reserved": 0 })
    );
}

/// A dispatch program that fails leaves a failed result and a repair task in the runner's own
/// record. The run stops at its attempt limit, and a corrected input lets it continue.
pub(crate) fn failed_dispatch_keeps_runner_record() {
    let scratch = Scratch::new("failure");
    scratch.answers(&json!({
        "plan": [{ "exit": 1 }, { "exit": 1 }, { "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let out = scratch.start("failing", "20");
    assert_eq!(out.status.code(), Some(3), "{}", text(&out.stderr));
    let blocked: Value = serde_json::from_str(&text(&out.stdout)).unwrap();
    assert_eq!(blocked["blocked"]["cause"], "attempts");

    let status = scratch.status("failing");
    let plan = results(&status, "plan");
    assert_eq!(plan.len(), 2);
    assert!(plan.iter().all(|result| result["passed"] == false));
    let repairs = status["repairs"].as_array().unwrap();
    assert_eq!(repairs.len(), 2);
    assert!(
        repairs[0]["actual"].as_str().unwrap().contains("exit"),
        "{}",
        repairs[0]
    );
    assert_eq!(
        status["budget"]["spent"], 6,
        "an unreported charge is the reservation"
    );

    fs::write(scratch.work.join("scope.txt"), "gadgets\n").unwrap();
    scratch.ok("failing", "supply", &["--input", "scope=scope.txt"]);
    let out = scratch.resume("failing");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        scratch.dispatched_steps(),
        ["plan", "plan", "plan", "build"]
    );
    assert_eq!(scratch.status("failing")["status"], "complete");
}

/// `--stop-before` pauses a run where a step would begin a new attempt. Nothing is reserved or
/// dispatched for that step and the run isn't blocked, so a later `runner run` continues from it.
/// A step the workflow doesn't define is refused before a new run is created.
pub(crate) fn stop_before_pauses_without_dispatching_the_step() {
    let scratch = Scratch::new("pause");
    scratch.answers(&json!({
        "plan": [{ "output": PLAN, "spent": 2 }],
        "build": [{ "output": BUILD, "spent": 4 }],
    }));
    let mut misspelled = start_args("20").to_vec();
    misspelled.extend(["--stop-before", "biuld"]);
    let out = scratch.launch("misspelled", &misspelled);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
    assert!(text(&out.stderr).contains("biuld"), "{}", text(&out.stderr));
    assert!(
        !scratch.state.join("runs").join("misspelled").exists(),
        "a refused `--stop-before` created the run"
    );
    assert_eq!(scratch.dispatched_steps(), Vec::<String>::new());

    let mut rest = start_args("20").to_vec();
    rest.extend(["--stop-before", "build"]);
    let out = scratch.launch("pause", &rest);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    assert!(
        stdout.ends_with(r#"{"stopped":{"before":"build"}}"#),
        "{stdout}"
    );
    assert_eq!(scratch.dispatched_steps(), ["plan"]);
    let status = scratch.status("pause");
    assert_eq!(
        (&status["status"], &status["current"], &status["pending"]),
        (&json!("running"), &json!("build"), &Value::Null)
    );
    assert_eq!(
        status["budget"],
        json!({ "authorized": 20, "spent": 2, "reserved": 0 })
    );

    let again = scratch.launch("pause", &["--stop-before", "build"]);
    assert_eq!(again.status.code(), Some(4), "{}", text(&again.stderr));
    assert_eq!(
        scratch.dispatched_steps(),
        ["plan"],
        "stopping again dispatches nothing"
    );

    let unknown = scratch.launch("pause", &["--stop-before", "deploy"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        text(&unknown.stderr).contains("deploy"),
        "{}",
        text(&unknown.stderr)
    );

    let out = scratch.resume("pause");
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(scratch.dispatched_steps(), ["plan", "build"]);
    assert_eq!(scratch.status("pause")["status"], "complete");
}
