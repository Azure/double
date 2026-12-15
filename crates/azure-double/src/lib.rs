//! Azure Double's command line and server. The `azure-double` executable runs them with the
//! providers it serves.

use std::process::ExitCode;

use azure_double_ambient::ServiceClock;
use azure_double_provider::Provider;

mod banner;
mod cli;
mod faults;
mod management;
mod requests;
mod server;
mod time;
mod utc;

pub use faults::Faults;

/// Runs the `azure-double` command line with the arguments of this process and returns its exit
/// status.
///
/// Each provider's command group joins the command line, and `azure-double start` serves each
/// provider's routes on the listeners of their hosts.
///
/// `clock` is the instance's service clock. Pass the same clock to every provider that issues or
/// checks anything with a lifetime, so they agree on the time. The `azure-double time` commands
/// and the `/api/management/time` routes control it, and it follows the host until they do.
pub fn run(clock: ServiceClock, providers: Vec<Box<dyn Provider>>) -> ExitCode {
    cli::run(clock, providers).unwrap_or(ExitCode::FAILURE)
}
