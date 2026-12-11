//! The `azure-double` command-line entry point.

use std::process::ExitCode;

mod banner;
mod cli;
mod portal;

fn main() -> ExitCode {
    cli::run().unwrap_or(ExitCode::FAILURE)
}
