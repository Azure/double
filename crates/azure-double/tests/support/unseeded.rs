//! The command a test runs an Azure Double executable with. It leaves out `AZURE_DOUBLE_SEED`,
//! which a developer's shell may set so that each `start` imports tenant documents, so a seed
//! there can't change what the test sees or stop `start`. A test declares this module once, at its
//! root, and the support modules that start Azure Double use it from there.

use std::ffi::OsStr;
use std::process::Command;

/// The executable `bin` as a command that doesn't inherit `AZURE_DOUBLE_SEED`.
pub fn command(bin: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(bin);
    command.env_remove("AZURE_DOUBLE_SEED");
    command
}
