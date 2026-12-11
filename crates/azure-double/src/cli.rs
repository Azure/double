use std::env;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::process::ExitCode;

const HELP: &str = "\
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Command groups:
  No command groups are available.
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
        Some(other) => return usage_error("Unknown command or option", other),
    };
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", &extra);
    }

    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn usage_error(problem: &str, argument: &OsStr) -> io::Result<ExitCode> {
    let argument = argument.to_string_lossy();
    writeln!(
        io::stderr().lock(),
        "{problem} \"{}\". Run 'azure-double --help' for usage.",
        argument.escape_debug()
    )?;
    Ok(ExitCode::from(2))
}
