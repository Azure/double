//! `azure-double status`: whether this machine is ready for the addressing of the running
//! instance. It checks that an instance answers, that the system trust store holds the
//! installation root, and that each name the instance serves, other than `localhost` and IP
//! addresses, resolves to loopback, and so does a sample name under the vault names. Each gap
//! names the one command that closes it, or for a vault name under the default, the resolver
//! setting. It changes nothing: Azure Double never edits the hosts file or the resolver
//! configuration.

use std::io::{self, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::process::ExitCode;

use azure_double_keyvault::vault_host;
use azure_double_provider::Host;
use azure_double_provider::cloud::CloudProfile;
use serde_json::{Value, json};

use super::super::certificate::{NO_STATE_DIRECTORY, RootTrust, state_directory, system_trust};
use super::super::management::DEFAULT_PORTAL;
use super::super::management::client::Portal;
use super::{NoStatus, Request, cloud_profile, instance_status};
use crate::environment::Environment;

/// The label `status` puts in place of a wildcard's `*` to look up a sample name under it, such
/// as `azure-double-status.vault.azure-double.localhost` for `*.vault.azure-double.localhost`.
const WILDCARD_LABEL: &str = "azure-double-status";

const START: &str = "azure-double start";
const TRUST: &str = "azure-double certificate trust";
const LOCALHOST: &str = "azure-double start --addressing localhost";

/// The `/etc/nsswitch.conf` line under which glibc resolves every name under `localhost` to
/// loopback, as RFC 6761 reserves them.
const RESOLVER_SETTING: &str = "hosts: files myhostname";
const RESOLVER_FILE: &str = "/etc/nsswitch.conf";
const VAULTS_DOCS: &str =
    "https://github.com/Azure/double/blob/main/docs/services/key-vault/vaults.md";

/// What closes a gap.
#[derive(Clone, Copy)]
enum Remedy {
    /// This Azure Double command.
    Run(&'static str),
    /// [`RESOLVER_SETTING`], which only the machine's owner can set.
    Resolver,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Gap,
    /// The check couldn't be made, so the machine isn't known to be ready.
    Unknown,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Gap => "gap",
            Self::Unknown => "unknown",
        }
    }
}

/// One readiness check: what it checked, what it found, and what closes a gap.
struct Check {
    name: String,
    state: State,
    detail: String,
    remedy: Option<Remedy>,
    /// The name looked up, when it differs from `name`, as for a wildcard.
    lookup: Option<String>,
}

impl Check {
    fn ready(name: &str, detail: String) -> Self {
        Self {
            name: name.to_owned(),
            state: State::Ready,
            detail,
            remedy: None,
            lookup: None,
        }
    }

    fn gap(name: &str, detail: String, remedy: Remedy) -> Self {
        Self {
            name: name.to_owned(),
            state: State::Gap,
            detail,
            remedy: Some(remedy),
            lookup: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut check = json!({
            "name": self.name,
            "state": self.state.name(),
            "detail": self.detail,
        });
        match self.remedy {
            Some(Remedy::Run(command)) => check["command"] = json!(command),
            Some(Remedy::Resolver) => {
                check["setting"] = json!(RESOLVER_SETTING);
                check["file"] = json!(RESOLVER_FILE);
                check["docs"] = json!(VAULTS_DOCS);
            }
            None => {}
        }
        if let Some(lookup) = &self.lookup {
            check["lookup"] = json!(lookup);
        }
        check
    }
}

pub(super) fn run(request: &Request, environment: &Environment) -> io::Result<ExitCode> {
    let url = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (instance, addressing, endpoints, cloud) = instance(url);
    let mut checks = vec![instance, root_trust(environment)];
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
                // whatever the listeners' addresses, so only the resolver closes the gap.
                let vault = vaults.as_ref().is_some_and(|(vaults, _)| *vaults == name);
                let remedy = if vault && !named {
                    Remedy::Resolver
                } else {
                    fix
                };
                let mut check = resolution(&name, &lookup, remedy);
                check.lookup = (lookup != name).then_some(lookup);
                check
            }),
    );
    let ready = checks.iter().all(|check| check.state == State::Ready);
    report(url, addressing, ready, &checks, request.json)?;
    Ok(if ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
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

/// Prints the checks as text, or as one JSON document with `json`.
fn report(
    url: &str,
    addressing: Option<&str>,
    ready: bool,
    checks: &[Check],
    json: bool,
) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    if json {
        let report = json!({
            "portal": url,
            "addressing": addressing,
            "ready": ready,
            "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        });
        serde_json::to_writer_pretty(&mut stdout, &report)?;
        writeln!(stdout)?;
    } else {
        for check in checks {
            writeln!(
                stdout,
                "{:<7}  {}: {}",
                check.state.name(),
                check.name,
                check.detail
            )?;
            match check.remedy {
                Some(Remedy::Run(command)) => writeln!(stdout, "         Run: {command}")?,
                Some(Remedy::Resolver) => {
                    writeln!(
                        stdout,
                        "         Set: {RESOLVER_SETTING} in {RESOLVER_FILE}"
                    )?;
                    writeln!(stdout, "         See: {VAULTS_DOCS}")?;
                }
                None => {}
            }
        }
        writeln!(stdout, "{}", summary(checks))?;
    }
    Ok(())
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

/// Whether the system trust store holds the installation root.
fn root_trust(environment: &Environment) -> Check {
    let name = "root trust";
    let Some(state) = state_directory(environment) else {
        return unknown(name, NO_STATE_DIRECTORY.to_owned());
    };
    match system_trust(&state) {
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
            Remedy::Run(TRUST),
        ),
        RootTrust::Untrusted(None) => Check::gap(
            name,
            "This installation has no root, so no trust store holds it. Trust creates it."
                .to_owned(),
            Remedy::Run(TRUST),
        ),
        RootTrust::Unknown(why) => unknown(name, why),
    }
}

fn unknown(name: &str, detail: String) -> Check {
    Check {
        name: name.to_owned(),
        state: State::Unknown,
        detail,
        remedy: None,
        lookup: None,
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
        let Some(name) = origin_host(origin) else {
            continue;
        };
        if !(name.eq_ignore_ascii_case("localhost") || name.parse::<IpAddr>().is_ok()) {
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

/// The host of an origin such as `https://login.azure-double.localhost:7402/`, or `None` for
/// an IPv6 address in brackets.
fn origin_host(origin: &str) -> Option<&str> {
    let (_, rest) = origin.split_once("://")?;
    let authority = rest.split('/').next()?;
    if authority.starts_with('[') {
        return None;
    }
    Some(
        authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    )
}

/// Whether `lookup`, the name looked up for `name`, resolves only to loopback addresses here.
fn resolution(name: &str, lookup: &str, fix: Remedy) -> Check {
    let addresses: Vec<IpAddr> = (lookup, 0)
        .to_socket_addrs()
        .map(|found| found.map(|address| address.ip()).collect())
        .unwrap_or_default();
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
            fix,
        )
    } else if addresses.iter().all(IpAddr::is_loopback) {
        Check::ready(name, format!("{name}{looked_up} resolves to {listed}."))
    } else {
        Check::gap(
            name,
            format!("{name}{looked_up} resolves to {listed}, not only to loopback."),
            fix,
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
        let gap = || Check::gap("root trust", String::new(), Remedy::Run(TRUST));
        let not_made = || unknown("root trust", String::new());
        assert_eq!(
            summary(&[Check::ready("instance", String::new())]),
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
}
