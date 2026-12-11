use std::env;
use std::ffi::OsStr;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use crate::banner;

mod directory;
mod portal;

const HELP: &str = "\
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Command groups:
  directory  Check directory configuration.
  portal     Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Options:
  --help     Show this help.
  --version  Print the package name and version.
";

pub(super) fn run() -> io::Result<ExitCode> {
    let mut args = env::args_os().skip(1);
    let option = args.next();
    let text = match option.as_deref() {
        None => HELP,
        Some(flag) if flag == "--help" => HELP,
        Some(flag) if flag == "--version" => {
            concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n")
        }
        Some(group) if group == "directory" => return directory::run(args),
        Some(group) if group == "portal" => return portal::run(args),
        Some(other) => return usage_error("Unknown command or option", other),
    };
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", &extra);
    }

    if text == HELP {
        show_banner()?;
    }
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

/// Decorates help for a person at a terminal. Redirected standard error stays empty, so
/// scripts and log files see only the help on standard output.
fn show_banner() -> io::Result<()> {
    let stderr = io::stderr();
    let no_color = banner::no_color(env::var_os("NO_COLOR").as_deref());
    match banner::palette(stderr.is_terminal(), no_color) {
        Some(palette) => stderr.lock().write_all(banner::render(palette).as_bytes()),
        None => Ok(()),
    }
}

fn usage_error(problem: &str, argument: &OsStr) -> io::Result<ExitCode> {
    usage_error_with_help(problem, argument, "azure-double --help")
}

pub(super) fn usage_error_with_help(
    problem: &str,
    argument: &OsStr,
    help: &str,
) -> io::Result<ExitCode> {
    let argument = argument.to_string_lossy();
    writeln!(
        io::stderr().lock(),
        "{problem} \"{}\". Run '{help}' for usage.",
        argument.escape_debug()
    )?;
    Ok(ExitCode::from(2))
}
