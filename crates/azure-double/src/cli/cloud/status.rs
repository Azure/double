//! `azure-double cloud status`: whether this machine is ready for the addressing of the running
//! instance. It checks that an instance answers, that the system trust store holds the
//! installation root, and that each name the instance serves, other than `localhost` and IP
//! addresses, resolves to loopback. Each gap names the one command that closes it. It changes
//! nothing: Azure Double never edits the hosts file or the resolver configuration, so a name
//! that doesn't resolve is closed by serving `localhost` instead.

use std::ffi::OsString;
use std::io::{self, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::process::ExitCode;

use azure_double_provider::{Host, usage_error};
use serde_json::{Value, json};

use super::super::certificate::{NO_STATE_DIRECTORY, RootTrust, state_directory, system_trust};
use super::super::management::DEFAULT_PORTAL;
use super::super::management::client::Portal;
use super::{HELP, HELP_COMMAND, NoStatus, instance_status};
use crate::environment::Environment;

/// The label `status` puts in place of a wildcard origin's `*` to look up a name under it, such
/// as `azure-double-status.vault.azure-double.localhost` for `*.vault.azure-double.localhost`.
const WILDCARD_LABEL: &str = "azure-double-status";

const START: &str = "azure-double start";
const TRUST: &str = "azure-double certificate trust";
const LOCALHOST: &str = "azure-double start --addressing localhost";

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

/// One readiness check: what it checked, what it found, and the command that closes a gap.
struct Check {
    name: String,
    state: State,
    detail: String,
    command: Option<&'static str>,
    /// The name looked up, when it differs from `name`, as for a wildcard.
    lookup: Option<String>,
}

impl Check {
    fn ready(name: &str, detail: String) -> Self {
        Self {
            name: name.to_owned(),
            state: State::Ready,
            detail,
            command: None,
            lookup: None,
        }
    }

    fn gap(name: &str, detail: String, command: &'static str) -> Self {
        Self {
            name: name.to_owned(),
            state: State::Gap,
            detail,
            command: Some(command),
            lookup: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut check = json!({
            "name": self.name,
            "state": self.state.name(),
            "detail": self.detail,
        });
        if let Some(command) = self.command {
            check["command"] = json!(command);
        }
        if let Some(lookup) = &self.lookup {
            check["lookup"] = json!(lookup);
        }
        check
    }
}

pub(super) fn run(
    mut args: impl Iterator<Item = OsString>,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let mut portal = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        if arg == "--help" {
            io::stdout().lock().write_all(HELP.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        let value = (arg == "--portal" && portal.is_none() || arg == "--output" && !json)
            .then(|| args.next())
            .flatten();
        match (arg.to_str(), value) {
            (Some("--portal"), Some(url)) => match url.to_str().and_then(Portal::parse) {
                Some(_) => portal = url.into_string().ok(),
                None => {
                    return usage_error(
                        "--portal must be a loopback http:// address, such as \
                         http://127.0.0.1:7400/, not",
                        &url,
                        HELP_COMMAND,
                    );
                }
            },
            (Some("--output"), Some(format)) if format == "json" => json = true,
            (Some("--output"), Some(format)) => {
                return usage_error("Unknown output format", &format, HELP_COMMAND);
            }
            (Some("--portal" | "--output"), None) => {
                return usage_error("Missing a value for", &arg, HELP_COMMAND);
            }
            _ => return usage_error("Unexpected argument", &arg, HELP_COMMAND),
        }
    }
    let url = portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (instance, addressing, endpoints) = instance(url);
    let mut checks = vec![instance, root_trust(environment)];
    let fix = if addressing == Some("named") {
        LOCALHOST
    } else {
        START
    };
    checks.extend(served_names(&endpoints).into_iter().map(|(name, lookup)| {
        let mut check = resolution(&name, &lookup, fix);
        check.lookup = (lookup != name).then_some(lookup);
        check
    }));
    let ready = checks.iter().all(|check| check.state == State::Ready);
    report(url, addressing, ready, &checks, json)?;
    Ok(if ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// The instance check for the portal at `url`, with the addressing and endpoints the instance
/// reports when it answers.
fn instance(url: &str) -> (Check, Option<&'static str>, Value) {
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
            (check, Some(addressing), status["endpoints"].clone())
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
                START,
            );
            (check, None, Value::Null)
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
            if let Some(command) = check.command {
                writeln!(stdout, "         Run: {command}")?;
            }
        }
        let gaps = checks
            .iter()
            .filter(|check| check.state != State::Ready)
            .count();
        match gaps {
            0 => writeln!(stdout, "No gaps: this machine is ready.")?,
            1 => writeln!(stdout, "1 gap.")?,
            gaps => writeln!(stdout, "{gaps} gaps.")?,
        }
    }
    Ok(())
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
            TRUST,
        ),
        RootTrust::Untrusted(None) => Check::gap(
            name,
            "This installation has no root, so no trust store holds it. Trust creates it."
                .to_owned(),
            TRUST,
        ),
        RootTrust::Unknown(why) => unknown(name, why),
    }
}

fn unknown(name: &str, detail: String) -> Check {
    Check {
        name: name.to_owned(),
        state: State::Unknown,
        detail,
        command: None,
        lookup: None,
    }
}

/// Each name in `endpoints`, the running hosts' origins from `/api/status`, that a client must
/// resolve, with the name to look up for it, in the order `start` lists the hosts. A wildcard
/// is looked up with [`WILDCARD_LABEL`] in place of its `*`. `localhost` and IP addresses need
/// no lookup.
fn served_names(endpoints: &Value) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = Vec::new();
    for host in Host::ALL {
        let Some(origin) = endpoints[host.name()].as_str() else {
            continue;
        };
        let Some(name) = origin_host(origin) else {
            continue;
        };
        if name.eq_ignore_ascii_case("localhost")
            || name.parse::<IpAddr>().is_ok()
            || names.iter().any(|(served, _)| *served == name)
        {
            continue;
        }
        let lookup = name.strip_prefix("*.").map_or_else(
            || name.to_owned(),
            |rest| format!("{WILDCARD_LABEL}.{rest}"),
        );
        names.push((name.to_owned(), lookup));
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
fn resolution(name: &str, lookup: &str, fix: &'static str) -> Check {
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
        format!(", looked up as {lookup},")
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
        assert_eq!(
            served_names(&endpoints),
            [
                (
                    "management.team.localhost".to_owned(),
                    "management.team.localhost".to_owned()
                ),
                (
                    "*.vault.team.localhost".to_owned(),
                    "azure-double-status.vault.team.localhost".to_owned()
                ),
            ]
        );
        assert_eq!(served_names(&Value::Null), Vec::new());
    }
}
