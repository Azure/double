//! `agent-dispatch claude` turns a work order into one Claude Code call: it builds the agent
//! from its definition, gives the prompt on standard input, and reads the reply and the cost
//! from the events Claude Code prints.
use crate::{
    dispatch::refusal,
    stand_in::{KNOWN, value},
    support::{INSTRUCTIONS, PLAN, Scratch, options, same, started_then_spent, text},
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Output};

/// Runs `agent-dispatch claude` on an order whose agent behaves as `answer` says, after
/// `change` changes the order, and returns its result.
fn dispatched(test: &'static str, answer: &Value, change: fn(&mut Value)) -> (Scratch, Output) {
    let scratch = Scratch::new(test);
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(answer);
    let mut order = scratch.order(Some(&prompt));
    change(&mut order);
    let out = scratch.dispatch(&order, &options());
    (scratch, out)
}

/// The runner's agent step reaches Claude Code as the agent its definition describes: the
/// tools the definition grants, its instructions after the system prompt, the prompt on
/// standard input, a spending limit in dollars, and the directories the agent reaches. The
/// result the agent wrote becomes the step's output, and the cost comes back as its spending.
pub(crate) fn builds_the_agent_from_its_definition() {
    let scratch = Scratch::new("definition");
    scratch.prompt("Plan the work for `{input:scope}`.\n");
    scratch.answer(&json!({ "file": PLAN, "reply": "I wrote it.", "nano": 25_000_000_000_u64 }));
    let extra = [
        "--model",
        "stand-in",
        "--permission-mode",
        "bypassPermissions",
    ];
    let out = scratch.run("definition", &extra);
    assert!(out.status.success(), "{}", text(&out.stderr));

    let calls = scratch.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let args = &calls[0];
    assert_eq!(args[0], "--print");
    for option in [
        "--verbose",
        "--safe-mode",
        "--strict-mcp-config",
        "--no-chrome",
        "--no-session-persistence",
    ] {
        assert!(args.iter().any(|arg| arg == option), "{option}: {args:?}");
    }
    assert_eq!(value(args, "--output-format"), "stream-json");
    assert_eq!(value(args, "--tools"), "Read,Grep,Bash");
    assert_eq!(value(args, "--max-budget-usd"), "0.40");
    assert_eq!(value(args, "--model"), "stand-in");
    assert_eq!(value(args, "--permission-mode"), "bypassPermissions");

    let system = Path::new(value(args, "--append-system-prompt-file"));
    let dir = system.parent().unwrap();
    let system = fs::read_to_string(system).unwrap();
    let (instructions, unattended) = system.trim_end().rsplit_once("\n\n").unwrap();
    assert_eq!(instructions, INSTRUCTIONS);
    assert!(
        unattended.starts_with("Nobody watches this session")
            && unattended.contains("Change files only in the working directory"),
        "{unattended}"
    );

    let sent = scratch.sent();
    let (body, ending) = sent.trim_end().rsplit_once("\n\n").unwrap();
    let scope = body.split('`').nth(1).unwrap();
    assert_eq!(body, format!("Plan the work for `{scope}`."));
    let result = dir.join("result");
    assert!(
        ending.contains(&result.join("result.json").display().to_string()),
        "{ending}"
    );
    let added: Vec<&str> = args
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| pair[1].as_str())
        .collect();
    for reached in [Path::new(scope).parent().unwrap(), &result] {
        assert!(
            added.iter().any(|path| same(Path::new(path), reached)),
            "{added:?}"
        );
    }
    // 25 cents is charged as 3 units of 10 cents.
    assert_eq!(scratch.status("definition")["budget"]["spent"], 3);
}

/// A repository with an `AGENTS.md` at its root gets a sentence that points the agent to it,
/// between the agent's instructions and the sentence that says no one answers.
pub(crate) fn points_the_agent_to_the_repositorys_instructions() {
    let scratch = Scratch::new("repository");
    fs::write(scratch.work.join("AGENTS.md"), "# Agent instructions\n").unwrap();
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let calls = scratch.calls();
    let system = fs::read_to_string(value(&calls[0], "--append-system-prompt-file")).unwrap();
    let parts: Vec<&str> = system.trim_end().split("\n\n").collect();
    let [.., repository, unattended] = parts.as_slice() else {
        panic!("{system}");
    };
    assert!(repository.contains("`AGENTS.md`"), "{repository}");
    assert!(unattended.starts_with("Nobody watches"), "{unattended}");
}

