//! `copilot-dispatch` runs a work order's agent through the Copilot command-line program.
//!
//! This test binary is also the stand-in for that program. When `STAND_IN_COPILOT` names a
//! directory, the binary records its arguments there and answers from that directory instead of
//! running an agent. A plain test harness lets one binary play both parts.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
mod dispatch;
mod models;
mod replies;
mod stand_in;
mod streams;
mod support;

use std::{env, panic, path::Path, process::ExitCode};

/// Each test, by name.
const TESTS: &[(&str, fn())] = &[
    (
        "runs_the_step_agent_with_its_prompt",
        dispatch::runs_the_step_agent_with_its_prompt,
    ),
    (
        "long_prompt_goes_to_a_file",
        dispatch::long_prompt_goes_to_a_file,
    ),
    (
        "missing_usage_charges_the_reservation",
        dispatch::missing_usage_charges_the_reservation,
    ),
    (
        "failed_copilot_still_reports_its_spending",
        dispatch::failed_copilot_still_reports_its_spending,
    ),
    (
        "reply_without_json_fails",
        dispatch::reply_without_json_fails,
    ),
    (
        "truncated_reply_is_not_json",
        replies::truncated_reply_is_not_json,
    ),
    (
        "malformed_reply_keeps_no_nested_object",
        replies::malformed_reply_keeps_no_nested_object,
    ),
    (
        "unmatched_brace_in_notes_keeps_the_result",
        replies::unmatched_brace_in_notes_keeps_the_result,
    ),
    ("array_reply_is_not_json", replies::array_reply_is_not_json),
    (
        "agent_reply_stays_out_of_the_report",
        dispatch::agent_reply_stays_out_of_the_report,
    ),
    (
        "step_without_a_prompt_is_refused",
        dispatch::step_without_a_prompt_is_refused,
    ),
    (
        "child_workflow_step_is_refused",
        dispatch::child_workflow_step_is_refused,
    ),
    (
        "missing_copilot_spends_nothing",
        dispatch::missing_copilot_spends_nothing,
    ),
    (
        "limit_under_copilot_minimum_is_refused",
        dispatch::limit_under_copilot_minimum_is_refused,
    ),
    (
        "missing_copilot_uses_no_attempt",
        dispatch::missing_copilot_uses_no_attempt,
    ),
    (
        "model_for_agent_replaces_the_shared_model",
        models::model_for_agent_replaces_the_shared_model,
    ),
    (
        "malformed_model_for_is_refused",
        models::malformed_model_for_is_refused,
    ),
    (
        "repair_attempt_runs_on_the_repair_model",
        models::repair_attempt_runs_on_the_repair_model,
    ),
    (
        "dropped_events_keep_no_output",
        streams::dropped_events_keep_no_output,
    ),
    (
        "other_dropped_events_keep_the_reply",
        streams::other_dropped_events_keep_the_reply,
    ),
    (
        "earlier_drops_leave_a_later_reply",
        streams::earlier_drops_leave_a_later_reply,
    ),
    (
        "dropped_events_fail_the_attempt",
        streams::dropped_events_fail_the_attempt,
    ),
];

fn main() -> ExitCode {
    if let Some(dir) = env::var_os(stand_in::VAR) {
        return stand_in::copilot(Path::new(&dir));
    }
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--list") {
        for (name, _) in TESTS {
            println!("{name}: test");
        }
        return ExitCode::SUCCESS;
    }
    let filters: Vec<&String> = args.iter().filter(|arg| !arg.starts_with("--")).collect();
    let selected: Vec<_> = TESTS
        .iter()
        .filter(|(name, _)| filters.is_empty() || filters.iter().any(|f| name.contains(f.as_str())))
        .collect();
    println!("running {} tests", selected.len());
    let mut failed = Vec::new();
    for (name, test) in &selected {
        let outcome = panic::catch_unwind(test);
        println!(
            "test {name} ... {}",
            if outcome.is_ok() { "ok" } else { "FAILED" }
        );
        if outcome.is_err() {
            failed.push(*name);
        }
    }
    let passed = selected.len() - failed.len();
    println!("test result: {passed} passed; {} failed", failed.len());
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
