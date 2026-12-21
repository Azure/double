//! `azure-double status`: whether this machine is ready for the addressing of the running
//! instance. It checks that an instance answers, that the system trust store holds the
//! installation root when the instance serves HTTPS, and that each name the instance serves,
//! other than `localhost` and IP addresses, resolves to loopback, and so does a sample name under
//! the vault names. Each gap names what closes it on this system: one command, or for a vault
//! name under the default, the resolver setting on Linux and a hosts-file line on Windows and
//! macOS. It changes nothing: Azure Double never edits the hosts file or the resolver
//! configuration.

use std::io::{self, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::path::Path;
use std::process::ExitCode;

use azure_double_keyvault::vault_host;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::{Host, origin_parts};
use serde_json::{Value, json};

use super::super::certificate::{
    NO_STATE_DIRECTORY, RootTrust, SYSTEM_BUNDLE, installed_root, state_directory, system_trust,
};
use super::super::management::DEFAULT_PORTAL;
use super::super::management::client::Portal;
use super::{NoStatus, Platform, Request, cloud_profile, instance_status};
use crate::environment::Environment;

/// The label `status` puts in place of a wildcard's `*` to look up a sample name under it, such
/// as `azure-double-status.vault.azure-double.localhost` for `*.vault.azure-double.localhost`.
const WILDCARD_LABEL: &str = "azure-double-status";

/// The placeholder for a vault's name in the hosts-file line `status` prints.
const VAULT_NAME: &str = "<vault-name>";

const START: &str = "azure-double start";
const LOCALHOST: &str = "azure-double start --addressing localhost";

/// The `/etc/nsswitch.conf` line under which glibc resolves every name under `localhost` to
/// loopback, as RFC 6761 reserves them.
const RESOLVER_SETTING: &str = "hosts: files myhostname";
const RESOLVER_FILE: &str = "/etc/nsswitch.conf";
const VAULTS_DOCS: &str =
    "https://github.com/Azure/double/blob/main/docs/services/key-vault/vaults.md";

/// The command that puts the installation root in the trust store `platform`'s clients use: on
/// Linux, `certificate trust`; on Windows, the current user's root store, which asks once for
/// consent; and on macOS, the login keychain, with per-user trust settings, which ask for
/// authentication.
fn trust_command(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => "azure-double certificate trust",
        Platform::Windows => {
            r"azure-double certificate export --out azure-double-root.cer; Import-Certificate -FilePath azure-double-root.cer -CertStoreLocation Cert:\CurrentUser\Root"
        }
        Platform::MacOs => {
            "azure-double certificate export --out azure-double-root.pem && security \
             add-trusted-cert -r trustRoot -k ~/Library/Keychains/login.keychain-db \
             azure-double-root.pem"
        }
    }
}

/// The hosts file of `platform`, which a line maps a name to an address in.
fn hosts_file(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => r"%SystemRoot%\System32\drivers\etc\hosts",
        Platform::Linux | Platform::MacOs => "/etc/hosts",
    }
}

/// What closes a gap.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Remedy {
    /// This command.
    Run(&'static str),
    /// [`RESOLVER_SETTING`], which only the machine's owner can set. It's Linux-only.
    Resolver,
    /// A hosts-file line for each vault name, on Windows and macOS, which have no resolver
    /// setting that resolves every name under `localhost` to loopback.
    HostsLine { line: String, file: &'static str },
    /// Removing what maps `name` to an address other than loopback, such as a line in `file`.
    Unmap { name: String, file: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ready,
    Gap,
    /// The check couldn't be made, so the machine isn't known to be ready.
    Unknown,
    /// Nothing needs checking, as root trust for an instance that serves only HTTP.
    NotNeeded,
}

impl State {
    const fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Gap => "gap",
            Self::Unknown => "unknown",
            Self::NotNeeded => "not needed",
        }
    }

    /// Whether this state leaves the machine ready.
    const fn passes(self) -> bool {
        matches!(self, Self::Ready | Self::NotNeeded)
    }
}

/// One readiness check: what it checked, what it found, and what closes a gap.
#[derive(Debug)]
struct Check {
    name: String,
    state: State,
    detail: String,
    remedy: Option<Remedy>,
    /// The name looked up, when it differs from `name`, as for a wildcard.
    lookup: Option<String>,
    /// The addresses a name check found.
    addresses: Option<Vec<String>>,
}

