//! The `azure-double portal` command group.

use std::ffi::OsString;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::{Host, Provider, usage_error};

use crate::faults::Faults;
use crate::management::Catalog;
use crate::requests::Requests;
use crate::server::{self, Failure, Listener, Transport};

const HELP: &str = "\
Usage: azure-double portal start [--port <port>] [--output json]

Starts the Azure Double portal on 127.0.0.1 in the foreground. Once the portal accepts
connections, the first line of standard output reports its URL. Ctrl+C, SIGINT, or SIGTERM
stops the portal, and the command exits with status 0. To run the portal together with the
emulated Azure services, use 'azure-double start'.

Options:
  --port <port>  Listen on this port. Without it, or with 0, the operating system picks a free port.
  --output json  Report readiness as one JSON object: {\"url\":\"<url>\",\"ready\":true}
  --help         Show this help.
";

const HELP_COMMAND: &str = "azure-double portal --help";

pub(super) fn run(
    mut args: impl Iterator<Item = OsString>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    faults: Arc<Faults>,
    requests: Arc<Requests>,
) -> io::Result<ExitCode> {
    match args.next() {
        Some(command) if command == "start" => {
            return start(args, providers, catalog, faults, requests);
        }
        Some(flag) if flag != "--help" => {
            return usage_error("Unknown portal command or option", &flag, HELP_COMMAND);
        }
        _ => {}
    }
    if let Some(extra) = args.next() {
        return usage_error("Unexpected argument", &extra, HELP_COMMAND);
    }
    help()
}

fn help() -> io::Result<ExitCode> {
    io::stdout().lock().write_all(HELP.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn start(
    mut args: impl Iterator<Item = OsString>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    faults: Arc<Faults>,
    requests: Arc<Requests>,
) -> io::Result<ExitCode> {
    let mut port = 0;
    let mut json = false;
    while let Some(arg) = args.next() {
        if arg == "--help" {
            return help();
        }
        if arg != "--port" && arg != "--output" {
            return usage_error("Unexpected argument", &arg, HELP_COMMAND);
        }
        let Some(value) = args.next() else {
            return usage_error("Missing a value for", &arg, HELP_COMMAND);
        };
        if arg == "--output" {
            if value != "json" {
                return usage_error("Unsupported output format", &value, HELP_COMMAND);
            }
            json = true;
        } else if let Some(number) = value.to_str().and_then(|value| value.parse().ok()) {
            port = number;
        } else {
            return usage_error("Invalid port", &value, HELP_COMMAND);
        }
    }

    // The portal serves the management API, which has no authentication, so it listens only on
    // 127.0.0.1.
    let listener = Listener {
        port,
        addresses: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        ipv6_loopback: false,
        transport: Transport::Http(Host::Portal),
    };
    let reported = server::run(
        vec![listener],
        providers,
        catalog,
        faults,
        requests,
        None,
        |origins, _| {
            let url = origins.get(Host::Portal).unwrap_or_default();
            let line = if json {
                format!("{{\"url\":\"{url}\",\"ready\":true}}\n")
            } else {
                format!("Portal ready at {url} (press Ctrl+C to stop)\n")
            };
            let mut stdout = io::stdout().lock();
            stdout.write_all(line.as_bytes())?;
            stdout.flush()
        },
    );
    match reported {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Failure::Bind { source, .. }) if source.kind() == io::ErrorKind::AddrInUse => {
            writeln!(
                io::stderr().lock(),
                "Port {port} is already in use. Stop the program that uses it, or choose another \
                 port with --port."
            )?;
            Ok(ExitCode::FAILURE)
        }
        Err(Failure::Bind { source: error, .. } | Failure::Io(error)) => {
            writeln!(io::stderr().lock(), "The portal could not run: {error}")?;
            Ok(ExitCode::FAILURE)
        }
    }
}
