use std::env;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_monitor::{Capture, Monitor};
use azure_double_provider::{CommandGroup, Provider, Standard, usage_error};

use crate::banner;
use crate::faults::Faults;
use crate::management::Catalog;
use crate::names::HostNames;
use crate::requests::Requests;
use crate::server::Services;
use crate::time::Time;

mod certificate;
mod directory;
mod hosts;
mod management;
mod portal;
mod start;

/// The command groups that are part of the command line itself, as name and summary. A provider's
/// group with the same name is never run, and no management noun can start with one.
pub(crate) const BUILT_IN_GROUPS: [(&str, &str); 5] = [
    (
        "certificate",
        "Manage the installation root for HTTPS certificates.",
    ),
    ("directory", "Check a tenant document."),
    (
        "hosts",
        "Point public host names at this machine's listeners in the hosts file.",
    ),
    (
        "management",
        "Print the reference for the management commands and API.",
    ),
    ("portal", "Run the Azure Double portal on this machine."),
];

const HELP_HEAD: &str = "\
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
";

/// Follows the group list. It starts without a line continuation, which would drop the indent.
const GROUP_SYNTAX: &str = "  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]
";

const OPTIONS: &str = "
Options:
  --help     Show this help.
  --version  Print the package name and version.
";

/// The commands the portal's `/api/status` reports as available. The portal itself is
/// running when anyone reads that list, so it isn't one of them. Keep this list next to the
/// dispatch below, and add a command to both.
pub(crate) const CAPABILITIES: &[&str] = &["directory check"];

const VERSION: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"), "\n");

const HELP_COMMAND: &str = "azure-double --help";

pub(crate) fn run(clock: ServiceClock, providers: Vec<Box<dyn Provider>>) -> io::Result<ExitCode> {
    let faults = Arc::new(Faults::new(clock.clone()));
    let requests = Arc::new(Requests::default());
    let services = Services {
        faults: Arc::clone(&faults),
        requests: Arc::clone(&requests),
        authorizer: Arc::new(Standard),
    };
    // The service clock, fault rules, and the request log are part of every instance, and their
    // operations list after the providers'. The monitor reads the request log and lists after it.
    let mut providers: Vec<Arc<dyn Provider>> = providers
        .into_iter()
        .map(Arc::from)
        .chain([
            Arc::new(Time::new(clock)) as Arc<dyn Provider>,
            Arc::clone(&faults) as Arc<dyn Provider>,
            Arc::clone(&requests) as Arc<dyn Provider>,
            Arc::new(Monitor::new(Arc::clone(&requests) as Arc<dyn Capture>)) as Arc<dyn Provider>,
        ])
        .collect();
    // So are host names, which ask every other provider for its names, and list last.
    let names = HostNames::new(providers.clone());
    providers.push(Arc::new(names));
    let catalog = match Catalog::new(&providers) {
        Ok(catalog) => catalog,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let groups: Vec<CommandGroup> = providers
        .iter()
        .filter_map(|provider| provider.command_group())
        .collect();
    let mut args = env::args_os().skip(1);
    let option = args.next();
    let help = match option.as_deref() {
        None => true,
        Some(flag) if flag == "--help" => true,
        Some(flag) if flag == "--version" => false,
        Some(command) if command == "start" => {
            return start::run(args, &providers, catalog, services);
        }
        Some(group) if group == "certificate" => return certificate::run(args),
        Some(group) if group == "directory" => return directory::run(args),
        Some(group) if group == "hosts" => return hosts::run(args),
        Some(group) if group == "portal" => {
            return portal::run(args, &providers, catalog, services);
        }
        Some(group) if group == "management" => {
            return management::group(&catalog, &args.collect::<Vec<OsString>>());
        }
        Some(name) => {
            let all: Vec<OsString> = std::iter::once(name.to_owned()).chain(args).collect();
            if let Some(ran) = management::dispatch(&catalog, &groups, &all) {
                return ran;
            }
            let Some(group) = groups.iter().find(|group| name == group.name) else {
                return usage_error("Unknown command or option", name, HELP_COMMAND);
            };
            return (group.run)(&all[1..]);
        }
    };
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", &extra, HELP_COMMAND);
    }

    let text = if help {
        show_banner()?;
        help_text(&groups, &catalog)
    } else {
        VERSION.to_owned()
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

/// Lists the built-in command groups, then each provider's group, with the summaries aligned, and
/// then the management commands.
fn help_text(groups: &[CommandGroup], catalog: &Catalog) -> String {
    let entries: Vec<(&str, &str)> = BUILT_IN_GROUPS
        .into_iter()
        .chain(groups.iter().map(|group| (group.name, group.summary)))
        .collect();
    let width = entries
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or_default();
    let mut text = String::from(HELP_HEAD);
    for (name, summary) in entries {
        let padding = " ".repeat(width - name.len());
        text.extend(["  ", name, &padding, "  ", summary, "\n"]);
    }
    text.push_str(GROUP_SYNTAX);
    text.push_str(&management::help_section(catalog));
    text.push_str(OPTIONS);
    text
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
#[cfg(test)]
mod tests {
    use super::{BUILT_IN_GROUPS, CAPABILITIES};

    #[test]
    fn reported_capabilities_name_built_in_groups() {
        let groups = BUILT_IN_GROUPS.map(|(name, _)| name);
        assert!(CAPABILITIES.contains(&"directory check"));
        for capability in CAPABILITIES {
            let group = capability.split(' ').next().unwrap_or_default();
            assert!(
                groups.contains(&group),
                "{capability} names no command group"
            );
        }
    }
}
