//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener, and prints what a client needs to reach them.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_provider::{Host, Origins, Provider, usage_error};
use hyper::Uri;
use serde_json::{Map, Value, json};

use crate::faults::Faults;
use crate::management::Catalog;
use crate::server::{self, Failure};

/// One listener that `start` runs.
struct Service {
    host: Host,
    /// Labels the endpoint in the startup banner.
    label: &'static str,
    /// Names the listener in help and errors, as in "the portal listener".
    listener: &'static str,
    /// The option that sets the listener's port.
    option: &'static str,
    /// The port the listener uses without its option. The defaults are fixed, so a cloud
    /// registered with the Azure CLI keeps working each time Azure Double starts.
    port: u16,
    /// The endpoint's name in `--output json`.
    key: &'static str,
}

/// The listeners `start` runs, in the order it reports them.
const SERVICES: [Service; 5] = [
    Service {
        host: Host::Portal,
        label: "Portal",
        listener: "portal",
        option: "--portal-port",
        port: 7400,
        key: "portal",
    },
    Service {
        host: Host::ResourceManager,
        label: "Resource Manager",
        listener: "Resource Manager",
        option: "--resource-manager-port",
        port: 7401,
        key: "resourceManager",
    },
    Service {
        host: Host::Authority,
        label: "Sign-in authority",
        listener: "sign-in authority",
        option: "--authority-port",
        port: 7402,
        key: "authority",
    },
    Service {
        host: Host::Graph,
        label: "Microsoft Graph",
        listener: "Microsoft Graph",
        option: "--graph-port",
        port: 7403,
        key: "graph",
    },
    Service {
        host: Host::KeyVault,
        label: "Key Vault",
        listener: "Key Vault",
        option: "--key-vault-port",
        port: 7404,
        key: "keyVault",
    },
];

/// The name the printed Azure CLI commands register the endpoints under.
const CLOUD: &str = "AzureDouble";

/// The audience of the Resource Manager tokens that the printed command makes the Azure CLI ask
/// for: the public cloud's `active_directory_resource_id`
/// (<https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L371>).
/// The Azure CLI asks for every Resource Manager token for that value followed by `/.default`
/// (<https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141>),
/// so its tokens carry the audience that Resource Manager accepts, not the listener's address.
const ARM_AUDIENCE: &str = "https://management.core.windows.net/";

const HELP_HEAD: &str = "\
Usage: azure-double start [--portal-port <port>] [--resource-manager-port <port>]
                          [--authority-port <port>] [--graph-port <port>]
                          [--key-vault-port <port>] [--output json]

Runs Azure Double on 127.0.0.1 in the foreground: the portal and each emulated Azure service,
each on its own plain-HTTP listener. Once every listener accepts connections, standard output
lists each endpoint and the 'az cloud register' command that points the Azure CLI at them.
Ctrl+C, SIGINT, or SIGTERM stops every listener, and the command exits with status 0.

Options:
";

const HELP_TAIL: &str = "\
With a port of 0, the operating system picks a free port.
";

const HELP_COMMAND: &str = "azure-double start --help";

