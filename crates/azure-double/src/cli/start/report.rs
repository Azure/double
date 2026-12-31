//! What `start` prints: its help, and the endpoints once every listener is ready.

use std::net::IpAddr;

use azure_double_provider::registry::Protocol;
use azure_double_provider::{APP_SERVICE_TOKEN_PATH, Host, Origins};
use serde_json::{Map, Value, json};

use super::super::addressing::{ADDRESSING_OPTION, NAME_SUFFIX_OPTION};
use super::super::cloud::Registration;
use super::seed::{self, Seeding};
use super::{Service, managed_identity};

const HELP_HEAD: &str = "\
Usage: azure-double start [--addressing localhost|named [--name-suffix <suffix>]]
                          [--<listener>-port <port> | --<listener>-origin <origin>]...
                          [--host-certificate <name>=<certificate>,<key>]... [--bind <address>]...
                          [--portal-bind <address>]
                          [--trust-root <certificate>]... [--request-log <path>] [--service <name>]...
                          [--seed <document>]...
                          [--managed-identity-origin <origin> [--managed-identity-header <secret>]]
                          [--output json]

Runs Azure Double in the foreground: the portal and each emulated Azure service, each on its own
listener unless HTTPS origins share a port. Every listener listens on 127.0.0.1 unless --bind
or --portal-bind names other addresses. The portal serves plain HTTP. Resource Manager, the
sign-in authority, and Microsoft Graph serve HTTPS at the origins the addressing gives them, and
Key Vault and Azure DevOps serve plain HTTP, unless a port or origin option chooses otherwise.
The managed identity listener, when it runs, listens on the address its origin names instead,
which can be 169.254.169.254. Once every listener accepts connections, standard output lists
each endpoint and the 'az cloud register' command that points the Azure CLI at them. Ctrl+C,
SIGINT, or SIGTERM stops every listener, and the command exits with status 0.

Options:
";

const HELP_TAIL: &str = "\
With a port of 0, the operating system picks a free port.

--addressing chooses how start names each service. The default, localhost, serves Resource
Manager, the sign-in authority, and Microsoft Graph at https://localhost:7401, :7402, and :7403,
with the public cloud's identities. named serves Azure Double's own cloud, with each service
under the name suffix: https://management.<suffix>:7401, https://login.<suffix>:7402,
https://graph.<suffix>:7403, and each vault at https://<vault>.vault.<suffix>:7404, with
identities derived from the suffix. --name-suffix chooses the suffix, azure-double.localhost by
default, and must end in .localhost. Clients reach these names only where *.localhost resolves
to this machine natively; elsewhere use the default.

Without --service, start reads the services to start from AZURE_DOUBLE_SERVICES, a list of names
separated by commas, and with neither, every service starts. Any --service replaces the variable.
--service starts only the services it names, the services those need, and the platform's own, and
a request for a service that isn't running gets an error that names the option to start it. A
name that isn't a service, a need that nothing offers, and services that conflict fail before any
listener binds. 'azure-double service show' lists what runs.

Before any listener starts, start imports each tenant document that --seed names, in order, as
'azure-double tenant import' does. A later document with the same organization id replaces an
earlier one. Without --seed, start imports the documents that AZURE_DOUBLE_SEED lists, separated
as PATH separates them: with ':' on Linux and macOS, and ';' on Windows. Any --seed replaces the
variable. A seed that can't be read or imported, or a start without the directory service, stops
start with status 1, and no listener starts. Tenants live only in memory, so give the same seeds
each time start runs, or set AZURE_DOUBLE_SEED once. The banner lists each seeded tenant, its
authority address, and the users who can sign in to it, and --output json lists them as
\"tenants\". Without the authority service, no one can sign in, so the banner gives no authority
address and --output json gives it as null.

Set AZURE_DOUBLE_NETWORK_ADDRESS to an IP address to choose the address that services report as
each caller's, as Key Vault does in x-ms-keyvault-network-info. Without it, they report the
address each connection comes from. It changes no listener and no connection.

Generated identifiers and random draws come from one seed, and --output json reports it as
\"seed\". Set AZURE_DOUBLE_RANDOM_SEED to that number to have a later start that gets the same
requests in the same order generate the same identifiers. Keys and secrets never come from it.

Set AZURE_DOUBLE_SHOW_SECRETS=1 to debug a refused Blob or Queue Storage signature. The error
quotes the string that was signed, and without the variable it redacts the secrets in it.

