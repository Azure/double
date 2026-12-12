//! The `azure-double` command-line entry point.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double_directory::{Directory, Management};
use azure_double_provider::Provider;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// `Management` serves the management operations of the one tenant store, `directory`.
fn providers() -> Vec<Box<dyn Provider>> {
    let directory = Arc::new(Directory::new());
    vec![Box::new(Management::new(directory))]
}

fn main() -> ExitCode {
    azure_double::run(providers())
}
