//! The `azure-double` command-line entry point.

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_directory::{Directory, Management};
use azure_double_provider::Provider;

mod graph;

/// The providers this build serves. Adding a provider adds one entry here.
///
/// `Management` serves the management operations of the one tenant store, `directory`.
/// Every provider that reads the Microsoft Entra directory, such as Microsoft Graph and the
/// sign-in authority, gets a clone of the same `directory`, so they all see one tenant store.
/// A provider that issues or checks anything with a lifetime takes a clone of `clock`, the
/// instance's one service clock, such as `Box::new(Issuer::with_clock(clock.clone()))`.
fn providers(_clock: &ServiceClock) -> Result<Vec<Box<dyn Provider>>, String> {
    let directory = Arc::new(Directory::new());
    Ok(vec![
        Box::new(Management::new(Arc::clone(&directory))),
        Box::new(graph::Graph::new(Arc::clone(&directory))?),
    ])
}

fn main() -> ExitCode {
    let clock = ServiceClock::new();
    match providers(&clock) {
        Ok(providers) => azure_double::run(clock, providers),
        Err(message) => {
            let _ = writeln!(io::stderr(), "{message}");
            ExitCode::FAILURE
        }
    }
}
