//! Test executable that adds the tenant store to the example and monitor providers, but not the
//! sign-in authority, so the example alone serves the authority's listener.

use std::process::ExitCode;

use azure_double_provider_example::Example;

fn main() -> ExitCode {
    azure_double::run(vec![
        Example::declaration(),
        azure_double_monitor::declaration(),
        azure_double_directory::declaration(),
    ])
}
