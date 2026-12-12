//! The `azure-double` command-line entry point.

use std::process::ExitCode;
use std::sync::Arc;

use azure_double_directory::{Directory, Management};
use azure_double_entra::Entra;
use azure_double_provider::Provider;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// Every provider that reads the Microsoft Entra directory, such as Microsoft Graph and the
/// sign-in authority, gets a clone of the same `directory`, so they all see one tenant store.
fn providers() -> Vec<Box<dyn Provider>> {
    let directory = Arc::new(Directory::new());
    vec![
        Box::new(Entra::new(Arc::clone(&directory))),
        Box::new(Management::new(directory)),
    ]
}

fn main() -> ExitCode {
    azure_double::run(providers())
}
