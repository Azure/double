//! The `azure-double` command-line entry point.

use std::process::ExitCode;

mod cli;

fn main() -> ExitCode {
    cli::run().unwrap_or(ExitCode::FAILURE)
}