impl Check {
    fn new(name: &str, state: State, detail: String, remedy: Option<Remedy>) -> Self {
        Self {
            name: name.to_owned(),
            state,
            detail,
            remedy,
            lookup: None,
            addresses: None,
        }
    }

    fn ready(name: &str, detail: String) -> Self {
        Self::new(name, State::Ready, detail, None)
    }

    fn gap(name: &str, detail: String, remedy: Remedy) -> Self {
        Self::new(name, State::Gap, detail, Some(remedy))
    }

    fn to_json(&self) -> Value {
        let mut check = json!({
            "name": self.name,
            "state": self.state.name(),
            "detail": self.detail,
        });
        match &self.remedy {
            Some(Remedy::Run(command)) => check["command"] = json!(command),
            Some(Remedy::Resolver) => {
                check["setting"] = json!(RESOLVER_SETTING);
                check["file"] = json!(RESOLVER_FILE);
                check["docs"] = json!(VAULTS_DOCS);
            }
            Some(Remedy::HostsLine { line, file }) => {
                check["hostsLine"] = json!(line);
                check["file"] = json!(file);
                check["docs"] = json!(VAULTS_DOCS);
            }
            Some(Remedy::Unmap { name, file }) => {
                check["remove"] = json!(name);
                check["file"] = json!(file);
            }
            None => {}
        }
        if let Some(lookup) = &self.lookup {
            check["lookup"] = json!(lookup);
        }
        if let Some(addresses) = &self.addresses {
            check["addresses"] = json!(addresses);
        }
        check
    }
}

