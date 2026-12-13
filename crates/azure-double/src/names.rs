//! Host names: the public DNS names at which clients on this machine reach Azure Double's
//! listeners, such as `graph.microsoft.com` when the Microsoft Graph listener's origin names it.
//!
//! A released client has its service's host name built in, and it asks the system's resolver for
//! that name's address. `azure-double hosts apply` writes an entry for each name listed here into
//! the system's hosts file, the file the resolver reads before it asks a DNS server, so the
//! client's requests reach the listener, at the address it listens on, instead of Azure.
//!
//! The list has the host name in each listener's origin, unless it's `localhost` or an IP address,
//! which need no entry, and then each name a provider gives for its resources, such as one for
//! each Key Vault vault. It's built afresh each time it's asked for, so it follows the providers'
//! data. Every Azure Double instance has it, so it's built in rather than declared by a provider.
//! A person or an agent reads it with `azure-double host name list` or
//! `GET /api/management/host-names`.

use std::net::IpAddr;
use std::sync::Arc;

use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Origins, Output, Provider,
    Record, Reply, Response, Route,
};
use serde_json::{Map, Value};

const LIST: &str = "host-name-list";

/// The path of the `host name list` operation, under the management prefix.
pub(crate) const PATH: &str = "/host-names";

/// The host names that released clients have built in for the services with one public name each,
/// in the order [`list`] gives them: Azure Resource Manager, the sign-in authority, and Microsoft
/// Graph, as the Azure public cloud names them (`az cloud show --name AzureCloud`). Key Vault has a
/// name for each vault, which only a running instance can list. `azure-double hosts apply` points
/// these names at this machine before the first start, when no instance answers to list its names.
pub(crate) const BUILT_IN: [&str; 3] = [
    "management.azure.com",
    "login.microsoftonline.com",
    "graph.microsoft.com",
];

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The host name, in lowercase, such as graph.microsoft.com.",
};

const ADDRESS: Field = Field {
    name: "address",
    kind: Kind::Text,
    required: true,
    summary: "The address at which a client on this machine reaches the listener that answers at the name: the first loopback address it listens on, or its first address when it has no loopback address. 127.0.0.1 stands for every IPv4 address, 0.0.0.0, and ::1 for every IPv6 address, ::.",
};

const PORT: Field = Field {
    name: "port",
    kind: Kind::Integer,
    required: true,
    summary: "The port of the listener that answers at the name, such as 443. On Linux, azure-double hosts apply gives the program the permission to listen on the port when Linux keeps it for privileged programs, as it keeps ports below 1024 by default.",
};

const HOST: Field = Field {
    name: "host",
    kind: Kind::Text,
    required: true,
    summary: "The listener that answers at the name, as azure-double start names its endpoint: portal, resourceManager, authority, graph, keyVault, devOps, or managedIdentity.",
};

const ENTRY: &[Field] = &[NAME, ADDRESS, PORT, HOST];

/// One host name and the listener that answers at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostName {
    pub(crate) name: String,
    pub(crate) address: IpAddr,
    pub(crate) port: u16,
    pub(crate) host: Host,
}

/// The built-in provider of the `host name list` operation. It asks the other providers for their
/// names each time the operation runs.
pub(crate) struct HostNames {
    providers: Vec<Arc<dyn Provider>>,
}

impl HostNames {
    /// Lists the names of `providers`, the providers an instance serves.
    pub(crate) fn new(providers: Vec<Arc<dyn Provider>>) -> Self {
        Self { providers }
    }
}

impl Provider for HostNames {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// Host names declare no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        vec![Operation {
            id: LIST,
            summary: "List the host names that clients on this machine resolve to Azure Double's listeners with azure-double hosts apply.",
            noun: "host name",
            verb: "list",
            method: Method::GET,
            path: PATH,
            input: &[],
            output: Output::List(ENTRY),
        }]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let records = list(&self.providers, call.origins)
            .into_iter()
            .map(|entry| {
                let mut fields = Map::new();
                fields.insert(NAME.name.to_owned(), Value::String(entry.name));
                fields.insert(
                    ADDRESS.name.to_owned(),
                    Value::String(entry.address.to_string()),
                );
                fields.insert(PORT.name.to_owned(), Value::from(entry.port));
                fields.insert(
                    HOST.name.to_owned(),
                    Value::String(entry.host.name().to_owned()),
                );
                Record {
                    fields,
                    version: None,
                }
            })
            .collect();
        Ok(Reply::List(records))
    }
}

