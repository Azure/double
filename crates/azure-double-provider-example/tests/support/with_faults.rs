//! Test executable that adds the fault provider to the example and monitor providers.

use std::process::ExitCode;

use azure_double::Faults;
use azure_double_provider_example::Example;

fn main() -> ExitCode {
    azure_double::run(vec![
        Example::declaration(),
        azure_double_monitor::declaration(),
        Faults::declaration(),
    ])
}
