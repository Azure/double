//! What `start` prints: its help, and the endpoints once every listener is ready.

use azure_double_provider::{Host, Origins};
use hyper::Uri;
use serde_json::{Map, Value, json};

use super::SERVICES;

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
Usage: azure-double start [--<listener>-port <port> | --<listener>-origin <origin>]...
                          [--host-certificate <name>=<certificate>,<key>]... [--request-log <path>]
                          [--output json]

Runs Azure Double on 127.0.0.1 in the foreground: the portal and each emulated Azure service,
each on its own listener unless HTTPS origins share a port. The portal serves plain HTTP, and each
other listener does too unless its origin option makes it serve HTTPS. Once every listener accepts
connections, standard output lists each endpoint and the 'az cloud register' command that points
the Azure CLI at them. Ctrl+C, SIGINT, or SIGTERM stops every listener, and the command exits with
status 0.

Options:
";

const HELP_TAIL: &str = "\
With a port of 0, the operating system picks a free port.

An origin is https://<host> or https://<host>:<port>, and its port defaults to 443. The listener
still listens on 127.0.0.1, so clients must resolve <host> to 127.0.0.1. Its certificate comes
from the installation root, which certifies localhost, 127.0.0.1, and <vault>.vault.localhost;
'azure-double certificate --help' shows how clients can trust it. Any other host needs the
operator's own certificate and key, as PEM files, through --host-certificate. Each HTTPS listener
presents the certificate for the host name the client asks for.

An origin's host can be *.<domain>, such as *.vault.azure.net, to serve every name one label
under <domain>. Its certificate must list the same wildcard. HTTPS origins with the same port
share one listener. It sends each request to the service whose host the request names,
preferring an exact name to a wildcard, and answers 421 (Misdirected Request) when no service
there has that name, or when the name differs from the one the client connected with.
";

/// The help, with lines for each listener's port and origin options.
pub(super) fn help() -> String {
    let options: Vec<(String, String)> = SERVICES
        .iter()
        .flat_map(|service| {
            let port = (
                format!("{} <port>", service.option),
                format!(
                    "The {} listener's plain-HTTP port. Default: {}.",
                    service.listener, service.port
                ),
            );
            let origin = service.origin.map(|origin| {
                (
                    format!("{origin} <origin>"),
                    format!(
                        "Serve the {} listener over HTTPS at <origin>.",
                        service.listener
                    ),
                )
            });
            [Some(port), origin].into_iter().flatten()
        })
        .chain([
            (
                "--host-certificate <name>=<certificate>,<key>".to_owned(),
                "Present this PEM certificate and key to HTTPS".to_owned(),
            ),
            (
                String::new(),
                "clients that ask for <name>. Repeatable.".to_owned(),
            ),
            (
                "--output json".to_owned(),
                "Report readiness as one JSON object:".to_owned(),
            ),
            (
                String::new(),
                "{\"ready\":true,\"endpoints\":{\"portal\":\"<url>\", ...},".to_owned(),
            ),
            (
                String::new(),
                "\"hosts\":[{\"service\":\"portal\",\"port\":7400, ...}, ...]}".to_owned(),
            ),
            (
                "--request-log <path>".to_owned(),
                "Also append each request to this file as JSON Lines.".to_owned(),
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

/// Where clients reach one service, for its entry in the `hosts` list of `--output json`.
pub(super) struct Reach {
    /// `http` or `https`.
    pub(super) scheme: &'static str,
    /// The host name clients connect to, which may be a wildcard such as `*.vault.azure.net`.
    pub(super) host: String,
    /// The port the service's listener is bound to.
    pub(super) port: u16,
}

/// Readiness as one JSON object, such as
/// `{"endpoints":{"authority":"http://127.0.0.1:7402/",...},"hosts":[...],"ready":true}`.
/// `reach` has one entry for each service, in [`SERVICES`] order. `hosts` lists them, each as
/// `{"service":"authority","scheme":"http","host":"127.0.0.1","port":7402}`,
/// so a client can find the port of a service whose origin leaves out its scheme's default port.
pub(super) fn ready_json(origins: &Origins, reach: &[Reach]) -> String {
    let endpoints: Map<String, Value> = SERVICES
        .iter()
        .map(|service| {
            (
                service.host.name().to_owned(),
                Value::from(endpoint(origins, service.host)),
            )
        })
        .collect();
    let hosts: Vec<Value> = SERVICES
        .iter()
        .zip(reach)
        .map(|(service, reach)| {
            json!({
                "service": service.host.name(),
                "scheme": reach.scheme,
                "host": reach.host,
                "port": reach.port,
            })
        })
        .collect();
    format!(
        "{}\n",
        json!({ "ready": true, "endpoints": endpoints, "hosts": hosts })
    )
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
pub(super) fn banner(origins: &Origins) -> String {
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
    // it reaches `https://<name>.vault.azure.net` in the public cloud.
    let key_vault = key_vault_suffix(endpoint(origins, Host::KeyVault));
    format!(
        "Azure Double is running on this machine. It never stands in for Azure in production.\n\n\
         {endpoints}\nTo use the Azure CLI with Azure Double, register it as a cloud and select \
         it:\n\n  az cloud register --name {CLOUD} --endpoint-resource-manager {resource_manager} \
         --endpoint-active-directory {authority} --endpoint-active-directory-resource-id \
         {ARM_AUDIENCE} --endpoint-microsoft-graph-resource-id {graph} \
         --suffix-keyvault-dns {key_vault} --skip-endpoint-discovery\n  \
         az cloud set --name {CLOUD}\n\nPress Ctrl+C to stop.\n"
    )
}

/// The Key Vault DNS suffix for the Key Vault listener's origin.
///
/// A wildcard origin, such as `https://*.vault.azure.net/`, serves every vault under its domain,
/// so the suffix is that domain, with the port the origin names when it isn't 443. Otherwise
/// vaults are under `vault.localhost`, since names under `localhost` are reserved for this
/// machine, and the suffix names the listener's port even when the origin leaves out its scheme's
/// default, since `https` defaults to 443.
fn key_vault_suffix(origin: &str) -> String {
    match origin.strip_prefix("https://*") {
        Some(domain) => domain.trim_end_matches('/').to_owned(),
        None => format!(".vault.localhost:{}", key_vault_port(origin)),
    }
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

    // A wildcard origin serves every vault under its domain, so the suffix is that domain, with
    // the port only when it isn't https's default.
    #[test]
    fn the_key_vault_suffix_is_the_domain_of_a_wildcard_origin() {
        let text = banner(&origins("https://*.vault.azure.net/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.azure.net "),
            "{text}"
        );
        let text = banner(&origins("https://*.vault.azure.net:8443/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.azure.net:8443 "),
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