/// Lists the name in each running listener's origin, in [`Host::ALL`] order, and then each name
/// the providers give for a running host, in provider order. A name that appears twice is listed
/// once, with its first host. `localhost`, IP addresses, and names that aren't valid DNS names are
/// left out. Each name has the port in its listener's origin.
fn list(providers: &[Arc<dyn Provider>], origins: &Origins) -> Vec<HostName> {
    let in_origins = Host::ALL.iter().filter_map(|&host| {
        let name = origin_host(origins.get(host)?)?;
        Some((host, name.to_owned()))
    });
    let from_providers = providers
        .iter()
        .flat_map(|provider| provider.host_names(origins))
        .filter(|(host, _)| origins.get(*host).is_some());
    let mut listed: Vec<HostName> = Vec::new();
    for (host, name) in in_origins.chain(from_providers) {
        let Some(address) = origins.address(host) else {
            continue;
        };
        let name = name.to_ascii_lowercase();
        let port = origins.get(host).and_then(origin_port);
        let Some(port) = port else {
            continue;
        };
        if name == "localhost"
            || !is_host_name(&name)
            || listed.iter().any(|entry| entry.name == name)
        {
            continue;
        }
        listed.push(HostName {
            name,
            address,
            port,
            host,
        });
    }
    listed
}

/// The host in `origin`, such as `graph.microsoft.com` in `https://graph.microsoft.com:443/`, or
/// `None` for an IPv6 address, which is written in brackets.
fn origin_host(origin: &str) -> Option<&str> {
    let rest = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.starts_with('[') {
        return None;
    }
    Some(
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _port)| host),
    )
}

/// The port in `origin`, or its scheme's default port when it names none, as an origin leaves
/// out: 443 for `https` and 80 for `http`. `None` for port 0, a port that isn't a number from 1 to
/// 65535, or another scheme.
fn origin_port(origin: &str) -> Option<u16> {
    let (scheme, rest) = origin.split_once("://")?;
    let authority = rest.split('/').next().unwrap_or_default();
    let port = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']')?.1.strip_prefix(':'),
        None => authority.rsplit_once(':').map(|(_host, port)| port),
    };
    match (port, scheme) {
        (Some(port), _) => port.parse().ok().filter(|&port| port != 0),
        (None, "https") => Some(443),
        (None, "http") => Some(80),
        (None, _) => None,
    }
}

