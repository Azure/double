# Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, and that no invocation waits for input. The [directory tests](../crates/azure-double/tests/directory.rs) run `directory check` on the [tenant document corpus](../crates/azure-double-directory/tests/corpus.json). The [import tests](../crates/azure-double-directory/tests/import.rs) import the same documents, so the two checks can be compared. The [start tests](../crates/azure-double/tests/start.rs) run `azure-double start` and send HTTP requests to each listener. The [HTTPS tests](../crates/azure-double-provider-example/tests/https.rs) run it with HTTPS origins and connect with TLS clients that trust only the exported installation root or an operator's own root. The [certificate tests](../crates/azure-double/tests/certificate.rs) run `env` and `export` with a temporary state directory, and `trust --browser-profile` and `untrust --browser-profile` with a temporary profile. The tests that connect a released client or change a trust store build only with a Cargo feature, and [Run the checks locally](local-checks.md#certificate-command-tests) describes how to run them. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear. The [management tests](../crates/azure-double/tests/management.rs), [fault tests](../crates/azure-double/tests/fault.rs), and [request log tests](../crates/azure-double/tests/request.rs) start Azure Double, send management commands and API requests to it, and check the answers, the errors, and the versions.

On Linux, the start suite checks that the server exits cleanly within the shutdown bound with an idle portal connection open. It verifies that the process holds a listening socket for each advertised port before interruption and that none of its original sockets is still listening after exit. A different socket can take the same address without failing the test.

[Open the Azure Linux 4 dev container](dev-container.md) and run the CLI and directory test suites from the repository root. The container supplies `script`, which the terminal tests use to give the CLI a terminal. The captures below show the output format. The test list, count, filtered-out count, and elapsed time vary with the checkout and machine.

```console
$ cargo test --locked -p azure-double --test main cli::
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.78s
     Running tests/main.rs (target/debug/build/azure-double/cc887a37ca6d0bb7/out/main-cc887a37ca6d0bb7)

running 17 tests
test cli::help_lists_the_start_command ... ok
test cli::start_help_lists_each_listener_option_and_its_default ... ok
test cli::portal_help_lists_start_options ... ok
test cli::version_output_is_machine_readable ... ok
test cli::help_lists_groups_and_notice ... ok
test cli::unknown_command_is_actionable ... ok
test cli::portal_rejects_invalid_arguments_with_group_help ... ok
test cli::terminal::empty_no_color_keeps_color ... ok
test cli::terminal::version_on_terminal_has_no_banner ... ok
test cli::terminal::help_redirected_to_file_stays_plain ... ok
test cli::terminal::banner_precedes_help ... ok
test cli::terminal::banner_only_on_terminal ... ok
test cli::terminal::no_color_respected ... ok
test cli::closed_stdin_does_not_block ... ok
test cli::terminal::usage_errors_on_terminal_show_only_the_error ... ok
test cli::terminal::no_color_keeps_banner ... ok
test cli::start_rejects_invalid_arguments_with_its_help ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 342 filtered out; finished in 0.15s

$ cargo test --locked -p azure-double --test main directory::
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running tests/main.rs (target/debug/build/azure-double/cc887a37ca6d0bb7/out/main-cc887a37ca6d0bb7)

running 9 tests
test directory::check_reports_a_file_it_cannot_read ... ok
test directory::check_reads_a_document_that_starts_with_a_byte_order_mark ... ok
test directory::check_reads_what_tenant_show_writes ... ok
test directory::check_reports_where_json_breaks_without_echoing_it ... ok
test directory::check_wants_a_json_object ... ok
test directory::help_says_the_check_reads_a_tenant_document ... ok
test directory::usage_errors_show_the_command_syntax ... ok
test directory::check_accepts_every_document_that_imports_and_counts_what_it_holds ... ok
test directory::check_refuses_every_document_that_import_refuses_with_the_same_message ... ok

test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 350 filtered out; finished in 0.20s
```
