//! The management reference, `docs/management-reference.md`, as a page of `cargo xtask pages`.
//!
//! The text comes from the `azure-double` program, which prints it from the definitions it serves,
//! so writing or checking this page builds the program. It isn't in [`crate::pages::PAGES`],
//! which `cargo xtask lint-content` checks, so the content rules don't build the program. A test
//! of `azure-double` fails on a stale reference.

use std::error::Error;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::cargo;
use crate::pages::Page;

pub(crate) const PAGE: Page = Page {
    path: "docs/management-reference.md",
    render,
};

const ARGS: [&str; 7] = [
    "run",
    "--locked",
    "--package",
    "azure-double",
    "--",
    "management",
    "reference",
];

/// Whether the workspace at `root` has the program that prints the reference.
pub(crate) fn applies(root: &Path) -> bool {
    root.join("crates/azure-double/Cargo.toml").is_file()
}

/// The reference that the program of the workspace at `root` prints.
fn render(root: &Path) -> Result<String, Box<dyn Error>> {
    // Cargo's progress and errors go to the terminal, because the build can take minutes.
    let output = Command::new(cargo())
        .args(ARGS)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(format!("`cargo {}` failed with {}", ARGS.join(" "), output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}
