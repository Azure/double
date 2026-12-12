//! Azure Double's command line and server. The `azure-double` executable runs them with the
//! providers it serves.

use std::process::ExitCode;

use azure_double_provider::Provider;

mod banner;
mod cli;
mod faults;
mod management;
mod requests;
mod server;
mod utc;

pub use faults::Faults;

/// Runs the `azure-double` command line with the arguments of this process and returns its exit
/// status.
///
/// Each provider's command group joins the command line, and `azure-double start` serves each
/// provider's routes on the listeners of their hosts.
pub fn run(providers: Vec<Box<dyn Provider>>) -> ExitCode {
    cli::run(providers).unwrap_or(ExitCode::FAILURE)
}
