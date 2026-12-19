//! The inventory tests link the Cargo-built test executable onto their private `PATH` as `bicep`.
//! Only the data it reads is written during the tests.
#![cfg_attr(
    unix,
    expect(
        clippy::expect_used,
        clippy::print_stdout,
        reason = "A plain harness has no cfg(test); it reports results and panics on fixture errors."
    )
)]

#[cfg(unix)]
mod cases;
#[cfg(unix)]
#[path = "../shared/harness.rs"]
#[expect(
    clippy::unwrap_used,
    reason = "An unexpected harness worker panic fails the test binary."
)]
mod harness;

#[cfg(unix)]
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io,
    path::Path,
    process::ExitCode,
};

#[cfg(unix)]
const TESTS: &[harness::Test] = &[
    (
        "direct_inventory_and_check_use_the_same_contract",
        cases::direct_inventory_and_check_use_the_same_contract,
    ),
    (
        "ignored_only_excludes_inventory_tests",
        cases::ignored_only_excludes_inventory_tests,
    ),
    (
        "resource_intake_is_not_silently_ignored",
        cases::resource_intake_is_not_silently_ignored,
    ),
    (
        "reviewed_source_inventory_matches_fixture_and_checks",
        cases::reviewed_source_inventory_matches_fixture_and_checks,
    ),
    (
        "reviewed_api_version_must_match_a_whole_token",
        cases::reviewed_api_version_must_match_a_whole_token,
    ),
    (
        "inventory_rejects_empty_unknown_without_writing_output",
        cases::inventory_rejects_empty_unknown_without_writing_output,
    ),
    (
        "inventory_rejects_padded_unknown_without_writing_output",
        cases::inventory_rejects_padded_unknown_without_writing_output,
    ),
    (
        "checker_rejects_zero_source_line_without_writing_output",
        cases::checker_rejects_zero_source_line_without_writing_output,
    ),
    (
        "checker_rejects_template_pointer_for_sdk_target_without_writing_output",
        cases::checker_rejects_template_pointer_for_sdk_target_without_writing_output,
    ),
    (
        "checker_requires_services_to_match_observed_targets",
        cases::checker_requires_services_to_match_observed_targets,
    ),
    (
        "checker_rejects_nonliteral_resource_evidence_without_output",
        cases::checker_rejects_nonliteral_resource_evidence_without_output,
    ),
    (
        "inline_and_symbolic_resources_keep_provisioning_separate",
        cases::inline_and_symbolic_resources_keep_provisioning_separate,
    ),
    (
        "existing_resource_requires_a_matching_reviewed_bicep_line",
        cases::existing_resource_requires_a_matching_reviewed_bicep_line,
    ),
];

#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn main() -> ExitCode {
    let mut args = env::args_os();
    if args
        .next()
        .as_deref()
        .and_then(|program| Path::new(program).file_name())
        == Some(OsStr::new("bicep"))
    {
        return run_bicep(&args.collect::<Vec<_>>());
    }
    harness::main(TESTS, &env::args().skip(1).collect::<Vec<_>>())
}

#[cfg(unix)]
#[expect(
    clippy::print_stderr,
    reason = "The compiler stand-in reports failed inputs or I/O on standard error."
)]
fn run_bicep(args: &[OsString]) -> ExitCode {
    if !matches!(
        args,
        [command, entry, stdout, no_restore]
            if command == "build" && Path::new(entry).is_file()
                && stdout == "--stdout" && no_restore == "--no-restore"
    ) {
        eprintln!("test Bicep: expected build <file> --stdout --no-restore");
        return ExitCode::from(3);
    }
    match File::open("template.json")
        .and_then(|mut file| io::copy(&mut file, &mut io::stdout().lock()))
    {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("test Bicep: cannot emit template: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn main() {}
