//! `runner run` dispatches agent steps through a dispatch program and keeps its own record.
//!
//! This test binary is also the stand-in dispatch program. The runner starts it as
//! `<this binary> stand-in <script> <order>`, and it answers from the script instead of an agent.
//! `<this binary> heartbeat <file>` is a grandchild process the stand-in can start.
//! `<this binary> judge <expected> <actual>` is a check program that a test can replace.
//! A plain test harness lets one binary play both parts.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
mod evidence;
mod folder;
mod interruption;
mod pinned;
mod pins;
mod repair;
mod revalidate;
mod run;
mod stand_in;
mod support;
mod timeout;

use std::{env, panic, process::ExitCode};

/// Each test, by name.
const TESTS: &[(&str, fn())] = &[
    (
        "dispatch_uses_runner_work_order",
        run::dispatch_uses_runner_work_order,
    ),
    ("run_completes_a_workflow", run::run_completes_a_workflow),
    (
        "resume_after_kill_skips_completed_steps",
        run::resume_after_kill_skips_completed_steps,
    ),
    (
        "resume_keeps_cumulative_spending",
        run::resume_keeps_cumulative_spending,
    ),
    (
        "failed_dispatch_keeps_runner_record",
        run::failed_dispatch_keeps_runner_record,
    ),
    (
        "stop_before_pauses_without_dispatching_the_step",
        run::stop_before_pauses_without_dispatching_the_step,
    ),
    (
        "summary_lists_commands_state_and_actions",
        evidence::summary_lists_commands_state_and_actions,
    ),
    (
        "summary_names_each_terminal_state",
        evidence::summary_names_each_terminal_state,
    ),
    (
        "action_needs_a_commit_from_the_workdir",
        evidence::action_needs_a_commit_from_the_workdir,
    ),
    (
        "supply_and_authorize_are_recorded",
        evidence::supply_and_authorize_are_recorded,
    ),
    (
        "retry_prompt_names_earlier_failure",
        repair::retry_prompt_names_earlier_failure,
    ),
    (
        "failure_transition_redispatches_with_repair_task",
        repair::failure_transition_redispatches_with_repair_task,
    ),
    (
        "start_accepts_a_prepared_run_folder",
        folder::start_accepts_a_prepared_run_folder,
    ),
    (
        "time_limit_stops_the_whole_process_tree",
        timeout::time_limit_stops_the_whole_process_tree,
    ),
    (
        "unstarted_work_uses_no_attempt",
        interruption::unstarted_work_uses_no_attempt,
    ),
    (
        "interrupted_work_reruns_past_attempt_limit",
        interruption::interrupted_work_reruns_past_attempt_limit,
    ),
    (
        "interrupted_work_is_charged_its_saved_report",
        interruption::interrupted_work_is_charged_its_saved_report,
    ),
    (
        "settle_ends_a_stopped_runners_work",
        interruption::settle_ends_a_stopped_runners_work,
    ),
    (
        "running_run_keeps_its_workflow_and_reads_prompts_and_checks_live",
        pinned::running_run_keeps_its_workflow_and_reads_prompts_and_checks_live,
    ),
    (
        "revalidate_keeps_a_passing_step",
        revalidate::revalidate_keeps_a_passing_step,
    ),
    (
        "revalidate_sends_a_failing_step_to_repair",
        revalidate::revalidate_sends_a_failing_step_to_repair,
    ),
    (
        "revalidate_step_limits_the_scope",
        revalidate::revalidate_step_limits_the_scope,
    ),
    (
        "revalidate_records_each_check_and_its_hash",
        revalidate::revalidate_records_each_check_and_its_hash,
    ),
    (
        "revalidate_rejects_what_it_cannot_check",
        revalidate::revalidate_rejects_what_it_cannot_check,
    ),
    (
        "revalidate_reports_a_block_when_the_failure_has_no_repair",
        revalidate::revalidate_reports_a_block_when_the_failure_has_no_repair,
    ),
    (
        "changed_check_blocks_before_its_step_runs",
        pins::changed_check_blocks_before_its_step_runs,
    ),
    (
        "changed_check_does_not_judge_finished_work",
        pins::changed_check_does_not_judge_finished_work,
    ),
    (
        "revalidate_refuses_a_changed_check",
        pins::revalidate_refuses_a_changed_check,
    ),
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if let [mode, script, order] = args.as_slice()
        && mode == "stand-in"
    {
        return stand_in::dispatch(script, order);
    }
    if let [mode, expected, actual] = args.as_slice()
        && mode == "judge"
    {
        return stand_in::judge(expected, actual);
    }
    if let [mode, file] = args.as_slice()
        && mode == "heartbeat"
    {
        return stand_in::heartbeat(file);
    }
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