An origin is https://<host> or https://<host>:<port>, with port 443 by default. Names are
restricted to localhost, 127.0.0.1, and names under the name suffix, such as
graph.azure-double.localhost. The Key Vault origin may also be a wildcard such as
*.vault.azure-double.localhost, under which the vault the Key Vault configuration names with
vaultName answers, such as contoso.vault.azure-double.localhost, but not a wildcard directly
under the name suffix, such as *.azure-double.localhost. The same rule lets the origin of a
listener that speaks a protocol other than HTTP be a wildcard. Each start issues each HTTPS
listener a certificate from the installation root for localhost, 127.0.0.1, ::1, and the names
that listener serves; 'azure-double certificate names' lists every name. Start changes no trust
store and no name resolution.
Use --host-certificate localhost=<certificate>,<key> to override the localhost SNI certificate.
Use --host-certificate for other names under the name suffix or a wildcard under it. By default
localhost HTTPS origins also bind ::1 when available. HTTPS origins with the same port
share one listener. It sends each request to the service whose host the request names,
and answers 421 (Misdirected Request) when no service
there has that name, or when the name differs from the one the client connected with.

The managed identity listener runs only with --managed-identity-origin, at http://<address> or
http://<address>:<port>, whose port defaults to 80. <address> is a loopback address, or
169.254.169.254, where released clients reach the Azure Instance Metadata Service (IMDS). It
serves IMDS's /metadata/identity/oauth2/token and App Service's /MSI/token, and answers an App
Service request whose X-IDENTITY-HEADER isn't the secret with 403. Azure Double never adds an
address to a network interface. To serve 169.254.169.254, give it to a container, as in
'podman network create --internal --subnet 169.254.169.0/24 imds' and
'podman run --network imds --ip 169.254.169.254 ...', or add it to a host's loopback interface
with 'sudo ip address add 169.254.169.254/32 dev lo'. Port 80 needs root or the
CAP_NET_BIND_SERVICE capability.

--bind moves every listener but the portal's and the managed identity listener to the addresses
it names, in place of 127.0.0.1 and ::1. The portal stays on 127.0.0.1 unless --portal-bind moves
it, since its management API has no authentication. The managed identity listener stays at the
address its origin names, since released clients look for it only there. 0.0.0.0 is every IPv4
address and :: every IPv6 address. Any address beyond loopback lets other machines reach the
emulated services, which also have no authentication, so start warns about each one.

--portal-bind moves the portal's listener, with the management API it serves, to the address it
names, in place of 127.0.0.1: 0.0.0.0, ::, 127.0.0.1, or ::1, the addresses whose portal page the
management API answers. It's for a container, where 127.0.0.1 is the container's own
loopback and a published port can't reach it. Run 'start --portal-bind 0.0.0.0' in the container,
and publish the port only on the host's loopback address, as in
'podman run -p 127.0.0.1:7400:7400 ...'. The management API refuses a request whose Host header
names another address than 127.0.0.1, localhost, or [::1]. That stops DNS rebinding, where a web
page points its own host name at this machine, but any program that reaches the port can still
name 127.0.0.1 and use the API, so start warns about an address beyond loopback.
";

/// The end of the help when a provider declares a stream listener.
const HELP_STREAMS: &str = "
A listener that speaks a protocol other than HTTP runs without TLS on its port option, or with TLS
at its origin option, whose origin always has a port. It shares its port with no other listener.
";

/// The help rows of the options that name a file, two rows each.
const FILE_OPTIONS: [(&str, &str); 6] = [
    (
        "--host-certificate <name>=<certificate>,<key>",
        "Present this PEM certificate and key to HTTPS",
    ),
    ("", "clients that ask for <name>. Repeatable."),
    (
        "--trust-root <certificate>",
        "Trust each root in this PEM file when a",
    ),
    ("", "provider calls an HTTPS server. Repeatable."),
    (
        "--seed <document>",
        "Import this tenant document before any",
    ),
    ("", "listener starts. Repeatable."),
];

/// The help lines for one listener's port option and, when it has one, its origin option.
fn listener_options(service: &Service) -> impl Iterator<Item = (String, String)> {
    let port = (
        format!("{} <port>", service.option),
        if let Protocol::Stream { .. } = service.protocol {
            format!(
                "Run the {} listener on this port without TLS. Off by default.",
                service.listener
            )
        } else if let Some(default) = service.port {
            format!(
                "The {} listener's plain-HTTP port. Default: {}.",
                service.listener, default
            )
        } else {
            format!(
                "Run the {} listener on this plain-HTTP port. Off by default.",
                service.listener
            )
        },
    );
    let origin = service.origin.map(|origin| {
        (
            format!("{origin} <origin>"),
            match service.protocol {
                Protocol::Http => format!(
                    "Serve the {} listener over HTTPS at <origin>.",
                    service.listener
                ),
                Protocol::Stream { .. } => format!(
                    "Serve the {} listener over TLS at {}://<host>:<port>.",
                    service.listener,
                    service.protocol.scheme(true)
                ),
            },
        )
    });
    [Some(port), origin].into_iter().flatten()
}