/// A Claude Code session that starts the run sets variables for the commands it runs. The call
/// starts without them, so the session doesn't change the step, and with the settings that let
/// a long build finish and turn off client telemetry and error reporting. Other variables reach
/// the call, such as an API key, and so do the `CLAUDE` variables that say how Claude Code signs
/// in and which provider it calls.
pub(crate) fn session_variables_stay_out_of_the_call() {
    let scratch = Scratch::new("session");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let mut dispatch = scratch.dispatcher(&scratch.order(Some(&prompt)), &options());
    dispatch
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", "a-session")
        .env("CLAUDE_CODE_OAUTH_TOKEN", KNOWN)
        .env("CLAUDE_CONFIG_DIR", KNOWN)
        .env("CLAUDE_CODE_USE_BEDROCK", KNOWN)
        .env("ANTHROPIC_API_KEY", KNOWN);
    let out = dispatch.output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let names = scratch.environment();
    let has = |name: &str| names.contains_key(name);
    assert!(
        !has("CLAUDECODE") && !has("CLAUDE_CODE_SESSION_ID"),
        "{names:?}"
    );
    for kept in [
        "ANTHROPIC_API_KEY",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_CODE_USE_BEDROCK",
    ] {
        assert_eq!(names[kept], true, "{kept}");
    }
    assert_eq!(names["BASH_DEFAULT_TIMEOUT_MS"], "1800000");
    assert_eq!(names["BASH_MAX_TIMEOUT_MS"], "7200000");
    assert_eq!(names["CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"], "1");
    assert_eq!(names["DISABLE_ERROR_REPORTING"], "1");
    assert_eq!(names["DISABLE_TELEMETRY"], "1");
}

/// The reply is the `result` of the last `result` event, not an earlier one or a line that
/// isn't an event, and every line Claude Code printed is kept beside the order.
pub(crate) fn last_result_event_is_the_reply() {
    let answer = json!({ "output": PLAN, "nano": 1_000_000_000_u64 });
    let (scratch, out) = dispatched("events", &answer, |_| {});
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(1));
    assert!(scratch.reply().contains("```json"), "{}", scratch.reply());
    let events = scratch.root.join("order").join("claude-events.jsonl");
    let events = fs::read_to_string(events).unwrap();
    assert_eq!(events.lines().count(), 4, "{events}");
    assert!(events.contains("a line that isn't an event"), "{events}");
}

/// A call Claude Code says failed, such as one that reached its spending limit, keeps no
/// output although the agent wrote its result file, and is charged what the call cost.
pub(crate) fn failed_call_keeps_no_output_and_charges_its_cost() {
    let answer = json!({
        "file": PLAN,
        "failed": "error_max_budget_usd",
        "reply": "Reached the limit.",
        "exit": 1,
        "nano": 320_000_000_000_u64,
    });
    let (scratch, out) = dispatched("failed", &answer, |_| {});
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(32));
    let said = text(&out.stderr);
    assert!(said.contains("error_max_budget_usd"), "{said}");
    assert!(said.contains("Reached the limit."), "{said}");
    assert!(!scratch.root.join("order").join("output.json").exists());
}

/// A call that Claude Code says failed fails the attempt even when Claude Code exits with 0,
/// and even when only the event's `subtype` says so. Claude Code's reason is the one given, also
/// when the result file the agent left can't be read as JSON.
pub(crate) fn failed_call_fails_whatever_the_exit_status() {
    for file in [PLAN, "{\"plan\": "] {
        let answer = json!({ "file": file, "failed": "error_during_execution", "quiet": true });
        let (scratch, out) = dispatched("failed-quietly", &answer, |_| {});
        let said = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(said.contains("error_during_execution"), "{said}");
        assert!(!scratch.root.join("order").join("output.json").exists());
    }
}

/// A `result` event that holds a reply and says the call failed fails the attempt with the
/// start of that reply.
pub(crate) fn failed_call_with_a_reply_says_the_reply() {
    let answer = json!({ "file": PLAN, "reply": "The service refused.", "errored": true });
    let (scratch, out) = dispatched("errored", &answer, |_| {});
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(said.contains("`success`: The service refused."), "{said}");
    assert_eq!(scratch.reply().trim(), "The service refused.");
    assert!(!scratch.root.join("order").join("output.json").exists());
}

/// A cost that isn't a number of dollars at or above 0 is no cost, so the call is charged the
/// step's whole reservation.
pub(crate) fn cost_that_is_no_amount_charges_the_reservation() {
    for cost in [json!(-1.5), json!("1.50")] {
        let answer = json!({ "output": PLAN, "cost": cost });
        let (_scratch, out) = dispatched("no-amount", &answer, |_| {});
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), started_then_spent(30));
    }
}

