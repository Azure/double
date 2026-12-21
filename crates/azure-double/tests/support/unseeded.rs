//! The command a test runs an Azure Double executable with. It leaves out `AZURE_DOUBLE_SEED` and
//! `AZURE_DOUBLE_SERVICES`, which a developer's shell may set so that each `start` imports tenant
//! documents or starts only some services, so neither can change what the test sees or stop
//! `start`. The tests in `main.rs` reach it through `support`. A test target of its own declares it
//! once, at its root, and the support modules that start Azure Double use it from there.

use std::ffi::OsStr;
use std::process::Command;

/// The executable `bin` as a command that doesn't inherit `AZURE_DOUBLE_SEED` or
/// `AZURE_DOUBLE_SERVICES`.
pub fn command(bin: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(bin);
    command
        .env_remove("AZURE_DOUBLE_SEED")
        .env_remove("AZURE_DOUBLE_SERVICES");
    command
}
