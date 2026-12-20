//! `prompts` checks each service-build step's returned evidence and runs acceptance on the
//! evaluated package.
//!
//! This test binary also plays the programs around `prompts`. Linked onto `PATH` as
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
#[path = "../../../../runner/tests/shared/harness.rs"]
mod harness;
mod late;
mod official;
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

use std::{env, process::ExitCode};

/// Each test, by name.
const TESTS: &[harness::Test] = &[
    (
        "every_step_fixture_passes",
        early::every_step_fixture_passes,
    ),
    (
        "scope_client_version_accepts_compact_prerelease",
        early::scope_client_version_accepts_compact_prerelease,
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
        "unsourced_requirement_is_unresolved_not_built",
        late::unsourced_requirement_is_unresolved_not_built,
    ),
    (
        "scenario_waiting_for_evidence_may_stay_unimplemented",
        late::scenario_waiting_for_evidence_may_stay_unimplemented,
    ),
    (
        "question_without_a_waiting_scenario_keeps_the_package_failure",
        late::question_without_a_waiting_scenario_keeps_the_package_failure,
    ),
    (
        "routed_back_questions_need_an_answer_or_a_gap",
        early::routed_back_questions_need_an_answer_or_a_gap,
    ),
    (
        "routed_back_reply_keeps_the_earlier_result",
        early::routed_back_reply_keeps_the_earlier_result,
    ),
    (
        "routed_back_reply_keeps_earlier_answers_and_gaps",
        early::routed_back_reply_keeps_earlier_answers_and_gaps,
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
        "malformed_open_azure_validation_id_is_escaped",
        late::malformed_open_azure_validation_id_is_escaped,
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
        "build_may_change_only_its_own_spec_pin",
        owned::build_may_change_only_its_own_spec_pin,
    ),
    (
        "earlier_contract_skips_the_path_check",
        owned::earlier_contract_skips_the_path_check,
    ),
    (
        "existing_provider_crate_files_pass_only_for_their_service",
        owned::existing_provider_crate_files_pass_only_for_their_service,
    ),
    (
        "synthetic_arm_crate_needs_a_manifest_and_declaration",
        owned::synthetic_arm_crate_needs_a_manifest_and_declaration,
    ),
    (
        "malformed_relevant_provider_manifests_are_reported",
        owned::malformed_relevant_provider_manifests_are_reported,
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
        "coverage_credits_only_the_observed_runner",
        docs::coverage_credits_only_the_observed_runner,
    ),
    (
        "coverage_credits_only_the_case_client",
        docs::coverage_credits_only_the_case_client,
    ),
    (
        "coverage_credits_no_blank_client_release",
        docs::coverage_credits_no_blank_client_release,
    ),
    (
        "coverage_matrix_links_resolve_from_the_page",
        docs::coverage_matrix_links_resolve_from_the_page,
    ),
    (
        "matrix_rows_link_their_details",
        docs::matrix_rows_link_their_details,
    ),
    (
        "matrix_covers_every_scenario",
        docs::matrix_covers_every_scenario,
    ),
    (
        "operations_table_must_be_current",
        docs::operations_table_must_be_current,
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
    (
        "official_integration_workflow_is_valid",
        official::official_integration_workflow_is_valid,
    ),
    (
        "runner_dispatches_each_step_with_its_prompt",
        official::runner_dispatches_each_step_with_its_prompt,
    ),
    (
        "call_step_takes_the_returned_result",
        official::call_step_takes_the_returned_result,
    ),
    ("package_fixtures_pass", official::package_fixtures_pass),
    (
        "package_outputs_follow_their_schemas",
        official::package_outputs_follow_their_schemas,
    ),
    (
        "package_selection_holds_undecided_items",
        official::package_selection_holds_undecided_items,
    ),
    (
        "controls_come_from_the_package",
        official::controls_come_from_the_package,
    ),
    ("client_fixtures_pass", official::client_fixtures_pass),
    (
        "client_outputs_follow_their_schemas",
        official::client_outputs_follow_their_schemas,
    ),
    (
        "client_view_blocks_name_the_test_decisions",
        official::client_view_blocks_name_the_test_decisions,
    ),
    (
        "client_view_tells_defects_from_limitations",
        official::client_view_tells_defects_from_limitations,
    ),
    (
        "client_view_requires_the_selected_operations",
        official::client_view_requires_the_selected_operations,
    ),
    (
        "returned_result_reports_the_client_view",
        official::returned_result_reports_the_client_view,
    ),
    (
        "skipped_runs_are_no_limitation_evidence",
        official::skipped_runs_are_no_limitation_evidence,
    ),
    ("scenario_ids_are_unique", official::scenario_ids_are_unique),
    (
        "call_step_flags_an_unserved_scope_operation",
        official::call_step_flags_an_unserved_scope_operation,
    ),
];

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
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
    harness::main(TESTS, &args)
}
