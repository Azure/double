//! The `azure-double` command-line entry point.

use std::process::ExitCode;

use azure_double_provider::Provider;

/// The providers this build serves. Adding a provider adds one entry here.
fn providers() -> Vec<Box<dyn Provider>> {
    Vec::new()
}

fn main() -> ExitCode {
    azure_double::run(providers())
}