/// Whether `name` is a DNS host name a hosts file can map: letters, digits, and hyphens in labels
/// of 1 to 63 characters that don't start or end with a hyphen, separated by single dots, no more
/// than 253 characters in all, with no dot at the end, and not an IP address.
pub(crate) fn is_host_name(name: &str) -> bool {
    name.len() <= 253
        && name.parse::<IpAddr>().is_err()
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;

    /// A provider that gives the listed names.
    struct Gives(Vec<(Host, &'static str)>);

    impl Provider for Gives {
        fn routes(&self) -> Vec<Route> {
            Vec::new()
        }

        fn handle(&self, _: &Call<'_>) -> Response {
            Response::default()
        }

        fn host_names(&self, _: &Origins) -> Vec<(Host, String)> {
            self.0
                .iter()
                .map(|(host, name)| (*host, (*name).to_owned()))
                .collect()
        }
    }

    fn origins() -> Origins {
        Origins::new(vec![
            (Host::Portal, "http://127.0.0.1:7400/".to_owned()),
            (
                Host::Authority,
                "https://login.microsoftonline.com:18443/".to_owned(),
            ),
            (Host::Graph, "https://graph.microsoft.com/".to_owned()),
            (Host::KeyVault, "https://localhost:18444/".to_owned()),
        ])
        .with_addresses(vec![
            (Host::Portal, IpAddr::V4(Ipv4Addr::LOCALHOST)),
            (Host::Authority, IpAddr::V4(Ipv4Addr::LOCALHOST)),
            (Host::Graph, IpAddr::V6(Ipv6Addr::LOCALHOST)),
            (Host::KeyVault, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2))),
        ])
    }

    fn names(listed: &[HostName]) -> Vec<(&str, Host)> {
        listed
            .iter()
            .map(|entry| (entry.name.as_str(), entry.host))
            .collect()
    }

    #[test]
    fn names_in_origins_are_listed_in_listener_order() {
        let listed = list(&[], &origins());
        assert_eq!(
            names(&listed),
            [
                ("login.microsoftonline.com", Host::Authority),
                ("graph.microsoft.com", Host::Graph),
            ]
        );
        assert_eq!(
            listed.iter().map(|entry| entry.address).collect::<Vec<_>>(),
            [
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST)
            ],
            "each name maps to the address its own listener is reached at"
        );
    }

    #[test]
    fn a_host_with_no_address_is_left_out() {
        let origins = Origins::new(vec![(
            Host::Graph,
            "https://graph.microsoft.com/".to_owned(),
        )]);
        let providers: Vec<Arc<dyn Provider>> =
            vec![Arc::new(Gives(vec![(Host::Graph, "graph.example.test")]))];
        assert_eq!(list(&providers, &origins), []);
    }

    #[test]
    fn provider_names_follow_once_each_and_only_when_valid() {
        let long_label = Box::leak(format!("{}.test", "a".repeat(64)).into_boxed_str());
        let long_name = Box::leak(format!("{}test", "abcdefghi.".repeat(25)).into_boxed_str());
        let providers: Vec<Arc<dyn Provider>> = vec![
            Arc::new(Gives(vec![
                (Host::KeyVault, "Contoso.Vault.Azure.Net"),
                (Host::KeyVault, "contoso.vault.azure.net"),
                (Host::Graph, "graph.microsoft.com"),
                (Host::KeyVault, "fabrikam.vault.localhost"),
            ])),
            Arc::new(Gives(vec![
                (Host::ResourceManager, "management.example.test"),
                (Host::KeyVault, "localhost"),
                (Host::KeyVault, "LocalHost"),
                (Host::KeyVault, "127.0.0.2"),
                (Host::KeyVault, "two words.test"),
                (Host::KeyVault, "line\nbreak.test"),
                (Host::KeyVault, "-hyphen.test"),
                (Host::KeyVault, "hyphen-.test"),
                (Host::KeyVault, "empty..label"),
                (Host::KeyVault, "trailing.dot."),
                (Host::KeyVault, "under_score.test"),
                (Host::KeyVault, ""),
                (Host::KeyVault, long_label),
                (Host::KeyVault, long_name),
                (Host::KeyVault, "last.example.test"),
            ])),
        ];
        let listed = list(&providers, &origins());
        assert_eq!(
            names(&listed),
            [
                ("login.microsoftonline.com", Host::Authority),
                ("graph.microsoft.com", Host::Graph),
                ("contoso.vault.azure.net", Host::KeyVault),
                ("fabrikam.vault.localhost", Host::KeyVault),
                ("last.example.test", Host::KeyVault),
            ],
            "the Resource Manager listener isn't running, so its name isn't listed"
        );
    }

    #[test]
    fn the_port_is_the_origins_or_its_schemes_default() {
        assert_eq!(origin_port("https://graph.microsoft.com/"), Some(443));
        assert_eq!(origin_port("http://127.0.0.1/"), Some(80));
        assert_eq!(
            origin_port("https://login.microsoftonline.com:18443/"),
            Some(18443)
        );
        assert_eq!(origin_port("http://127.0.0.1:7400"), Some(7400));
        assert_eq!(origin_port("https://[::1]:8443/"), Some(8443));
        assert_eq!(origin_port("https://localhost:0/"), None);
        assert_eq!(origin_port("https://localhost:99999/"), None);
        assert_eq!(origin_port("ftp://localhost/"), None);
    }

    #[test]
    fn the_operation_lists_each_name_with_its_address_and_listener() {
        let names = HostNames::new(vec![Arc::new(Gives(vec![(
            Host::KeyVault,
            "contoso.vault.azure.net",
        )]))]);
        let origins = origins();
        let reply = names
            .manage(&Manage {
                operation: LIST,
                input: &Map::new(),
                if_match: None,
                origins: &origins,
            })
            .expect("the list succeeds");
        let Reply::List(records) = reply else {
            panic!("a list: {reply:?}");
        };
        let fields: Vec<Value> = records
            .into_iter()
            .map(|record| {
                assert_eq!(record.version, None);
                Value::Object(record.fields)
            })
            .collect();
        assert_eq!(
            fields,
            [
                serde_json::json!({ "name": "login.microsoftonline.com", "address": "127.0.0.1", "port": 18443, "host": "authority" }),
                serde_json::json!({ "name": "graph.microsoft.com", "address": "::1", "port": 443, "host": "graph" }),
                serde_json::json!({ "name": "contoso.vault.azure.net", "address": "127.0.0.2", "port": 18444, "host": "keyVault" }),
            ]
        );
    }
}
