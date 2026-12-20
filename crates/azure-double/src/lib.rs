//! Azure Double's command line and server. The `azure-double` executable runs them with the
//! services it declares.

use std::process::ExitCode;

use azure_double_provider::registry::{Declaration, Registry};

mod assembly;
mod banner;
mod cli;
mod environment;
mod faults;
mod flags;
mod management;
mod requests;
mod server;
mod service;
mod time;
mod utc;

pub use assembly::LISTENING;
pub use faults::Faults;

/// Runs the `azure-double` command line with the arguments of this process and returns its exit
/// status.
///
/// Each declaration describes one service: what it needs, what it offers, and how to build it. The
/// instance's one service clock is part of every instance, so no declaration builds one. A service
/// that issues or checks anything with a lifetime declares that it needs
/// [`CLOCK`](azure_double_provider::registry::CLOCK), so it and every other service read that
/// clock. Each provider's command group joins the command line, and `azure-double start` serves
/// each provider's routes on the listeners of their hosts. Only the services that `--service`
/// selects, and what they need, start. Every service starts without it.
///
/// The `azure-double time` commands and the `/api/management/time` routes control the clock, and
/// it follows the host until they do.
///
/// Each instance also starts one set of feature flags. A service that reads a flag needs
/// [`FEATURE_FLAGS`](azure_double_flags::FEATURE_FLAGS), so it sees updates from `azure-double flag`
/// and `/api/management/flags`.
pub fn run(declarations: Vec<Declaration>) -> ExitCode {
    let declared = std::iter::once(assembly::clock()).chain(declarations);
    cli::run(Registry::new(declared.collect())).unwrap_or(ExitCode::FAILURE)
}
