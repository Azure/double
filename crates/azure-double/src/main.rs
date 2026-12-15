//! The `azure-double` command-line entry point.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double::Faults;
use azure_double_ambient::{Clock, Randomness, SystemClock};
use azure_double_directory::{Directory, Management};
use azure_double_provider::Provider;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// `Management` serves the management operations of the one tenant store, `directory`.
/// `Faults` serves the built-in fault rule commands; an executable that doesn't want them leaves
/// it out.
fn providers() -> Vec<Box<dyn Provider>> {
    let directory = Arc::new(Directory::new());
    let faults = Faults::new(SystemClock::new(), Clock::default(), Randomness::new());
    vec![Box::new(Management::new(directory)), Box::new(faults)]
}

fn main() -> ExitCode {
    azure_double::run(providers())
}
