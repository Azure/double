//! The `azure-double` command-line entry point.

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let version = format!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
    match writeln!(io::stdout(), "{version}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
