//! `agent-dispatch` runs a work order's agent through an agent program.
//!
//! This test binary is also the stand-in for each agent program. When `STAND_IN_AGENT_PROGRAM`
//! names a directory, the binary records its arguments there and answers from that directory
//! instead of running an agent. A plain test harness lets one binary play every part. A test of
//! what every agent program shares runs once for each of them, under a name that starts with the
//! agent program's.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
mod claude;
mod claude_stand_in;
mod dispatch;
#[path = "../../../../xtask/tests/support/executable_copy.rs"]
mod executable_copy;
#[path = "../shared/harness.rs"]
mod harness;
mod models;
mod outputs;
mod readers;
mod replies;
mod spending;
mod stand_in;
mod streams;
mod support;

use std::{env, path::Path, process::ExitCode};

/// Registers each test for the agent program `$program`, under `<agent program>::<test>`.
macro_rules! tests {
    ($program:literal: $($module:ident::$test:ident,)*) => {{
        const TESTS: &[harness::Test] = &[$(
            (concat!($program, "::", stringify!($test)), || {
                support::with($program, $module::$test);
            }),
        )*];
        TESTS
    }};
}

/// Registers each test of what every agent program shares, for the agent program `$program`.
macro_rules! shared {
    ($program:literal) => {
        tests![$program:
            outputs::question_after_the_file_routes_back,
            outputs::question_after_the_file_fails_without_a_route_back,
            outputs::stale_output_file_is_not_the_output,
            outputs::undeletable_earlier_result_refuses_the_call,
            outputs::non_utf8_output_file_fails,
            outputs::non_object_output_file_fails,
            outputs::output_file_with_a_byte_order_mark_is_the_output,
            outputs::large_output_file_is_the_output,
            outputs::output_file_beats_a_cut_off_reply,
            outputs::malformed_output_file_fails_at_its_position,
            outputs::reply_result_is_used_without_an_output_file,
            dispatch::repair_artifacts_are_readable,
            dispatch::missing_usage_charges_the_reservation,
            dispatch::failed_agent_program_still_reports_its_spending,
            dispatch::reply_without_json_fails,
            replies::truncated_reply_is_not_json,
            replies::malformed_reply_keeps_no_nested_object,
            replies::unmatched_brace_in_notes_keeps_the_result,
            replies::array_reply_is_not_json,
            replies::declined_question_routes_back_to_scope,
            replies::behavior_question_routes_back_to_discovery,
            replies::header_scope_and_select_questions_route_to_discovery,
            replies::question_without_a_route_back_fails_as_a_question,
            replies::question_after_the_result_keeps_no_output,
            replies::question_reply_fails_the_attempt,
            replies::blocked_reply_reports_the_block,
            dispatch::agent_reply_stays_out_of_the_report,
            dispatch::step_without_a_prompt_is_refused,
            dispatch::absent_agent_program_spends_nothing,
            dispatch::missing_agent_program_uses_no_attempt,
            dispatch::permissions_are_the_launchers,
            models::model_for_agent_replaces_the_shared_model,
            models::malformed_model_for_is_refused,
            models::repair_attempt_runs_on_the_repair_model,
            readers::a_readers_reply_is_the_output,
            readers::a_reader_accepts_only_a_model_and_an_effort,
            readers::a_reader_starts_without_github_tokens,
        ]
    };
}

/// Each test of what only Copilot does, and of the test support, which needs to run only once.
const COPILOT: &[harness::Test] = tests!["copilot":
    support::scratch_folders_of_the_same_name_are_separate,
    outputs::output_file_beats_a_reply_that_lost_events,
    dispatch::runs_the_step_agent_with_its_prompt,
    dispatch::a_unit_is_ten_ai_credits_by_default,
    dispatch::long_prompt_goes_to_a_file,
    dispatch::unknown_agent_program_is_refused,
    dispatch::missing_agent_program_is_refused,
    readers::a_caller_can_ask_for_support_of_readers,
    dispatch::spending_in_a_huge_unit_rounds_up_to_one,
    dispatch::limit_under_copilot_minimum_is_refused,
    dispatch::trust_folder_is_refused,
    dispatch::rejected_argument_charges_nothing_but_a_lost_report_charges_the_reservation,
    dispatch::wrapper_with_another_home_charges_the_reservation,
    dispatch::vanished_session_that_recorded_spending_charges_the_reservation,
    dispatch::empty_copilot_home_finds_the_session_in_the_user_home,
    dispatch::failed_call_in_a_chosen_session_charges_the_reservation,
    streams::dropped_events_keep_no_output,
    streams::other_dropped_events_keep_the_reply,
    streams::earlier_drops_leave_a_later_reply,
    streams::dropped_events_fail_the_attempt,
    streams::recorded_session_keeps_the_reply,
    streams::reply_that_lost_events_keeps_its_record,
    streams::question_only_in_the_record_routes_back_despite_the_file,
    streams::valid_file_stands_without_a_usable_record,
    streams::recorded_reply_without_a_result_keeps_no_output,
    streams::recorded_reply_passes_the_attempt,
    streams::unfinished_or_unreadable_record_keeps_no_output,
    streams::record_with_a_blank_line_keeps_no_output,
    streams::record_ending_in_a_message_without_text_keeps_no_output,
    streams::drop_without_a_session_keeps_no_output,
    streams::drop_with_a_path_for_a_session_keeps_no_output,
    streams::drop_without_a_home_keeps_no_output,
    streams::record_without_a_message_keeps_no_output,
    spending::time_limit_stop_charges_recorded_spending,
    spending::recorded_spending_matches_the_usage_report,
    spending::time_limit_stop_without_a_record_charges_the_reservation,
    spending::a_rewritten_record_withdraws_its_spending,
    spending::chosen_sessions_get_no_session_id_or_spending,
    readers::copilot_reads_with_a_home_of_its_own,
];

/// Each test of what only Claude Code does.
const CLAUDE: &[harness::Test] = tests!["claude":
    claude::builds_the_agent_from_its_definition,
    claude::points_the_agent_to_the_repositorys_instructions,
    claude::session_variables_stay_out_of_the_call,
    claude::last_result_event_is_the_reply,
    claude::failed_call_keeps_no_output_and_charges_its_cost,
    claude::failed_call_fails_whatever_the_exit_status,
    claude::failed_call_with_a_reply_says_the_reply,
    claude::cost_that_is_no_amount_charges_the_reservation,
    claude::failed_call_that_reports_no_cost_charges_the_reservation,
    claude::failed_call_outside_a_crash_is_charged_a_cost_of_0,
    claude::call_without_a_result_event_charges_the_reservation,
    claude::earlier_events_are_removed,
    spending::time_limit_stop_without_a_record_charges_the_reservation,
    claude::agent_without_a_definition_is_refused,
    claude::tool_groups_become_their_tools,
    claude::definition_with_an_unknown_tool_is_refused,
    claude::step_that_may_spend_nothing_is_refused,
    readers::claude_reads_with_the_tools_that_read,
    readers::claude_without_a_tool_that_reads_is_refused,
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    if let Some(dir) = env::var_os(stand_in::VAR) {
        let args: Vec<String> = env::args().skip(1).collect();
        return if args.iter().any(|arg| arg == "--print") {
            claude_stand_in::claude(Path::new(&dir), &args)
        } else {
            stand_in::copilot(Path::new(&dir))
        };
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let tests = [shared!("copilot"), shared!("claude"), COPILOT, CLAUDE].concat();
    harness::main(&tests, &args)
}
