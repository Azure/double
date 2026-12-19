//! The Contoso Expenses sample's one command, `contoso-expenses-sample`.
//!
//! Run it in the sample's folder in the sample's dev container. It checks that the ports Azure
//! Double and the app need are free, restores the app's packages only from the ones the image
//! prepared, builds the app, starts Azure Double with its HTTPS sign-in authority, loads the
//! fictional Contoso tenant, and runs the app at `http://localhost:5000`. Each step is ready only
//! when the process this run started answers on its own listening port. Ctrl+C stops the app and
//! Azure Double.

#[cfg(target_os = "linux")]
mod launch;

use std::io::{self, Write as _};
use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    {
        launch::main()
    }
    #[cfg(not(target_os = "linux"))]
    {
        complain(
            "run the sample in its Linux dev container, as docs/samples/contoso-dotnet.md describes.",
        );
        ExitCode::FAILURE
    }
}

/// Writes one line to standard error with the command's name, ignoring a closed stream.
fn complain(message: &str) {
    let _ = writeln!(io::stderr().lock(), "contoso-expenses-sample: {message}");
}
