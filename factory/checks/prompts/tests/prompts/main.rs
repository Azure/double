//! `prompts` checks each service-build step's returned evidence and runs acceptance on the
//! evaluated package.
//!
//! This test binary also plays the programs around `prompts`. Copied onto `PATH` as
//! `acceptance`, it answers the acceptance check from a script beside the suite instead of
//! running containers; started as `<this binary> dispatch <script> <order>`, it is the runner's
//! dispatch program and answers each agent step from a script. A plain test harness lets one
//! binary play every part.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              tests and stand-in fail by panicking, as libtest tests do."
)]
mod adapter;
mod contract;
mod coverage;
#[path = "../../../../runner/src/run/digest.rs"]
#[expect(
    unused_imports,
    reason = "The file's own unit tests don't run under this plain harness, so their import of \
              `sha256` goes unused here; the runner and the prompts binary run them."
)]
mod digest;
mod docs;
mod early;
mod external;
mod forms;
mod late;
mod owned;
mod pack;
mod proof;
mod providers;
mod stand_in;
mod support;
mod usecase;
mod version;
mod version_walk;
mod walk;

use std::{
    env, panic,
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// Each test, by name.
const TESTS: &[(&str, fn())] = &[
    (
        "every_step_fixture_passes",
        early::every_step_fixture_passes,
    ),
    ("usage_errors_exit_2", early::usage_errors_exit_2),
    (
        "official_runtime_routes_to_integration",
        early::official_runtime_routes_to_integration,
    ),
    (
        "missing_ambient_condition_is_named",
        early::missing_ambient_condition_is_named,
    ),
    (
        "ambient_conditions_come_from_the_design",
        early::ambient_conditions_come_from_the_design,
    ),
    (
        "unsourced_ambient_condition_fails",
        early::unsourced_ambient_condition_fails,
    ),
    (
        "source_is_a_url_or_repository_path",
        early::source_is_a_url_or_repository_path,
    ),
    (
        "experience_source_is_located",
        early::experience_source_is_located,
    ),
    (
        "chosen_experience_must_be_discovered",
        early::chosen_experience_must_be_discovered,
    ),
    (
        "scenario_source_traces_to_discovery",
        early::scenario_source_traces_to_discovery,
    ),
    (
        "scenario_client_was_analyzed",
        early::scenario_client_was_analyzed,
    ),
    (
        "locked_scenario_names_its_client",
        early::locked_scenario_names_its_client,
    ),
    (
        "no_reference_authorization_never_holds",
        early::no_reference_authorization_never_holds,
    ),
    (
        "unrun_authorization_holds_instead_of_locking",
        early::unrun_authorization_holds_instead_of_locking,
    ),
    (
        "build_never_changes_an_expectation",
        late::build_never_changes_an_expectation,
    ),
    (
        "unimplemented_scenario_needs_a_reason",
        late::unimplemented_scenario_needs_a_reason,
    ),
    (
        "implemented_scenarios_cite_their_own_tests",
        late::implemented_scenarios_cite_their_own_tests,
    ),
    (
        "evaluation_refuses_an_unlisted_field",
        late::evaluation_refuses_an_unlisted_field,
    ),
    (
        "failed_scenario_fails_the_evaluation",
        late::failed_scenario_fails_the_evaluation,
    ),
    (
        "open_scenario_result_is_not_a_failure",
        late::open_scenario_result_is_not_a_failure,
    ),
    (
        "generated_value_in_scenarios_fails",
        late::generated_value_in_scenarios_fails,
    ),
    (
        "acceptance_accepts_the_evaluated_image",
        late::acceptance_accepts_the_evaluated_image,
    ),
    (
        "published_azure_validation_is_earned",
        late::published_azure_validation_is_earned,
    ),
    (
        "published_counts_match_acceptance",
        late::published_counts_match_acceptance,
    ),
    ("output_not_json_is_named", early::output_not_json_is_named),
    ("input_not_json_is_named", early::input_not_json_is_named),
    (
        "missing_field_is_missing_evidence",
        early::missing_field_is_missing_evidence,
    ),
    (
        "pinned_client_must_be_analyzed",
        early::pinned_client_must_be_analyzed,
    ),
    (
        "selected_operation_must_be_discovered",
        early::selected_operation_must_be_discovered,
    ),
    (
        "duplicate_scenario_is_named",
        early::duplicate_scenario_is_named,
    ),
    (
        "contract_validation_locks_the_case",
        early::contract_validation_locks_the_case,
    ),
    (
        "open_question_never_locks",
        early::open_question_never_locks,
    ),
    (
        "open_case_states_its_question",
        early::open_case_states_its_question,
    ),
    ("unknown_scenario_is_named", late::unknown_scenario_is_named),
    (
        "build_lists_every_scenario",
        late::build_lists_every_scenario,
    ),
    (
        "unlocked_scenario_is_not_implemented",
        late::unlocked_scenario_is_not_implemented,
    ),
    (
        "implemented_scenario_is_tested",
        late::implemented_scenario_is_tested,
    ),
    ("failed_package_is_named", late::failed_package_is_named),
    (
        "locked_required_scenario_is_evaluated",
        late::locked_required_scenario_is_evaluated,
    ),
    (
        "published_outcome_matches_acceptance",
        late::published_outcome_matches_acceptance,
    ),
    (
        "every_scenario_is_reported",
        late::every_scenario_is_reported,
    ),
    (
        "open_azure_validation_is_listed",
        late::open_azure_validation_is_listed,
    ),
    (
        "earned_azure_validation_is_published",
        late::earned_azure_validation_is_published,
    ),
    (
        "rejected_acceptance_flags_a_gap",
        late::rejected_acceptance_flags_a_gap,
    ),
    (
        "acceptance_runs_on_the_evaluated_package",
        adapter::acceptance_runs_on_the_evaluated_package,
    ),
    (
        "rejected_acceptance_keeps_its_exit_status",
        adapter::rejected_acceptance_keeps_its_exit_status,
    ),
    (
        "acceptance_covers_every_locked_scenario",
        contract::acceptance_covers_every_locked_scenario,
    ),
    (
        "real_acceptance_report_meets_the_step_contract",
        contract::real_acceptance_report_meets_the_step_contract,
    ),
    (
        "acceptance_trace_matches_the_locked_scenarios",
        contract::acceptance_trace_matches_the_locked_scenarios,
    ),
    (
        "real_acceptance_trace_matches_the_locked_scenarios",
        contract::real_acceptance_trace_matches_the_locked_scenarios,
    ),
    (
        "unknown_runner_outcome_is_a_rejection",
        contract::unknown_runner_outcome_is_a_rejection,
    ),
    (
        "operations_join_on_method_and_path",
        coverage::operations_join_on_method_and_path,
    ),
    (
        "route_in_the_name_joins_a_pinned_scope",
        coverage::route_in_the_name_joins_a_pinned_scope,
    ),
    (
        "composed_client_source_traces",
        coverage::composed_client_source_traces,
    ),
    (
        "encoded_recording_name_traces",
        coverage::encoded_recording_name_traces,
    ),
    (
        "every_scope_item_has_a_scenario",
        coverage::every_scope_item_has_a_scenario,
    ),
    (
        "pinned_runs_keep_their_contract",
        coverage::pinned_runs_keep_their_contract,
    ),
    (
        "contract_one_keeps_the_base_fields",
        coverage::contract_one_keeps_the_base_fields,
    ),
    (
        "scope_accounts_for_the_use_case",
        usecase::scope_accounts_for_the_use_case,
    ),
    (
        "scenarios_cover_every_use_case_item",
        usecase::scenarios_cover_every_use_case_item,
    ),
    (
        "every_credential_form_is_locked_or_unsupported",
        forms::every_credential_form_is_locked_or_unsupported,
    ),
    (
        "credential_bearing_scenario_names_its_form",
        forms::credential_bearing_scenario_names_its_form,
    ),
    (
        "credential_form_cites_its_client_source",
        forms::credential_form_cites_its_client_source,
    ),
    (
        "in_flight_runs_keep_their_credential_contract",
        forms::in_flight_runs_keep_their_credential_contract,
    ),
    (
        "scenarios_pass_the_pack_validator",
        pack::scenarios_pass_the_pack_validator,
    ),
    (
        "locked_required_case_without_client_fails",
        pack::locked_required_case_without_client_fails,
    ),
    (
        "in_flight_runs_keep_their_pack_contract",
        pack::in_flight_runs_keep_their_pack_contract,
    ),
    (
        "other_service_operation_is_recorded_as_provided",
        external::other_service_operation_is_recorded_as_provided,
    ),
    (
        "other_service_operation_needs_no_scenario",
        external::other_service_operation_needs_no_scenario,
    ),
    (
        "own_request_to_another_service_is_a_dependency",
        providers::own_request_to_another_service_is_a_dependency,
    ),
    (
        "dependency_is_left_to_its_provider",
        providers::dependency_is_left_to_its_provider,
    ),
    (
        "provider_must_be_registered",
        providers::provider_must_be_registered,
    ),
    (
        "build_changes_only_its_service_files",
        owned::build_changes_only_its_service_files,
    ),
    (
        "build_within_its_service_files_passes",
        owned::build_within_its_service_files_passes,
    ),
    (
        "earlier_contract_skips_the_path_check",
        owned::earlier_contract_skips_the_path_check,
    ),
    (
        "implemented_claim_names_its_test",
        proof::implemented_claim_names_its_test,
    ),
    (
        "implemented_claim_with_no_tests_is_unproven",
        proof::implemented_claim_with_no_tests_is_unproven,
    ),
    (
        "token_validator_is_a_pinned_client",
        proof::token_validator_is_a_pinned_client,
    ),
    (
        "implemented_claim_needs_its_tests_run",
        proof::implemented_claim_needs_its_tests_run,
    ),
    (
        "pinned_runs_prove_implemented_claims",
        proof::pinned_runs_prove_implemented_claims,
    ),
    (
        "adapter_runs_the_product_and_the_control",
        proof::adapter_runs_the_product_and_the_control,
    ),
    (
        "coverage_matrix_is_generated",
        docs::coverage_matrix_is_generated,
    ),
    (
        "coverage_matrix_links_resolve_from_the_page",
        docs::coverage_matrix_links_resolve_from_the_page,
    ),
    (
        "matrix_covers_every_scenario",
        docs::matrix_covers_every_scenario,
    ),
    (
        "screenshots_match_their_record",
        docs::screenshots_match_their_record,
    ),
    (
        "no_portal_page_records_why",
        docs::no_portal_page_records_why,
    ),
    (
        "portal_pages_come_from_the_scope",
        docs::portal_pages_come_from_the_scope,
    ),
    ("page_shows_its_commands", docs::page_shows_its_commands),
    (
        "commands_may_call_documented_management_routes",
        docs::commands_may_call_documented_management_routes,
    ),
    (
        "operation_and_client_links_have_sources",
        docs::operation_and_client_links_have_sources,
    ),
    (
        "differences_come_from_the_matrix",
        docs::differences_come_from_the_matrix,
    ),
    ("links_resolve", docs::links_resolve),
    (
        "provided_operations_have_rows",
        docs::provided_operations_have_rows,
    ),
    (
        "provided_rows_use_the_registry",
        docs::provided_rows_use_the_registry,
    ),
    ("service_links_resolve", docs::service_links_resolve),
    ("page_covers_scope", docs::page_covers_scope),
    (
        "coverage_matrix_needs_its_inputs",
        docs::coverage_matrix_needs_its_inputs,
    ),
    (
        "production_run_completes_without_a_reference",
        walk::production_run_completes_without_a_reference,
    ),
    (
        "unrun_authorization_holds_the_production_run",
        walk::unrun_authorization_holds_the_production_run,
    ),
    (
        "in_flight_run_takes_newer_files_but_keeps_its_contract",
        walk::in_flight_run_takes_newer_files_but_keeps_its_contract,
    ),
    (
        "finished_run_gets_its_docs_from_its_record",
        walk::finished_run_gets_its_docs_from_its_record,
    ),
    (
        "version_update_workflow_is_valid",
        version::version_update_workflow_is_valid,
    ),
    (
        "every_version_step_fixture_passes",
        version::every_version_step_fixture_passes,
    ),
    (
        "comparison_matches_the_versions_given",
        version::comparison_matches_the_versions_given,
    ),
    (
        "comparison_cites_both_sides",
        version::comparison_cites_both_sides,
    ),
    (
        "behavior_change_needs_a_resolution",
        version::behavior_change_needs_a_resolution,
    ),
    (
        "candidate_keeps_every_required_scenario",
        version::candidate_keeps_every_required_scenario,
    ),
    (
        "candidate_run_uses_the_candidate_client",
        version::candidate_run_uses_the_candidate_client,
    ),
    (
        "resolution_reports_the_candidate_or_a_gap",
        version::resolution_reports_the_candidate_or_a_gap,
    ),
    (
        "coverage_keeps_prior_results",
        version::coverage_keeps_prior_results,
    ),
    (
        "unchanged_candidate_records_support",
        version_walk::unchanged_candidate_records_support,
    ),
    (
        "failed_candidate_resolves_through_the_service_build",
        version_walk::failed_candidate_resolves_through_the_service_build,
    ),
    (
        "resolution_gap_blocks_the_update",
        version_walk::resolution_gap_blocks_the_update,
    ),
];

/// How many tests run at once: `--test-threads=N` or `RUST_TEST_THREADS`, as libtest reads them,
/// otherwise one for each processor.
fn threads(args: &[String]) -> usize {
    args.iter()
        .find_map(|arg| arg.strip_prefix("--test-threads="))
        .map(str::to_owned)
        .or_else(|| env::var("RUST_TEST_THREADS").ok())
        .and_then(|count| count.parse().ok())
        .or_else(|| thread::available_parallelism().ok().map(usize::from))
        .unwrap_or(1)
        .max(1)
}

/// Runs the tests on `threads` threads and returns the names of those that failed, in the order
/// the tests are listed. Each test keeps its files in a folder of its own, so the tests share
/// nothing but the processors.
fn run_all(tests: &[&(&'static str, fn())], threads: usize) -> Vec<&'static str> {
    let next = AtomicUsize::new(0);
    let mut failed: Vec<usize> = thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(tests.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut failed = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, test)) = tests.get(index) else {
                            return failed;
                        };
                        let outcome = panic::catch_unwind(test);
                        println!(
                            "test {name} ... {}",
                            if outcome.is_ok() { "ok" } else { "FAILED" }
                        );
                        if outcome.is_err() {
                            failed.push(index);
                        }
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect()
    });
    failed.sort_unstable();
    failed.into_iter().map(|index| tests[index].0).collect()
}

fn main() -> ExitCode {
    if stand_in::started_as_acceptance() {
        return stand_in::acceptance();
    }
    let args: Vec<String> = env::args().skip(1).collect();
    if let [mode, script, order] = args.as_slice()
        && mode == "dispatch"
    {
        return stand_in::dispatch(script, order);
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
    let failed = run_all(&selected, threads(&args));
    let passed = selected.len() - failed.len();
    println!("test result: {passed} passed; {} failed", failed.len());
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