/// The help, with lines for each listener's port and origin options.
pub(super) fn help(inventory: &[Service]) -> String {
    let options: Vec<(String, String)> = inventory
        .iter()
        .flat_map(listener_options)
        .chain(
            FILE_OPTIONS
                .iter()
                .map(|(option, summary)| ((*option).to_owned(), (*summary).to_owned())),
        )
        .chain([
            (
                format!("{ADDRESSING_OPTION} localhost|named"),
                "Name each service at localhost, the default,".to_owned(),
            ),
            (
                String::new(),
                "or under the name suffix, Azure Double's own cloud.".to_owned(),
            ),
            (
                format!("{NAME_SUFFIX_OPTION} <suffix>"),
                "With named, the suffix, ending in .localhost.".to_owned(),
            ),
            (String::new(), "Default: azure-double.localhost.".to_owned()),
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
                "--portal-bind <address>".to_owned(),
                "Listen on this IP address for the portal.".to_owned(),
            ),
            (
                "--service <name>".to_owned(),
                "Start only this service and what it needs. Repeatable.".to_owned(),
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
    if inventory
        .iter()
        .any(|service| service.protocol != Protocol::Http)
    {
        text.push_str(HELP_STREAMS);
    }
    text
}

/// The origin of `host`, which every listener `start` runs has.
fn endpoint(origins: &Origins, host: Host) -> &str {
    origins.get(host).unwrap_or_default()
}

/// Where clients reach one service, for its entry in the `hosts` list of `--output json`.
pub(super) struct Reach {
    /// `http`, `https`, or the scheme of a stream listener.
    pub(super) scheme: String,
    /// The concrete host name clients connect to. For
    /// plain HTTP it's localhost by default for services, or the listener's first address, in URL form, such as `127.0.0.1` or `[::1]`.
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

/// Each running host's origin by the host's name, such as `resourceManager`, as `start --output
/// json` and the portal's `/api/status` report them in `endpoints`.
pub(crate) fn endpoints(origins: &Origins) -> Map<String, Value> {
    origins
        .iter()
        .map(|(host, origin)| (host.name().to_owned(), Value::from(origin)))
        .collect()
}

/// Readiness as one JSON object, such as
/// `{"endpoints":{"authority":"http://localhost:7402/",...},"hosts":[...],"ready":true}`.
/// `reach` has one entry for each service in inventory order. `hosts` lists them, each as
/// `{"service":"authority","scheme":"http","host":"localhost","port":7402,"bind":["127.0.0.1"]}`,
/// so a client can find the port of a service whose origin leaves out its scheme's default port,
/// and the addresses its listener is bound to.
/// With the managed identity listener, `endpoints` and `hosts` list it as `managedIdentity`,
/// and `managedIdentity` gives the App Service settings:
/// `{"appService":{"IDENTITY_ENDPOINT":"<origin>MSI/token","IDENTITY_HEADER":"<secret>"}}`.
/// With seeded tenants, `tenants` lists each one, its authority address, and the users who sign in
/// to it. `seed` is the seed of the generated identifiers, as text because it can exceed the
/// integers that JSON readers such as JavaScript's keep exactly.
pub(super) fn ready_json(
    origins: &Origins,
    inventory: &[Service],
    reach: &[Option<Reach>],
    managed_identity: Option<&ManagedIdentity<'_>>,
    seeding: &Seeding,
    seed: u64,
) -> String {
    let mut hosts: Vec<Value> = inventory
        .iter()
        .zip(reach)
        .filter_map(|(service, reach)| {
            reach
                .as_ref()
                .map(|reach| host_entry(service.host.name(), reach))
        })
        .collect();
    let mut ready = json!({ "ready": true, "seed": seed.to_string() });
    if let Some(managed_identity) = managed_identity {
        let key = Host::ManagedIdentity.name();
        let origin = endpoint(origins, Host::ManagedIdentity);
        hosts.push(host_entry(key, &managed_identity.reach));
        let settings: Map<String, Value> = app_service_settings(origin, managed_identity.secret)
            .into_iter()
            .map(|(name, value)| (name.to_owned(), Value::from(value)))
            .collect();
        ready[key] = json!({ "appService": settings });
    }
    ready["endpoints"] = Value::Object(endpoints(origins));
    ready["hosts"] = Value::from(hosts);
    if !seeding.tenants.is_empty() {
        ready["tenants"] = seed::json_tenants(seeding, endpoint(origins, Host::Authority));
    }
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

/// The startup banner: each endpoint, each seeded tenant with the users who sign in to it, then
/// the Azure CLI commands that register and select the endpoints.
///
/// The option names, and the endpoints the Azure CLI reads, come from azure-cli 2.94.1:
/// `azure/cli/core/cloud.py` and `azure/cli/command_modules/cloud/custom.py`. `az cloud register`
/// requires the Resource Manager endpoint, the sign-in authority, and the audience of Resource
/// Manager tokens. The Azure CLI also reads the Microsoft Graph endpoint for its `az ad` and
/// `az role` commands. The cloud name and the audience of Resource Manager tokens come from the
/// cloud profile, as `GET /metadata/endpoints` publishes them, so a client that registers by
/// discovery and one that runs the printed command ask for the same audience. The Key Vault DNS
/// suffix follows a wildcard Key Vault origin, as the metadata's does. Any other Key Vault origin
/// is an address, not a suffix to append to vault names, so the registration leaves it unset.
///
/// With the managed identity listener, the banner lists its endpoint too, and then the App
/// Service settings. MSAL, which the Azure SDKs' managed identity credentials use, picks Service
/// Fabric over App Service when `IDENTITY_SERVER_THUMBPRINT` is set too, so the banner says to
/// leave it and the other sources' settings unset. For IMDS, MSAL.NET 4.93.0
/// (`src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs`) and MSAL
/// Python 1.40.0 (`msal/managed_identity.py`) send requests to the address in
/// `AZURE_POD_IDENTITY_AUTHORITY_HOST` instead of `http://169.254.169.254`, so the banner says to
/// leave that unset too.
pub(super) fn banner(
    origins: &Origins,
    inventory: &[Service],
    managed_identity: Option<&ManagedIdentity<'_>>,
    seeding: &Seeding,
) -> String {
    let mut rows: Vec<(&str, &str)> = inventory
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
    // The Azure CLI writes the public cloud's sign-in authority without a trailing slash and
    // its other endpoints with one, so the commands do the same.
    let registration = Registration::for_listeners(
        origins.cloud(),
        endpoint(origins, Host::ResourceManager),
        endpoint(origins, Host::Authority),
        endpoint(origins, Host::Graph),
        origins.key_vault_dns_suffix(),
    );
    let register = registration.azure_cli_arguments().join(" ");
    let tenants = seed::banner_section(seeding, &registration.authority);
    let name = &registration.name;
    format!(
        "Azure Double is running on this machine. It never stands in for Azure in production.\n\n\
         {endpoints}\n{tenants}To use the Azure CLI with Azure Double, register it as a cloud and \
         select it:\n\n  az {register}\n  az cloud set --name {name}\n\n{settings}Press Ctrl+C \
         to stop.\n"
    )
}

#[cfg(test)]
mod tests {
    use azure_double_provider::{Host, Origins};

    use super::{Seeding, banner, seed};

    fn banner_of(origins: &Origins) -> String {
        let unseeded = Seeding {
            tenants: Vec::new(),
            sign_in: seed::SignIn::Running,
        };
        banner(origins, &super::super::PLATFORM, None, &unseeded)
    }

    fn origins(key_vault: &str) -> Origins {
        Origins::new(vec![
            (Host::Portal, "http://127.0.0.1:7400/".to_owned()),
            (Host::ResourceManager, "http://localhost:7401/".to_owned()),
            (Host::Authority, "http://localhost:7402/".to_owned()),
            (Host::Graph, "http://localhost:7403/".to_owned()),
            (Host::KeyVault, key_vault.to_owned()),
        ])
    }

    #[test]
    fn the_key_vault_address_includes_the_listener_port_without_registering_a_dns_suffix() {
        let text = banner_of(&origins("http://localhost:7404/"));
        assert!(
            text.contains("Key Vault          http://localhost:7404/"),
            "{text}"
        );
        assert!(!text.contains("--suffix-keyvault-dns"), "{text}");
    }

    // Port 80 stays implicit in the service's HTTP address; registration must not turn it
    // into an HTTPS vault suffix.
    #[test]
    fn the_key_vault_address_omits_port_80_without_registering_a_dns_suffix() {
        let text = banner_of(&origins("http://localhost/"));
        assert!(
            text.contains("Key Vault          http://localhost/\n"),
            "{text}"
        );
        assert!(!text.contains("--suffix-keyvault-dns"), "{text}");
    }

    // A wildcard origin locates its configured vault by name under a suffix, so the command
    // registers the suffix that the cloud metadata publishes for it.
    #[test]
    fn a_wildcard_key_vault_origin_registers_its_dns_suffix() {
        let text = banner_of(&origins("https://*.vault.azure-double.localhost:7404/"));
        assert!(
            text.contains(
                "--suffix-keyvault-dns .vault.azure-double.localhost:7404 --skip-endpoint-discovery"
            ),
            "{text}"
        );
    }
}
