//! An `azure-double` executable that serves only the example provider, built the same way as the
//! real one: the provider registers itself with a declaration.

use std::process::ExitCode;

use azure_double_provider_example::Example;

fn main() -> ExitCode {
    azure_double::run(vec![
        Example::declaration(),
        azure_double_monitor::declaration(),
    ])
}