/// A call that fails as `error_during_execution` and reports a cost of 0 is charged the step's
/// whole reservation, because the result of a session that crashed can carry its cost zeroed
/// after it spent. A call that succeeds at a cost of 0 is charged nothing.
pub(crate) fn failed_call_that_reports_no_cost_charges_the_reservation() {
    for cost in [json!(0.0), json!(0)] {
        let answer = json!({
            "file": PLAN,
            "failed": "error_during_execution",
            "exit": 1,
            "cost": cost,
        });
        let (_failed, out) = dispatched("zero-cost-failed", &answer, |_| {});
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), started_then_spent(30));
        let answer = json!({ "output": PLAN, "cost": cost });
        let (_passed, out) = dispatched("zero-cost-passed", &answer, |_| {});
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), started_then_spent(0));
    }
}

/// A call that fails any other way is charged the cost it reports, also a cost of 0, as when
/// Claude Code isn't signed in and fails as `success` before it reaches a model.
pub(crate) fn failed_call_outside_a_crash_is_charged_a_cost_of_0() {
    for failure in [
        json!({ "errored": true, "reply": "Not logged in" }),
        json!({ "failed": "error_max_budget_usd" }),
    ] {
        let mut answer = failure;
        answer["exit"] = json!(1);
        answer["cost"] = json!(0);
        let (_scratch, out) = dispatched("zero-cost-uncrashed", &answer, |_| {});
        assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
        assert_eq!(text(&out.stdout), started_then_spent(0));
    }
}

/// Without a `result` event the call has no reply and no cost, so it fails, keeps no output,
/// and is charged the step's whole reservation.
pub(crate) fn call_without_a_result_event_charges_the_reservation() {
    let (scratch, out) = dispatched("silent", &json!({ "file": PLAN, "silent": true }), |_| {});
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), started_then_spent(30));
    assert!(text(&out.stderr).contains("no `result` event"));
    assert!(!scratch.root.join("order").join("output.json").exists());
}

/// The events an earlier call left beside the order are gone before the next call starts, so a
/// call that ends before it keeps its own events doesn't leave them. Here Claude Code can't be
/// started, so nothing writes the file again.
pub(crate) fn earlier_events_are_removed() {
    let scratch = Scratch::new("earlier-events");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    let order = scratch.order(Some(&prompt));
    let events = scratch.root.join("order").join("claude-events.jsonl");
    fs::create_dir_all(events.parent().unwrap()).unwrap();
    fs::write(&events, "an earlier call's events\n").unwrap();
    let absent = scratch.root.join("absent-claude");
    let mut options = options();
    options.extend(["--program".to_owned(), absent.display().to_string()]);
    let reason = refusal(&scratch.dispatch(&order, &options));
    assert!(reason.contains("cannot start"), "{reason}");
    assert!(
        !events.exists(),
        "the earlier call's events are still there"
    );
}

/// An agent with no definition in the plugin can't be built, so the order is refused before
/// Claude Code starts.
pub(crate) fn agent_without_a_definition_is_refused() {
    let (scratch, out) = dispatched("undefined", &json!({ "output": PLAN }), |order| {
        order["agent"] = json!("Nobody");
    });
    let reason = refusal(&out);
    assert!(reason.contains("nobody.agent.md"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// A definition from before definitions named tools grants Copilot's tool groups. The agent gets
/// each group's tools, so a run that began with such a definition can go on.
pub(crate) fn tool_groups_become_their_tools() {
    let scratch = Scratch::new("tool-groups");
    scratch.define(
        "---\ndescription: \"Plans.\"\ntools: [read, search, edit, shell, web]\n---\n\n# Sage\n",
    );
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        value(&scratch.calls()[0], "--tools"),
        "Read,Glob,Grep,Edit,Write,Bash,WebFetch,WebSearch"
    );
}

/// A definition that grants a kind of tool the factory doesn't have is refused, with the
/// definition's problem, before Claude Code starts.
pub(crate) fn definition_with_an_unknown_tool_is_refused() {
    let scratch = Scratch::new("unknown-tool");
    scratch.define("---\ndescription: \"Plans.\"\ntools: [read, fly]\n---\n\n# Sage\n");
    let prompt = scratch.root.join("prompt.md");
    fs::write(&prompt, "Plan.\n").unwrap();
    scratch.answer(&json!({ "output": PLAN }));
    let out = scratch.dispatch(&scratch.order(Some(&prompt)), &options());
    let reason = refusal(&out);
    assert!(reason.contains("grants fly"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}

/// Claude Code can't be given a spending limit of nothing, so a step that may spend nothing is
/// refused before it starts.
pub(crate) fn step_that_may_spend_nothing_is_refused() {
    let (scratch, out) = dispatched("nothing", &json!({ "output": PLAN }), |order| {
        order["reserved"] = json!(0);
    });
    let reason = refusal(&out);
    assert!(reason.contains("needs a limit above 0"), "{reason}");
    assert_eq!(scratch.calls(), Vec::<Vec<String>>::new());
}