pub(super) fn run(
    mut args: impl Iterator<Item = OsString>,
    providers: &[Arc<dyn Provider>],
    catalog: Catalog,
    faults: Arc<Faults>,
) -> io::Result<ExitCode> {
    let mut ports = SERVICES.map(|service| service.port);
    let mut json = false;
    while let Some(arg) = args.next() {
        if arg == "--help" {
            io::stdout().lock().write_all(help().as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        let service = SERVICES.iter().position(|service| arg == service.option);
        if service.is_none() && arg != "--output" {
            return usage_error("Unexpected argument", &arg, HELP_COMMAND);
        }
        let Some(value) = args.next() else {
            return usage_error("Missing a value for", &arg, HELP_COMMAND);
        };
        match service {
            Some(index) => match value.to_str().and_then(|value| value.parse().ok()) {
                Some(port) => ports[index] = port,
                None => return usage_error("Invalid port", &value, HELP_COMMAND),
            },
            None if value == "json" => json = true,
            None => return usage_error("Unsupported output format", &value, HELP_COMMAND),
        }
    }
    if let Some((first, second)) = shared_port(&ports) {
        let problem = format!(
            "{} and {} both choose port",
            SERVICES[first].option, SERVICES[second].option
        );
        let port = OsString::from(ports[first].to_string());
        return usage_error(&problem, &port, HELP_COMMAND);
    }

    let listeners: Vec<(Host, u16)> = SERVICES
        .iter()
        .zip(ports)
        .map(|(service, port)| (service.host, port))
        .collect();
    let reported = server::run(&listeners, providers, catalog, faults, |origins| {
        let text = if json {
            ready_json(origins)
        } else {
            banner(origins)
        };
        let mut stdout = io::stdout().lock();
        stdout.write_all(text.as_bytes())?;
        stdout.flush()
    });
    let message = match reported {
        Ok(()) => return Ok(ExitCode::SUCCESS),
        Err(Failure::Bind { host, port, source }) => {
            let service = SERVICES
                .iter()
                .find(|service| service.host == host)
                .expect("start runs only these hosts");
            let listener = service.listener;
            let option = service.option;
            if source.kind() == io::ErrorKind::AddrInUse {
                format!(
                    "Port {port} is already in use, so the {listener} listener can't start. Stop \
                     the program that uses it, or choose another port with {option}."
                )
            } else {
                format!(
                    "The {listener} listener can't listen on port {port}: {source}. Choose \
                     another port with {option}."
                )
            }
        }
        Err(Failure::Io(error)) => format!("Azure Double could not run: {error}"),
    };
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
}

/// Finds the first two listeners given the same port, other than 0, which lets the operating
/// system pick a different free port for each.
fn shared_port(ports: &[u16]) -> Option<(usize, usize)> {
    ports.iter().enumerate().find_map(|(first, port)| {
        let second = ports[first + 1..]
            .iter()
            .position(|other| *port != 0 && other == port)?;
        Some((first, first + 1 + second))
    })
}

/// The help, with one line for each listener's port option.
fn help() -> String {
    let options: Vec<(String, String)> = SERVICES
        .iter()
        .map(|service| {
            (
                format!("{} <port>", service.option),
                format!(
                    "The {} listener's port. Default: {}.",
                    service.listener, service.port
                ),
            )
        })
        .chain([
            (
                "--output json".to_owned(),
                "Report readiness as one JSON object:".to_owned(),
            ),
            (
                String::new(),
                "{\"ready\":true,\"endpoints\":{\"portal\":\"<url>\", ...}}".to_owned(),
            ),
            ("--help".to_owned(), "Show this help.".to_owned()),
        ])
        .collect();
    let width = options
        .iter()
        .map(|(option, _)| option.len())
        .max()
        .unwrap_or_default();
    let mut text = String::from(HELP_HEAD);
    for (option, summary) in &options {
        let padding = " ".repeat(width - option.len());
        text.extend(["  ", option, &padding, "  ", summary, "\n"]);
    }
    text.extend(["\n", HELP_TAIL]);
    text
}

/// The origin of `host`, which every listener `start` runs has.
fn endpoint(origins: &Origins, host: Host) -> &str {
    origins.get(host).unwrap_or_default()
}

/// Readiness as one JSON object, such as
/// `{"endpoints":{"authority":"http://127.0.0.1:7402/",...},"ready":true}`.
fn ready_json(origins: &Origins) -> String {
    let endpoints: Map<String, Value> = SERVICES
        .iter()
        .map(|service| {
            (
                service.key.to_owned(),
                Value::from(endpoint(origins, service.host)),
            )
        })
        .collect();
    format!("{}\n", json!({ "ready": true, "endpoints": endpoints }))
}

/// The startup banner: each endpoint, then the Azure CLI commands that register and select them.
///
/// The option names, and the endpoints the Azure CLI reads, come from azure-cli 2.94.1:
/// `azure/cli/core/cloud.py` and `azure/cli/command_modules/cloud/custom.py`. `az cloud register`
/// requires the Resource Manager endpoint, the sign-in authority, and the audience of Resource
/// Manager tokens. The Azure CLI also reads the Microsoft Graph endpoint for its `az ad` and
/// `az role` commands and the Key Vault DNS suffix for its `az keyvault` commands. It fills in its
/// management endpoint from the Resource Manager endpoint, and it reads its other endpoints and
/// suffixes only for services that Azure Double doesn't emulate, so the commands leave them unset.
fn banner(origins: &Origins) -> String {
    let width = SERVICES
        .iter()
        .map(|service| service.label.len())
        .max()
        .unwrap_or_default();
    let mut endpoints = String::new();
    for service in &SERVICES {
        let padding = " ".repeat(width - service.label.len());
        let url = endpoint(origins, service.host);
        endpoints.extend(["  ", service.label, &padding, "  ", url, "\n"]);
    }
    let resource_manager = endpoint(origins, Host::ResourceManager);
    // The Azure CLI writes the public cloud's sign-in authority without a trailing slash and
    // its other endpoints with one, so the commands do the same.
    let authority = endpoint(origins, Host::Authority).trim_end_matches('/');
    let graph = endpoint(origins, Host::Graph);
    // The Azure CLI reaches a vault at `https://` followed by the vault's name and this suffix, as
    // it reaches `https://<name>.vault.azure.net` in the public cloud. Names under `localhost`
    // are reserved for this machine, and the port is the Key Vault listener's. The suffix names the
    // port even when the origin leaves out its scheme's default, since `https` defaults to 443.
    let key_vault = key_vault_port(endpoint(origins, Host::KeyVault));
    format!(
        "Azure Double is running on this machine. It never stands in for Azure in production.\n\n\
         {endpoints}\nTo use the Azure CLI with Azure Double, register it as a cloud and select \
         it:\n\n  az cloud register --name {CLOUD} --endpoint-resource-manager {resource_manager} \
         --endpoint-active-directory {authority} --endpoint-active-directory-resource-id \
         {ARM_AUDIENCE} --endpoint-microsoft-graph-resource-id {graph} \
         --suffix-keyvault-dns .vault.localhost:{key_vault} --skip-endpoint-discovery\n  \
         az cloud set --name {CLOUD}\n\nPress Ctrl+C to stop.\n"
    )
}

/// The port of the Key Vault listener's origin, which leaves out its scheme's default port.
fn key_vault_port(origin: &str) -> u16 {
    let uri = origin.parse::<Uri>().unwrap_or_default();
    uri.port_u16().unwrap_or(match uri.scheme_str() {
        Some("https") => 443,
        _ => 80,
    })
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Host, Origins};

    use super::banner;

    fn origins(key_vault: &str) -> Origins {
        Origins::new(vec![
            (Host::Portal, "http://127.0.0.1:7400/".to_owned()),
            (Host::ResourceManager, "http://127.0.0.1:7401/".to_owned()),
            (Host::Authority, "http://127.0.0.1:7402/".to_owned()),
            (Host::Graph, "http://127.0.0.1:7403/".to_owned()),
            (Host::KeyVault, key_vault.to_owned()),
        ])
    }

    #[test]
    fn the_key_vault_suffix_names_the_listener_port() {
        let text = banner(&origins("http://127.0.0.1:7404/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:7404 "),
            "{text}"
        );
    }

    // An origin leaves out port 80, but the Azure CLI reaches a vault over https, whose default
    // port is 443, so the suffix still has to name port 80.
    #[test]
    fn the_key_vault_suffix_names_port_80_when_the_origin_leaves_it_out() {
        let text = banner(&origins("http://127.0.0.1/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:80 "),
            "{text}"
        );
    }
}