pub(super) fn run(
    request: &Request,
    environment: &Environment,
    platform: Platform,
) -> io::Result<ExitCode> {
    let url = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (instance, addressing, endpoints, cloud) = instance(url);
    let answered = addressing.is_some();
    let mut checks = vec![instance];
    checks.push(if answered && !serves_https(&endpoints) {
        Check::new(
            "root trust",
            State::NotNeeded,
            "Every endpoint the instance serves is http://, so no client needs to trust the \
             installation root."
                .to_owned(),
            None,
        )
    } else {
        root_trust(environment, platform)
    });
    let named = addressing == Some("named");
    let fix = Remedy::Run(if named { LOCALHOST } else { START });
    let vaults = cloud
        .as_ref()
        .map(|cloud| (vault_host(cloud, "*"), vault_host(cloud, WILDCARD_LABEL)));
    checks.extend(
        served_names(&endpoints, vaults.as_ref())
            .into_iter()
            .map(|(name, lookup)| {
                // Under the default, vault names stay under `vault.azure-double.localhost`
                // whatever the listeners' addresses, so no Azure Double command closes the gap.
                let vault = vaults.as_ref().is_some_and(|(vaults, _)| *vaults == name);
                let (missing, elsewhere) = match (&cloud, vault && !named) {
                    (Some(cloud), true) => (
                        vault_remedy(platform, cloud),
                        Remedy::Unmap {
                            name: lookup.clone(),
                            file: hosts_file(platform),
                        },
                    ),
                    _ => (fix.clone(), fix.clone()),
                };
                let mut check = resolution(&name, &lookup, missing, elsewhere);
                check.lookup = (lookup != name).then_some(lookup);
                check
            }),
    );
    let ready = checks.iter().all(|check| check.state.passes());
    let mut stdout = io::stdout().lock();
    if request.json {
        let report = json!({
            "portal": url,
            "addressing": addressing,
            "ready": ready,
            "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        });
        serde_json::to_writer_pretty(&mut stdout, &report)?;
        writeln!(stdout)?;
    } else {
        stdout.write_all(to_text(&checks).as_bytes())?;
    }
    Ok(if ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Whether any of `endpoints`, the running hosts' origins from `/api/status`, is `https`.
fn serves_https(endpoints: &Value) -> bool {
    endpoints.as_object().is_some_and(|endpoints| {
        endpoints
            .values()
            .filter_map(Value::as_str)
            .any(|origin| origin_parts(origin).0 == "https")
    })
}

/// What closes a gap for the vault names under the default on `platform`: the resolver setting on
/// Linux, or a hosts-file line for each vault on Windows and macOS.
fn vault_remedy(platform: Platform, cloud: &CloudProfile) -> Remedy {
    match platform {
        Platform::Linux => Remedy::Resolver,
        Platform::Windows | Platform::MacOs => Remedy::HostsLine {
            line: format!("127.0.0.1 {}", vault_host(cloud, VAULT_NAME)),
            file: hosts_file(platform),
        },
    }
}

/// The instance check for the portal at `url`, with the addressing, endpoints and cloud profile
/// the instance reports when it answers.
fn instance(url: &str) -> (Check, Option<&'static str>, Value, Option<CloudProfile>) {
    match Portal::parse(url).map(|portal| instance_status(&portal)) {
        Some(Ok(status)) => {
            let named = status["addressing"] == "named";
            let check = Check::ready(
                "instance",
                format!(
                    "Azure Double answers at {url} and serves {}.",
                    if named {
                        "Azure Double's own cloud"
                    } else {
                        "the default"
                    }
                ),
            );
            let addressing = if named { "named" } else { "localhost" };
            (
                check,
                Some(addressing),
                status["endpoints"].clone(),
                cloud_profile(&status),
            )
        }
        failure => {
            let why = match failure {
                Some(Err(NoStatus::Unreachable(error))) => {
                    format!("No Azure Double instance answers at {url} ({error}).")
                }
                Some(Err(NoStatus::NoAnswer(error))) => format!(
                    "Something at {url} accepted the connection but didn't answer as Azure \
                     Double does ({error})."
                ),
                Some(Err(NoStatus::NotAzureDouble(code))) => {
                    format!("{url} didn't answer as Azure Double's portal does (status {code}).")
                }
                Some(Ok(_)) | None => format!("{url} isn't a loopback http:// address."),
            };
            let check = Check::gap(
                "instance",
                format!(
                    "{why} Start one, or pass --portal with the portal address \
                     'azure-double start' prints."
                ),
                Remedy::Run(START),
            );
            (check, None, Value::Null, None)
        }
    }
}

/// The text report: each check with what closes it, then a summary line.
fn to_text(checks: &[Check]) -> String {
    let mut lines = Vec::new();
    for check in checks {
        lines.push(format!(
            "{:<10}  {}: {}",
            check.state.name(),
            check.name,
            check.detail
        ));
        let remedy = match &check.remedy {
            Some(Remedy::Run(command)) => vec![format!("Run: {command}")],
            Some(Remedy::Resolver) => vec![
                format!("Set: {RESOLVER_SETTING} in {RESOLVER_FILE}"),
                format!("See: {VAULTS_DOCS}"),
            ],
            Some(Remedy::HostsLine { line, file }) => vec![
                format!(
                    "Add: {line} to {file}, one line for each vault, as the resolver setting \
                     that covers every vault name is Linux-only"
                ),
                format!("See: {VAULTS_DOCS}"),
            ],
            Some(Remedy::Unmap { name, file }) => vec![format!(
                "Remove: what maps {name} to another address, such as a line in {file}"
            )],
            None => Vec::new(),
        };
        lines.extend(remedy.into_iter().map(|line| format!("            {line}")));
    }
    lines.push(summary(checks));
    lines.push(String::new());
    lines.join("\n")
}
/// The last line of the text report, such as `1 gap, 1 check unknown.`. A check that couldn't
/// be made isn't a gap, so it's counted on its own.
fn summary(checks: &[Check]) -> String {
    let count = |state| checks.iter().filter(|check| check.state == state).count();
    let gaps = match count(State::Gap) {
        0 => None,
        1 => Some("1 gap".to_owned()),
        gaps => Some(format!("{gaps} gaps")),
    };
    let unknown = match count(State::Unknown) {
        0 => None,
        1 => Some("1 check unknown".to_owned()),
        unknown => Some(format!("{unknown} checks unknown")),
    };
    match (gaps, unknown) {
        (None, None) => "No gaps: this machine is ready.".to_owned(),
        (Some(only), None) | (None, Some(only)) => format!("{only}."),
        (Some(gaps), Some(unknown)) => format!("{gaps}, {unknown}."),
    }
}

/// Whether the system trust store holds the installation root. On Linux it reads the Azure
/// Linux 4 system bundle; Windows and macOS trust stores aren't read, so there it checks only
/// that a root exists.
fn root_trust(environment: &Environment, platform: Platform) -> Check {
    let Some(state) = state_directory(environment) else {
        return trust_check(platform, RootTrust::Unknown(NO_STATE_DIRECTORY.to_owned()));
    };
    let trust = match platform {
        Platform::Linux => system_trust(&state, Path::new(SYSTEM_BUNDLE)),
        Platform::Windows | Platform::MacOs => installed_root(&state),
    };
    trust_check(platform, trust)
}

/// The root trust check for `trust`, with the command that closes a gap on `platform`.
fn trust_check(platform: Platform, trust: RootTrust) -> Check {
    let name = "root trust";
    let command = trust_command(platform);
    match trust {
        RootTrust::Trusted(fingerprint) => Check::ready(
            name,
            format!("The system trust store holds the installation root {fingerprint}."),
        ),
        RootTrust::Untrusted(Some(fingerprint)) => Check::gap(
            name,
            format!(
                "The system trust store doesn't hold the installation root {fingerprint}, so \
                 clients that use it refuse Azure Double's HTTPS certificates."
            ),
            Remedy::Run(command),
        ),
        RootTrust::Untrusted(None) => Check::gap(
            name,
            if platform == Platform::Linux {
                "This installation has no root, so no trust store holds it. Trust creates it."
            } else {
                "This installation has no root, so no trust store holds it. Export creates it, \
                 and the next command trusts it for this user."
            }
            .to_owned(),
            Remedy::Run(command),
        ),
        RootTrust::Unchecked(fingerprint) => Check::new(
            name,
            State::Unknown,
            format!(
                "Azure Double doesn't read this system's trust store, so it can't tell whether \
                 it holds the installation root {fingerprint}. If clients refuse Azure Double's \
                 HTTPS certificates, trust it for this user."
            ),
            Some(Remedy::Run(command)),
        ),
        RootTrust::Unknown(why) => Check::new(name, State::Unknown, why, None),
    }
}

/// Each name in `endpoints`, the running hosts' origins from `/api/status`, that a client must
/// resolve, with the name to look up for it, in the order `start` lists the hosts. `localhost`
/// and IP addresses need no lookup. When Key Vault runs, `vaults`, the vault names and the sample
/// name looked up for them, follows its origin's name. Another wildcard is looked up with
/// [`WILDCARD_LABEL`] in place of its `*`.
fn served_names(endpoints: &Value, vaults: Option<&(String, String)>) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, lookup: String| {
        if !names.iter().any(|(served, _)| served == name) {
            names.push((name.to_owned(), lookup));
        }
    };
    for host in Host::ALL {
        let Some(origin) = endpoints[host.name()].as_str() else {
            continue;
        };
        let (_, name, _) = origin_parts(origin);
        let address = name.starts_with('[') || name.parse::<IpAddr>().is_ok();
        if !(name.eq_ignore_ascii_case("localhost") || address) {
            let lookup = name.strip_prefix("*.").map_or_else(
                || name.to_owned(),
                |rest| format!("{WILDCARD_LABEL}.{rest}"),
            );
            if vaults.is_none_or(|(vaults, _)| vaults.as_str() != name) {
                add(name, lookup);
            }
        }
        if let (Host::KeyVault, Some((vaults, sample))) = (host, vaults) {
            add(vaults, sample.clone());
        }
    }
    names
}

/// Whether `lookup`, the name looked up for `name`, resolves only to loopback addresses here.
/// `missing` closes the gap when it doesn't resolve, and `elsewhere` when it resolves to another
/// address.
fn resolution(name: &str, lookup: &str, missing: Remedy, elsewhere: Remedy) -> Check {
    let addresses: Vec<IpAddr> = (lookup, 0)
        .to_socket_addrs()
        .map(|found| found.map(|address| address.ip()).collect())
        .unwrap_or_default();
    let mut check = resolved(name, lookup, &addresses, missing, elsewhere);
    check.addresses = Some(addresses.iter().map(ToString::to_string).collect());
    check
}

/// The check for `name`, looked up as `lookup`, which resolves to `addresses`.
fn resolved(
    name: &str,
    lookup: &str,
    addresses: &[IpAddr],
    missing: Remedy,
    elsewhere: Remedy,
) -> Check {
    let listed = addresses
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let looked_up = if lookup == name {
        String::new()
    } else {
        format!(", looked up as the sample name {lookup},")
    };
    if addresses.is_empty() {
        Check::gap(
            name,
            format!(
                "{name}{looked_up} doesn't resolve on this machine, so clients here can't reach \
                 it."
            ),
            missing,
        )
    } else if addresses.iter().all(IpAddr::is_loopback) {
        Check::ready(name, format!("{name}{looked_up} resolves to {listed}."))
    } else {
        Check::gap(
            name,
            format!("{name}{looked_up} resolves to {listed}, not only to loopback."),
            elsewhere,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_other_than_localhost_and_addresses_are_looked_up() {
        let endpoints = json!({
            "portal": "http://127.0.0.1:7400/",
            "resourceManager": "https://management.team.localhost:7401/",
            "authority": "https://localhost:7402/",
            "graph": "http://[::1]:7403/",
            "keyVault": "https://*.vault.team.localhost:7404/",
            "devOps": "https://management.team.localhost:7405/",
        });
        let team = CloudProfile::azure_double("team.localhost").expect("a valid suffix");
        let vaults = (vault_host(&team, "*"), vault_host(&team, WILDCARD_LABEL));
        let named = [
            (
                "management.team.localhost".to_owned(),
                "management.team.localhost".to_owned(),
            ),
            (
                "*.vault.team.localhost".to_owned(),
                "azure-double-status.vault.team.localhost".to_owned(),
            ),
        ];
        assert_eq!(served_names(&endpoints, Some(&vaults)), named);
        assert_eq!(
            served_names(&endpoints, None),
            named,
            "the wildcard Key Vault origin gives the same name as the vault names"
        );
        assert_eq!(served_names(&Value::Null, Some(&vaults)), Vec::new());

        let public = CloudProfile::public();
        let vaults = (
            vault_host(&public, "*"),
            vault_host(&public, WILDCARD_LABEL),
        );
        let default = json!({
            "resourceManager": "https://localhost:7401/",
            "keyVault": "https://localhost:7404/",
        });
        assert_eq!(
            served_names(&default, Some(&vaults)),
            [(
                "*.vault.azure-double.localhost".to_owned(),
                "azure-double-status.vault.azure-double.localhost".to_owned(),
            )],
            "under the default, vault names are under vault.azure-double.localhost"
        );
    }

    #[test]
    fn a_check_that_could_not_be_made_is_counted_apart_from_gaps() {
        let ready = Check::ready("instance", String::new());
        let gap = || Check::gap("root trust", String::new(), Remedy::Run(START));
        let not_made = || Check::new("root trust", State::Unknown, String::new(), None);
        let not_needed = Check::new("root trust", State::NotNeeded, String::new(), None);
        assert_eq!(
            summary(&[Check::ready("instance", String::new()), not_needed]),
            "No gaps: this machine is ready."
        );
        assert_eq!(summary(&[gap()]), "1 gap.");
        assert_eq!(summary(&[not_made()]), "1 check unknown.");
        assert_eq!(
            summary(&[ready, gap(), gap(), not_made()]),
            "2 gaps, 1 check unknown."
        );
        assert_eq!(summary(&[not_made(), not_made()]), "2 checks unknown.");
    }

    #[test]
    fn https_needs_root_trust_and_http_alone_does_not() {
        assert!(serves_https(&json!({
            "portal": "http://127.0.0.1:7400/",
            "keyVault": "https://localhost:7404/",
        })));
        assert!(!serves_https(&json!({
            "portal": "http://127.0.0.1:7400/",
            "resourceManager": "http://localhost:7401/",
        })));
        assert!(!serves_https(&Value::Null));
    }

    #[test]
    fn each_platform_names_a_root_trust_command_that_works_there() {
        let fingerprint = "AB:CD".to_owned();
        let no_root = |platform| trust_check(platform, RootTrust::Untrusted(None));
        let linux = no_root(Platform::Linux);
        assert_eq!(linux.state, State::Gap);
        assert_eq!(
            linux.remedy,
            Some(Remedy::Run("azure-double certificate trust"))
        );

        let windows = no_root(Platform::Windows);
        assert_eq!(windows.state, State::Gap);
        assert_eq!(
            to_text(&[windows]),
            "gap         root trust: This installation has no root, so no trust store holds \
             it. Export creates it, and the next command trusts it for this user.\n            \
             Run: azure-double certificate export --out azure-double-root.cer; \
             Import-Certificate -FilePath azure-double-root.cer -CertStoreLocation \
             Cert:\\CurrentUser\\Root\n1 gap.\n"
        );

        let mac = no_root(Platform::MacOs);
        assert_eq!(mac.state, State::Gap);
        assert_eq!(
            mac.to_json()["command"],
            "azure-double certificate export --out azure-double-root.pem && security \
             add-trusted-cert -r trustRoot -k ~/Library/Keychains/login.keychain-db \
             azure-double-root.pem"
        );

        let unread = trust_check(Platform::Windows, RootTrust::Unchecked(fingerprint));
        assert_eq!(
            unread.state,
            State::Unknown,
            "a trust store Azure Double doesn't read isn't a gap"
        );
        assert!(
            to_text(&[unread]).contains("Import-Certificate"),
            "it still names the command that trusts the root"
        );

        let unreadable = trust_check(Platform::Linux, RootTrust::Unknown("no bundle".to_owned()));
        assert_eq!(unreadable.state, State::Unknown);
        assert_eq!(unreadable.remedy, None);
    }

    #[test]
    fn vault_names_under_the_default_get_a_hosts_line_where_there_is_no_resolver_setting() {
        let public = CloudProfile::public();
        assert_eq!(vault_remedy(Platform::Linux, &public), Remedy::Resolver);
        let windows = vault_remedy(Platform::Windows, &public);
        let check = Check::gap(
            "*.vault.azure-double.localhost",
            "doesn't resolve".to_owned(),
            windows,
        );
        assert_eq!(
            check.to_json()["hostsLine"],
            "127.0.0.1 <vault-name>.vault.azure-double.localhost"
        );
        assert_eq!(
            check.to_json()["file"],
            r"%SystemRoot%\System32\drivers\etc\hosts"
        );
        let text = to_text(&[check]);
        assert!(
            text.contains(
                "            Add: 127.0.0.1 <vault-name>.vault.azure-double.localhost to \
                 %SystemRoot%\\System32\\drivers\\etc\\hosts, one line for each vault"
            ),
            "{text}"
        );
        assert!(!text.contains(RESOLVER_FILE), "{text}");
        assert_eq!(
            vault_remedy(Platform::MacOs, &public),
            Remedy::HostsLine {
                line: "127.0.0.1 <vault-name>.vault.azure-double.localhost".to_owned(),
                file: "/etc/hosts",
            }
        );
    }

    #[test]
    fn a_name_that_resolves_elsewhere_names_what_to_remove() {
        let name = "*.vault.azure-double.localhost";
        let lookup = "azure-double-status.vault.azure-double.localhost";
        let unmap = Remedy::Unmap {
            name: lookup.to_owned(),
            file: "/etc/hosts",
        };
        let elsewhere: [IpAddr; 2] = [[127, 0, 0, 1].into(), [10, 0, 0, 1].into()];
        let check = resolved(name, lookup, &elsewhere, Remedy::Resolver, unmap.clone());
        assert_eq!(check.state, State::Gap);
        assert_eq!(check.remedy, Some(unmap));
        assert!(
            check
                .detail
                .contains("127.0.0.1, 10.0.0.1, not only to loopback"),
            "{}",
            check.detail
        );
        let loopback: [IpAddr; 1] = [[127, 0, 0, 1].into()];
        let ready = resolved(name, lookup, &loopback, Remedy::Resolver, Remedy::Resolver);
        assert_eq!(ready.state, State::Ready);
        let missing = resolved(name, lookup, &[], Remedy::Resolver, Remedy::Run(START));
        assert_eq!(missing.remedy, Some(Remedy::Resolver));
    }
}
