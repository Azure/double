//! What `start` prints: its help, and the endpoints once every listener is ready.

use std::net::IpAddr;

use azure_double_provider::{APP_SERVICE_TOKEN_PATH, Host, Origins};
use hyper::Uri;
use serde_json::{Map, Value, json};

use super::{SERVICES, managed_identity};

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
                          [--host-certificate <name>=<certificate>,<key>]... [--bind <address>]...
                          [--trust-root <certificate>]... [--request-log <path>]
                          [--managed-identity-origin <origin> [--managed-identity-header <secret>]]
                          [--output json]

Runs Azure Double in the foreground: the portal and each emulated Azure service, each on its own
listener unless HTTPS origins share a port. Every listener listens on 127.0.0.1 unless --bind
names other addresses. The portal serves plain HTTP, and each other listener does too unless its
origin option makes it serve HTTPS. The managed identity listener, when it runs, listens on the
address its origin names instead, which can be 169.254.169.254. Once every listener accepts
connections, standard output lists each endpoint and the 'az cloud register' command that points
the Azure CLI at them. Ctrl+C, SIGINT, or SIGTERM stops every listener, and the command exits
with status 0.

Options:
";

const HELP_TAIL: &str = "\
With a port of 0, the operating system picks a free port.

An origin is https://<host> or https://<host>:<port>, and its port defaults to 443. Clients must
resolve <host> to an address the listener listens on. When <host> is localhost or ends in
.localhost, the listener also listens on ::1, if this machine has it. Its default certificate comes
from the installation root, which certifies localhost, 127.0.0.1, and <vault>.vault.localhost;
'azure-double certificate --help' shows how clients can trust it. Any other host needs the
operator's own certificate and key, as PEM files, through --host-certificate. Use
--host-certificate localhost=<certificate>,<key> to override the default for localhost.
Each HTTPS listener presents the certificate for the host name the client asks for.

An origin's host can be *.<domain>, such as *.vault.azure.net, to serve every name one label
under <domain>. Its certificate must list the same wildcard. HTTPS origins with the same port
share one listener. It sends each request to the service whose host the request names,
preferring an exact name to a wildcard, and answers 421 (Misdirected Request) when no service
there has that name, or when the name differs from the one the client connected with.

The managed identity listener runs only with --managed-identity-origin, at http://<address> or
http://<address>:<port>, whose port defaults to 80. <address> is a loopback address, or
169.254.169.254, where released clients reach the Azure Instance Metadata Service (IMDS). It
serves IMDS's /metadata/identity/oauth2/token and App Service's /MSI/token, and answers an App
Service request whose X-IDENTITY-HEADER isn't the secret with 401. Azure Double never adds an
address to a network interface. To serve 169.254.169.254, give it to a container, as in
'podman network create --internal --subnet 169.254.169.0/24 imds' and
'podman run --network imds --ip 169.254.169.254 ...', or add it to a host's loopback interface
with 'sudo ip address add 169.254.169.254/32 dev lo'. Port 80 needs root or the
CAP_NET_BIND_SERVICE capability.

--bind moves every listener but the portal's and the managed identity listener to the addresses
it names, in place of 127.0.0.1 and ::1. The portal stays on 127.0.0.1, since its management API
has no authentication. The managed identity listener stays at the address its origin names, since
released clients look for it only there. 0.0.0.0 is every IPv4 address and :: every IPv6
address. Any address beyond loopback lets other machines reach the emulated services, which also
have no authentication, so start warns about each one.
";

