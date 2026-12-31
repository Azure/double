use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use azure_double_ambient::Space;
use azure_double_provider::registry::Registry;
use azure_double_provider::{CommandGroup, usage_error};

use crate::assembly::Assembly;
use crate::banner;
use crate::environment::{Environment, Variable};
use crate::management::Catalog;

mod addressing;
mod certificate;
mod change;
mod client;
mod cloud;
mod directory;
mod init;
mod management;
mod portal;
mod start;

pub(crate) use cloud::Registration;
pub(crate) use start::endpoints;

/// The command groups that are part of the command line itself, as name and summary. A provider's
/// group with the same name is never run.
const BUILT_IN_GROUPS: [(&str, &str); 6] = [
    (
        "certificate",
        "Manage the installation root for HTTPS certificates.",
    ),
    (
        "client",
        "Run a client against an explicit test scenario in its own profile.",
    ),
    (
        "cloud",
        "Register Azure Double as a cloud in clients, or print client settings.",
    ),
    ("directory", "Check a tenant document."),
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
  init    Create an editable tenant seed for the Azure CLI.
  start   Run Azure Double on this machine.
  status  Check that this machine is ready for the running Azure Double.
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

/// The version line. The build script sets `AZURE_DOUBLE_BUILD_VERSION`, which `/api/status`
/// reports too.
const VERSION: &str = concat!(
    env!("CARGO_PKG_NAME"),
    " ",
    env!("AZURE_DOUBLE_BUILD_VERSION"),
    "\n"
);

const HELP_COMMAND: &str = "azure-double --help";

pub(crate) fn run(registry: Registry) -> io::Result<ExitCode> {
    dispatch(arguments(), registry, &Environment::from_process())
}

/// The arguments after the program's name.
#[expect(
    clippy::disallowed_methods,
    reason = "the command line reads the process's arguments once, when it starts"
)]
fn arguments() -> impl Iterator<Item = OsString> {
    std::env::args_os().skip(1)
}

/// Runs the command that `args`, the arguments after the program's name, select, with the declared
/// configuration in `environment`.
fn dispatch(
    mut args: impl Iterator<Item = OsString>,
    registry: Registry,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let option = args.next();
    // `start` selects the services it starts, so it assembles them itself, after it reads the
    // command line and before it binds a listener.
    if option.as_deref().is_some_and(|command| command == "start") {
        return start::run(args, registry, environment);
    }
    if option.as_deref().is_some_and(|command| command == "status") {
        return cloud::status(args, environment, &registry);
    }
    if option.as_deref().is_some_and(|command| command == "init") {
        return init::run(args);
    }
    if option.as_deref().is_some_and(|command| command == "client") {
        return client::run(args, environment);
    }
    let Assembly {
        providers,
        catalog,
        services,
        ..
    } = match Assembly::new(registry, &[], false, Space::default(), false) {
        Ok(assembly) => assembly,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let groups: Vec<CommandGroup> = providers
        .iter()
        .filter_map(|provider| provider.command_group())
        .collect();
    let help = match option.as_deref() {
        None => true,
        Some(flag) if flag == "--help" => true,
        Some(flag) if flag == "--version" => false,
        Some(group) if group == "certificate" => return certificate::run(args, environment),
        Some(group) if group == "cloud" => return cloud::run(args, environment),
        Some(group) if group == "directory" => return directory::run(args),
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
        show_banner(environment)?;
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
fn show_banner(environment: &Environment) -> io::Result<()> {
    let stderr = io::stderr();
    let no_color = banner::no_color(environment.get(Variable::NoColor));
    match banner::palette(stderr.is_terminal(), no_color) {
        Some(palette) => stderr.lock().write_all(banner::render(palette).as_bytes()),
        None => Ok(()),
    }
}
#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::sync::mpsc;

    use azure_double_provider::registry::{Built, Declaration, Registry};
    use azure_double_provider::{Call, Host, Provider, Response, Route};

    use super::{BUILT_IN_GROUPS, CAPABILITIES, dispatch};
    use crate::environment::Environment;

    /// A provider that reports each [`Provider::serving`] call it gets.
    struct Told(mpsc::Sender<Vec<Host>>);

    impl Provider for Told {
        fn routes(&self) -> Vec<Route> {
            Vec::new()
        }

        fn handle(&self, _call: &Call<'_>) -> Response {
            Response::default()
        }

        fn serving(&self, hosts: &[Host]) {
            let _ = self.0.send(hosts.to_vec());
        }
    }

    #[test]
    fn a_command_that_serves_nothing_tells_no_provider_it_is_serving() {
        for args in [
            vec![],
            vec!["--help"],
            vec!["--version"],
            vec!["start", "--help"],
            vec!["start", "--no-such-option"],
            vec!["portal", "--help"],
            vec!["portal", "start", "--help"],
            vec!["directory", "--help"],
            vec!["no-such-command"],
        ] {
            let (sender, receiver) = mpsc::channel();
            let told = Declaration::new("told", "Reports serving calls.", move |_| {
                Ok(Built::new().provider(Box::new(Told(sender))))
            })
            .hosts(&[Host::Graph]);
            let registry = Registry::new(vec![crate::assembly::clock(), told]);

            let ran = dispatch(
                args.iter().map(OsString::from),
                registry,
                &Environment::default(),
            );

            assert!(ran.is_ok(), "{args:?}");
            assert_eq!(receiver.try_iter().count(), 0, "{args:?}");
        }
    }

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