/// The help, with lines for each listener's port and origin options.
pub(super) fn help() -> String {
    let options: Vec<(String, String)> = SERVICES
        .iter()
        .flat_map(|service| {
            let port = (
                format!("{} <port>", service.option),
                if service.host == Host::DevOps {
                    "Run the Azure DevOps listener on this plain-HTTP port. Off by default."
                        .to_owned()
                } else {
                    format!(
                        "The {} listener's plain-HTTP port. Default: {}.",
                        service.listener, service.port
                    )
                },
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
                "--trust-root <certificate>".to_owned(),
                "Trust each root in this PEM file when a".to_owned(),
            ),
            (
                String::new(),
                "provider calls an HTTPS server. Repeatable.".to_owned(),
            ),
            (
                format!("{} <origin>", managed_identity::ORIGIN_OPTION),
                format!(
                    "Run the {} listener over HTTP at <origin>.",
                    managed_identity::LISTENER
                ),
            ),
            (
                format!("{} <secret>", managed_identity::HEADER_OPTION),
                format!(
                    "The App Service secret the {} listener checks.",
                    managed_identity::LISTENER
                ),
            ),
            (
                String::new(),
                "Default: 32 random hexadecimal digits each start.".to_owned(),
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
                "--bind <address>".to_owned(),
                "Listen on this IP address. Repeatable.".to_owned(),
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
    /// The host name clients connect to, which may be a wildcard such as `*.vault.azure.net`. For
    /// plain HTTP it's the listener's first address, in URL form, such as `127.0.0.1` or `[::1]`.
    pub(super) host: String,
    /// The port the service's listener is bound to.
    pub(super) port: u16,
    /// The addresses the service's listener is bound to.
    pub(super) bind: Vec<IpAddr>,
}

/// The managed identity listener, when it runs: where clients reach it and the App Service
/// secret it checks.
pub(super) struct ManagedIdentity<'a> {
    pub(super) reach: Reach,
    pub(super) secret: &'a str,
}

/// The App Service settings a client reads, as `(name, value)` pairs: `IDENTITY_ENDPOINT`, the
/// token URL at the listener's origin, and `IDENTITY_HEADER`, the secret. App Service documents
/// both, and the token path `/MSI/token`:
/// <https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference>.
fn app_service_settings(origin: &str, secret: &str) -> [(&'static str, String); 2] {
    [
        (
            "IDENTITY_ENDPOINT",
            format!("{}{APP_SERVICE_TOKEN_PATH}", origin.trim_end_matches('/')),
        ),
        ("IDENTITY_HEADER", secret.to_owned()),
    ]
}

/// Readiness as one JSON object, such as
/// `{"endpoints":{"authority":"http://127.0.0.1:7402/",...},"hosts":[...],"ready":true}`.
/// `reach` has one entry for each service, in [`SERVICES`] order. `hosts` lists them, each as
/// `{"service":"authority","scheme":"http","host":"127.0.0.1","port":7402,"bind":["127.0.0.1"]}`,
/// so a client can find the port of a service whose origin leaves out its scheme's default port,
/// and the addresses its listener is bound to.
/// With the managed identity listener, `endpoints` and `hosts` list it as `managedIdentity`,
/// and `managedIdentity` gives the App Service settings:
/// `{"appService":{"IDENTITY_ENDPOINT":"<origin>MSI/token","IDENTITY_HEADER":"<secret>"}}`.
pub(super) fn ready_json(
    origins: &Origins,
    reach: &[Option<Reach>],
    managed_identity: Option<&ManagedIdentity<'_>>,
) -> String {
    let mut endpoints: Map<String, Value> = SERVICES
        .iter()
        .filter_map(|service| {
            origins
                .get(service.host)
                .map(|origin| (service.host.name().to_owned(), Value::from(origin)))
        })
        .collect();
    let mut hosts: Vec<Value> = SERVICES
        .iter()
        .zip(reach)
        .filter_map(|(service, reach)| {
            reach
                .as_ref()
                .map(|reach| host_entry(service.host.name(), reach))
        })
        .collect();
    let mut ready = json!({ "ready": true });
    if let Some(managed_identity) = managed_identity {
        let key = Host::ManagedIdentity.name();
        let origin = endpoint(origins, Host::ManagedIdentity);
        endpoints.insert(key.to_owned(), Value::from(origin));
        hosts.push(host_entry(key, &managed_identity.reach));
        let settings: Map<String, Value> = app_service_settings(origin, managed_identity.secret)
            .into_iter()
            .map(|(name, value)| (name.to_owned(), Value::from(value)))
            .collect();
        ready[key] = json!({ "appService": settings });
    }
    ready["endpoints"] = Value::Object(endpoints);
    ready["hosts"] = Value::from(hosts);
    format!("{ready}\n")
}

/// One service's entry in the `hosts` list of `--output json`.
fn host_entry(service: &str, reach: &Reach) -> Value {
    let bind: Vec<String> = reach.bind.iter().map(ToString::to_string).collect();
    json!({
        "service": service,
        "scheme": reach.scheme,
        "host": reach.host,
        "port": reach.port,
        "bind": bind,
    })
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
///
/// With the managed identity listener, the banner lists its endpoint too, and then the App
/// Service settings. MSAL, which the Azure SDKs' managed identity credentials use, picks Service
/// Fabric over App Service when `IDENTITY_SERVER_THUMBPRINT` is set too, so the banner says to
/// leave it and the other sources' settings unset. For IMDS, MSAL.NET 4.93.0
/// (`src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs`) and MSAL
/// Python 1.40.0 (`msal/managed_identity.py`) send requests to the address in
/// `AZURE_POD_IDENTITY_AUTHORITY_HOST` instead of `http://169.254.169.254`, so the banner says to
/// leave that unset too.
pub(super) fn banner(origins: &Origins, managed_identity: Option<&ManagedIdentity<'_>>) -> String {
    let mut rows: Vec<(&str, &str)> = SERVICES
        .iter()
        .filter_map(|service| {
            origins
                .get(service.host)
                .map(|origin| (service.label, origin))
        })
        .collect();
    if managed_identity.is_some() {
        rows.push((
            managed_identity::LABEL,
            endpoint(origins, Host::ManagedIdentity),
        ));
    }
    let width = rows
        .iter()
        .map(|(label, _)| label.len())
        .max()
        .unwrap_or_default();
    let mut endpoints = String::new();
    for (label, url) in rows {
        let padding = " ".repeat(width - label.len());
        endpoints.extend(["  ", label, &padding, "  ", url, "\n"]);
    }
    let mut settings = String::new();
    if let Some(managed_identity) = managed_identity {
        settings.push_str(
            "To use App Service managed identity with Azure Double, set these, and leave \
             IDENTITY_SERVER_THUMBPRINT, MSI_ENDPOINT, MSI_SECRET, and IMDS_ENDPOINT unset:\n\n",
        );
        let origin = endpoint(origins, Host::ManagedIdentity);
        for (name, value) in app_service_settings(origin, managed_identity.secret) {
            settings.extend(["  ", name, "=", &value, "\n"]);
        }
        settings.push_str(
            "\nTo use IMDS instead, leave all of them unset, and AZURE_POD_IDENTITY_AUTHORITY_HOST \
             too: MSAL sends IMDS requests to its address instead of 169.254.169.254.\n",
        );
        settings.push('\n');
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
         az cloud set --name {CLOUD}\n\n{settings}Press Ctrl+C to stop.\n"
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

    fn banner_of(origins: &Origins) -> String {
        banner(origins, None)
    }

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
        let text = banner_of(&origins("http://127.0.0.1:7404/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:7404 "),
            "{text}"
        );
    }

    // A wildcard origin serves every vault under its domain, so the suffix is that domain, with
    // the port only when it isn't https's default.
    #[test]
    fn the_key_vault_suffix_is_the_domain_of_a_wildcard_origin() {
        let text = banner_of(&origins("https://*.vault.azure.net/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.azure.net "),
            "{text}"
        );
        let text = banner_of(&origins("https://*.vault.azure.net:8443/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.azure.net:8443 "),
            "{text}"
        );
    }

    // An origin leaves out port 80, but the Azure CLI reaches a vault over https, whose default
    // port is 443, so the suffix still has to name port 80.
    #[test]
    fn the_key_vault_suffix_names_port_80_when_the_origin_leaves_it_out() {
        let text = banner_of(&origins("http://127.0.0.1/"));
        assert!(
            text.contains(" --suffix-keyvault-dns .vault.localhost:80 "),
            "{text}"
        );
    }
}
