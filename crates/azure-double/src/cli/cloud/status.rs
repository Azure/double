//! `azure-double status`: whether this machine is ready for the addressing of the running
//! instance. It checks that an Azure Double instance answers with a readiness report, that the
//! system trust store holds the installation root when the instance serves HTTPS, that each HTTPS
//! listener presents a certificate that chains to that root, and that each name the instance
//! serves, other than `localhost` and IP addresses, resolves only to loopback, and so do the vault
//! names. It never looks a name up, so no check sends a lookup off the machine: it reads the hosts
//! file, and on Linux the order in which `/etc/nsswitch.conf` asks sources for a host, under which
//! a source such as `myhostname` resolves every name under `localhost` to loopback, as RFC 6761
//! reserves them. Each gap names what closes it on this system: one command, or for a vault name
//! under the default, the resolver setting on Linux and a hosts-file line for each vault on
//! Windows and macOS. It changes nothing: Azure Double never edits the hosts file or the resolver
//! configuration.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use azure_double_keyvault::vault_host;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::{Host, origin_parts};
use azure_double_tls::{InstallationRoot, host_matches, verify_served_chain};
use serde_json::{Value, json};

use super::super::certificate::{
    NO_STATE_DIRECTORY, RootTrust, SYSTEM_BUNDLE, installed_root, state_directory, system_trust,
};
use super::super::management::DEFAULT_PORTAL;
use super::super::management::client::Portal;
use super::{NoStatus, Platform, Request, cloud_profile, instance_status};
use crate::environment::{Environment, Variable};

/// The label `status` puts in place of a wildcard's `*` for the server name it sends in a TLS
/// handshake, such as `azure-double-status.vault.azure-double.localhost` for
/// `*.vault.azure-double.localhost`.
const WILDCARD_LABEL: &str = "azure-double-status";

/// How long `status` waits for each HTTPS listener to connect and to finish a handshake.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);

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

/// The order in which glibc asks sources for a host when `/etc/nsswitch.conf` doesn't exist or
/// has no `hosts` line, as nsswitch.conf(5) gives it.
const GLIBC_DEFAULT_HOSTS: &str = "dns [!UNAVAIL=return] files";

/// `/etc/nsswitch.conf` sources that resolve every name under `localhost` to loopback on this
/// machine, as RFC 6761 reserves them: nss-myhostname, and nss-resolve, which systemd-resolved
/// answers.
const LOOPBACK_SOURCES: [&str; 2] = ["myhostname", "resolve"];

/// `/etc/nsswitch.conf` sources that answer from this machine alone. Any other source, such as
/// `dns` or `mdns4_minimal`, can send a lookup off it.
const LOCAL_SOURCES: [&str; 3] = ["files", "mymachines", "systemd"];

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

/// The hosts file of `platform`, as `status` names it, which a line maps a name to an address
/// in.
fn hosts_file(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => r"%SystemRoot%\System32\drivers\etc\hosts",
        Platform::Linux | Platform::MacOs => "/etc/hosts",
    }
}

/// Where `status` reads the hosts file of `platform`: on Windows under `SystemRoot`.
fn hosts_path(platform: Platform, environment: &Environment) -> PathBuf {
    match platform {
        Platform::Windows => Path::new(
            environment
                .get(Variable::SystemRoot)
                .unwrap_or_else(|| OsStr::new(r"C:\Windows")),
        )
        .join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts"),
        Platform::Linux | Platform::MacOs => PathBuf::from("/etc/hosts"),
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
            addresses: None,
        }
    }

    fn ready(name: &str, detail: String) -> Self {
        Self::new(name, State::Ready, detail, None)
    }

    fn gap(name: &str, detail: String, remedy: Remedy) -> Self {
        Self::new(name, State::Gap, detail, Some(remedy))
    }

    fn unknown(name: &str, detail: String, remedy: Option<Remedy>) -> Self {
        Self::new(name, State::Unknown, detail, remedy)
    }

    fn with_addresses(mut self, addresses: &[IpAddr]) -> Self {
        self.addresses = Some(addresses.iter().map(ToString::to_string).collect());
        self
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
        if let Some(addresses) = &self.addresses {
            check["addresses"] = json!(addresses);
        }
        check
    }
}

/// What a readiness report from `/api/status` gives `status`, once it's shown to be one.
struct Report {
    /// Whether the instance serves Azure Double's own cloud, rather than the default.
    named: bool,
    /// Each running host's origin, by the host's name, such as `keyVault`.
    endpoints: Value,
    /// The cloud the instance serves, which gives the vault names.
    cloud: CloudProfile,
}

pub(super) fn run(
    request: &Request,
    environment: &Environment,
    platform: Platform,
) -> io::Result<ExitCode> {
    let url = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (instance, report) = instance(url);
    let mut checks = vec![instance];
    let https = report
        .as_ref()
        .is_some_and(|report| serves_https(&report.endpoints));
    checks.push(if report.is_some() && !https {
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
    if let Some(report) = &report {
        if https {
            checks.extend(served_certificates(environment, report));
        }
        checks.extend(unknown_endpoints(&report.endpoints));
        let fix = Remedy::Run(if report.named { LOCALHOST } else { START });
        let vaults = vault_host(&report.cloud, "*");
        let sources = NameSources::read(platform, environment);
        let file = hosts_file(platform);
        checks.extend(
            served_names(&report.endpoints, Some(&vaults))
                .into_iter()
                .map(|name| {
                    // Under the default, vault names stay under `vault.azure-double.localhost`
                    // whatever the listeners' addresses, so no Azure Double command closes the
                    // gap.
                    if name == vaults && !report.named {
                        name_check(
                            &name,
                            &sources,
                            &vault_remedy(platform, &report.cloud),
                            &|listed| Remedy::Unmap {
                                name: listed.to_owned(),
                                file,
                            },
                        )
                    } else {
                        name_check(&name, &sources, &fix, &|_| fix.clone())
                    }
                }),
        );
    }
    let ready = checks.iter().all(|check| check.state.passes());
    let mut stdout = io::stdout().lock();
    if request.json {
        let report = json!({
            "portal": url,
            "addressing": report.as_ref().map(|report| if report.named { "named" } else { "localhost" }),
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

/// The instance check for the portal at `url`, with the readiness report the instance gives when
/// it answers with one.
fn instance(url: &str) -> (Check, Option<Report>) {
    let pass = "pass --portal with the portal address 'azure-double start' prints";
    let why = match Portal::parse(url).map(|portal| instance_status(&portal)) {
        Some(Ok(status)) => {
            return match readiness(&status) {
                Ok(report) => {
                    let check = Check::ready(
                        "instance",
                        format!(
                            "Azure Double answers at {url} and serves {}.",
                            if report.named {
                                "Azure Double's own cloud"
                            } else {
                                "the default"
                            }
                        ),
                    );
                    (check, Some(report))
                }
                Err(why) => {
                    let check = Check::unknown(
                        "instance",
                        format!(
                            "{url} answers /api/status, but {why}, so it isn't a readiness \
                             report that status can check. It may be an Azure Double older than \
                             this azure-double, or another service. To check an instance this \
                             azure-double started, {pass}."
                        ),
                        None,
                    );
                    (check, None)
                }
            };
        }
        Some(Err(NoStatus::Unreachable(error))) => {
            format!("No Azure Double instance answers at {url} ({error}).")
        }
        Some(Err(NoStatus::NoAnswer(error))) => format!(
            "Something at {url} accepted the connection but didn't answer as Azure Double does \
             ({error})."
        ),
        Some(Err(NoStatus::NotAzureDouble(code))) => {
            format!("{url} didn't answer as Azure Double's portal does (status {code}).")
        }
        None => format!("{url} isn't a loopback http:// address."),
    };
    let check = Check::gap(
        "instance",
        format!("{why} Start one, or {pass}."),
        Remedy::Run(START),
    );
    (check, None)
}

/// The readiness report in `status`, an answer from `/api/status`, or why it isn't one: it must
/// say it's ready, whether it serves the default or Azure Double's own cloud, the origin of each
/// running host, the portal among them, and under Azure Double's own cloud the cloud's name.
fn readiness(status: &Value) -> Result<Report, String> {
    match status["status"].as_str() {
        Some("ready") => {}
        Some(other) => return Err(format!("it reports the status {other}, not ready")),
        None => return Err("its answer has no status field".to_owned()),
    }
    let named = match status["addressing"].as_str() {
        Some("named") => true,
        Some("localhost") => false,
        _ => {
            return Err(
                "its answer has no addressing field of named or localhost, which says \
                        whether it serves the default or Azure Double's own cloud"
                    .to_owned(),
            );
        }
    };
    let endpoints = status["endpoints"]
        .as_object()
        .filter(|endpoints| {
            endpoints.contains_key(Host::Portal.name())
                && endpoints
                    .values()
                    .all(|origin| origin.as_str().is_some_and(is_origin))
        })
        .ok_or_else(|| {
            "its answer has no endpoints field that gives the origin of each running host, the \
             portal among them"
                .to_owned()
        })?;
    let cloud = cloud_profile(status).ok_or_else(|| {
        "it reports Azure Double's own cloud without a valid name for that cloud".to_owned()
    })?;
    Ok(Report {
        named,
        endpoints: Value::Object(endpoints.clone()),
        cloud,
    })
}

/// Whether `origin` is an `http` or `https` origin as `start` reports one: a scheme, a name, an
/// optional port, and an optional trailing slash.
fn is_origin(origin: &str) -> bool {
    let (scheme, name, port) = origin_parts(origin);
    let bare = origin.strip_suffix('/').unwrap_or(origin);
    let default = if scheme == "https" { 443 } else { 80 };
    matches!(scheme, "http" | "https")
        && !name.is_empty()
        && (bare == format!("{scheme}://{name}:{port}")
            || (port == default && bare == format!("{scheme}://{name}")))
}

/// An unknown check for each host in `endpoints` that this `azure-double` doesn't know, as a
/// newer Azure Double may run, since `status` can't tell what a client needs to reach it.
fn unknown_endpoints(endpoints: &Value) -> Vec<Check> {
    endpoints
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(host, _)| !Host::ALL.iter().any(|known| known.name() == host.as_str()))
        .map(|(host, origin)| {
            Check::unknown(
                host,
                format!(
                    "The instance serves {host} at {}, which this azure-double doesn't know, so \
                     status can't check what a client needs to reach it.",
                    origin.as_str().unwrap_or_default()
                ),
                None,
            )
        })
        .collect()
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
        RootTrust::Unchecked(fingerprint) => Check::unknown(
            name,
            format!(
                "Azure Double doesn't read this system's trust store, so it can't tell whether \
                 it holds the installation root {fingerprint}. If clients refuse Azure Double's \
                 HTTPS certificates, trust it for this user."
            ),
            Some(Remedy::Run(command)),
        ),
        RootTrust::Unknown(why) => Check::unknown(name, why, None),
    }
}

/// Whether each HTTPS listener in `report` presents a certificate that chains to the
/// installation root, which root trust puts in the system trust store. A listener can present
/// another certificate, such as one `start --host-certificate` names, which clients that trust
/// only the installation root refuse. It sends each listener the name a client sends: its
/// origin's name, a name under a wildcard, and under the default a vault name to the Key Vault
/// listener. `None` when there's no installation root, which the root trust check reports.
fn served_certificates(environment: &Environment, report: &Report) -> Option<Check> {
    let root = InstallationRoot::load(&state_directory(environment)?).ok()??;
    let mut targets: Vec<(String, u16)> = Vec::new();
    let mut add = |name: String, port: u16| {
        if !targets.contains(&(name.clone(), port)) {
            targets.push((name, port));
        }
    };
    for host in Host::ALL {
        let Some(origin) = report.endpoints[host.name()].as_str() else {
            continue;
        };
        let (scheme, name, port) = origin_parts(origin);
        if scheme != "https" {
            continue;
        }
        add(server_name(name), port);
        if *host == Host::KeyVault && name.eq_ignore_ascii_case("localhost") {
            add(vault_host(&report.cloud, WILDCARD_LABEL), port);
        }
    }
    let mut verified = Vec::new();
    let mut refused = Vec::new();
    for (name, port) in &targets {
        let addresses = connect_addresses(name, *port);
        match verify_served_chain(root.certificate_der(), &addresses, name, HANDSHAKE_LIMIT) {
            Ok(()) => verified.push(format!("{name} on port {port}")),
            Err(error) => refused.push(format!("{name} on port {port}: {error}")),
        }
    }
    let fingerprint = root.fingerprint();
    let name = "served certificates";
    Some(if refused.is_empty() {
        Check::ready(
            name,
            format!(
                "Each HTTPS listener presents a certificate that chains to the installation root \
                 {fingerprint}: {}.",
                verified.join(", ")
            ),
        )
    } else {
        Check::unknown(
            name,
            format!(
                "A handshake that trusts only the installation root {fingerprint} failed for {}. \
                 A listener that presents a certificate that doesn't chain to that root, such as \
                 one 'azure-double start --host-certificate' names, may present one clients here \
                 don't trust, so status can't tell whether they reach it.",
                refused.join("; ")
            ),
            None,
        )
    })
}

/// The server name a client sends for `name`, an origin's name: the address without brackets,
/// a name under a wildcard with [`WILDCARD_LABEL`] in place of its `*`, or the name itself.
fn server_name(name: &str) -> String {
    let unbracketed = name
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(name);
    name.strip_prefix("*.").map_or_else(
        || unbracketed.to_owned(),
        |rest| format!("{WILDCARD_LABEL}.{rest}"),
    )
}

/// Where `status` connects to reach the listener for `name` on `port`: the address itself, or
/// for a name, the loopback addresses it resolves to, so connecting sends no lookup.
fn connect_addresses(name: &str, port: u16) -> Vec<SocketAddr> {
    name.parse::<IpAddr>().map_or_else(
        |_| {
            vec![
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
                SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
            ]
        },
        |address| vec![SocketAddr::new(address, port)],
    )
}

/// Each name in `endpoints`, the running hosts' origins from `/api/status`, that a client must
/// resolve, in the order `start` lists the hosts. `localhost` and IP addresses need no lookup.
/// When Key Vault runs, `vaults`, the vault names, follows its origin's name.
fn served_names(endpoints: &Value, vaults: Option<&str>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !names.iter().any(|served| served == name) {
            names.push(name.to_owned());
        }
    };
    for host in Host::ALL {
        let Some(origin) = endpoints[host.name()].as_str() else {
            continue;
        };
        let (_, name, _) = origin_parts(origin);
        let address = name.starts_with('[') || name.parse::<IpAddr>().is_ok();
        if !(name.eq_ignore_ascii_case("localhost") || address) {
            add(name);
        }
        if let (Host::KeyVault, Some(vaults)) = (host, vaults) {
            add(vaults);
        }
    }
    names
}

/// One `/etc/nsswitch.conf` source for a host, with whether the lookup ends when it doesn't know
/// a name, as `[NOTFOUND=return]` or `[!UNAVAIL=return]` after it says.
#[derive(Debug, PartialEq, Eq)]
struct Source {
    name: String,
    ends_on_miss: bool,
}

/// What `status` reads to tell how a name resolves on this machine without looking it up.
struct NameSources {
    platform: Platform,
    /// Each name the hosts file lists, in lowercase, with an address it maps the name to, or why
    /// the file can't be read.
    hosts: Result<Vec<(String, IpAddr)>, String>,
    /// On Linux, the sources glibc asks for a host, in order, or why `/etc/nsswitch.conf` can't
    /// be read.
    sources: Result<Vec<Source>, String>,
    /// Whether the sources are glibc's default order, which applies when `/etc/nsswitch.conf`
    /// gives none.
    default_order: bool,
}

impl NameSources {
    fn read(platform: Platform, environment: &Environment) -> Self {
        let hosts = read_optional(&hosts_path(platform, environment));
        let nsswitch = match platform {
            Platform::Linux => read_optional(Path::new(RESOLVER_FILE)),
            Platform::Windows | Platform::MacOs => Ok(None),
        };
        Self::from_files(
            platform,
            hosts.map(Option::unwrap_or_default),
            nsswitch
                .as_ref()
                .map(Option::as_deref)
                .map_err(Clone::clone),
        )
    }

    /// The sources in `hosts`, the hosts file's contents, and `nsswitch`, the contents of
    /// `/etc/nsswitch.conf` when it exists.
    fn from_files(
        platform: Platform,
        hosts: Result<String, String>,
        nsswitch: Result<Option<&str>, String>,
    ) -> Self {
        let line = nsswitch.map(|contents| contents.and_then(hosts_line));
        Self {
            platform,
            hosts: hosts.map(|contents| hosts_entries(&contents)),
            default_order: matches!(line, Ok(None)),
            sources: line.map(|line| sources(line.unwrap_or(GLIBC_DEFAULT_HOSTS))),
        }
    }
}

/// The contents of `path`, `None` when it doesn't exist, or why it can't be read.
fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Cannot read {}: {error}", path.display())),
    }
}

/// Each name the hosts file `contents` lists, in lowercase, with an address it maps the name to.
fn hosts_entries(contents: &str) -> Vec<(String, IpAddr)> {
    let mut entries = Vec::new();
    for line in contents.lines() {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let Some(Ok(address)) = fields.next().map(str::parse::<IpAddr>) else {
            continue;
        };
        entries.extend(fields.map(|name| (name.to_ascii_lowercase(), address)));
    }
    entries
}

/// The sources after `hosts:` in `/etc/nsswitch.conf`'s `contents`, or `None` without that line.
fn hosts_line(contents: &str) -> Option<&str> {
    contents.lines().find_map(|line| {
        let (database, sources) = line.split('#').next()?.split_once(':')?;
        (database.trim() == "hosts").then_some(sources)
    })
}

/// The sources in `line`, an `/etc/nsswitch.conf` line after `hosts:`, in order.
fn sources(line: &str) -> Vec<Source> {
    let mut sources: Vec<Source> = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(|character: char| !character.is_whitespace()) {
        rest = &rest[start..];
        if let Some(actions) = rest.strip_prefix('[') {
            let (inside, after) = actions.split_once(']').unwrap_or((actions, ""));
            if let Some(source) = sources.last_mut() {
                source.ends_on_miss |= inside.split_whitespace().any(|action| {
                    let Some((status, act)) = action.split_once('=') else {
                        return false;
                    };
                    let (negated, status) = status
                        .strip_prefix('!')
                        .map_or((false, status), |status| (true, status));
                    act.eq_ignore_ascii_case("return")
                        && (negated != status.eq_ignore_ascii_case("notfound"))
                });
            }
            rest = after;
        } else {
            let end = rest
                .find(|character: char| character.is_whitespace() || character == '[')
                .unwrap_or(rest.len());
            sources.push(Source {
                name: rest[..end].to_owned(),
                ends_on_miss: false,
            });
            rest = &rest[end..];
        }
    }
    sources
}

/// Whether `name`, or a name under it when it's a wildcard, is `localhost` or under it.
fn under_localhost(name: &str) -> bool {
    let name = name.strip_prefix("*.").unwrap_or(name).to_ascii_lowercase();
    name == "localhost" || name.ends_with(".localhost")
}

fn listed(addresses: &[IpAddr]) -> String {
    addresses
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The check that `name`, which a client must resolve, resolves only to loopback on this
/// machine, from what `sources` read, without a lookup. `missing` closes the gap when it doesn't
/// resolve, and `elsewhere` when the hosts file maps it, or for a wildcard a name under it, to
/// another address.
fn name_check(
    name: &str,
    sources: &NameSources,
    missing: &Remedy,
    elsewhere: &dyn Fn(&str) -> Remedy,
) -> Check {
    let file = hosts_file(sources.platform);
    let entries = match &sources.hosts {
        Ok(entries) => entries,
        Err(why) => {
            return Check::unknown(
                name,
                format!("{why}, so status can't tell how {name} resolves."),
                None,
            );
        }
    };
    let matching: Vec<&(String, IpAddr)> = entries
        .iter()
        .filter(|(listed, _)| !listed.contains('*') && host_matches(name, listed))
        .collect();
    if let Some((other, _)) = matching.iter().find(|(_, address)| !address.is_loopback()) {
        let addresses: Vec<IpAddr> = matching
            .iter()
            .filter(|(listed, _)| listed == other)
            .map(|(_, address)| *address)
            .collect();
        return Check::gap(
            name,
            format!(
                "{file} maps {other} to {}, not only to loopback.",
                listed(&addresses)
            ),
            elsewhere(other),
        )
        .with_addresses(&addresses);
    }
    let wildcard = name.starts_with("*.");
    let addresses: Vec<IpAddr> = matching.iter().map(|(_, address)| *address).collect();
    let subject = if wildcard {
        format!("{file} can't list every name under {name}")
    } else {
        format!("{file} doesn't list {name}")
    };
    match sources.platform {
        Platform::Linux => nsswitch_check(name, sources, &addresses, &subject, missing),
        Platform::Windows | Platform::MacOs => {
            hosts_check(name, &matching, &subject, file, missing)
        }
    }
}

/// The check for `name` on Windows and macOS, where `status` reads only the hosts file `file`,
/// whose loopback lines for `name`, or for a wildcard names under it, are `matching`.
fn hosts_check(
    name: &str,
    matching: &[&(String, IpAddr)],
    subject: &str,
    file: &str,
    missing: &Remedy,
) -> Check {
    let addresses: Vec<IpAddr> = matching.iter().map(|(_, address)| *address).collect();
    if matching.is_empty() {
        return Check::unknown(
            name,
            format!(
                "{subject}, and status reads only that file on this system, so it can't tell \
                 whether {name} resolves to loopback without sending a lookup off this machine."
            ),
            Some(missing.clone()),
        )
        .with_addresses(&[]);
    }
    if name.starts_with("*.") {
        let names: Vec<&str> = matching.iter().map(|(listed, _)| listed.as_str()).collect();
        Check::ready(
            name,
            format!(
                "{file} maps {} to loopback. A name under {name} that the file doesn't list \
                 doesn't resolve, so add a line for each.",
                names.join(", ")
            ),
        )
        .with_addresses(&addresses)
    } else {
        Check::ready(
            name,
            format!("{file} maps {name} to {}.", listed(&addresses)),
        )
        .with_addresses(&addresses)
    }
}

/// The check for `name` on Linux, from the order in which `/etc/nsswitch.conf` asks sources for
/// a host, where `addresses` are the loopback addresses the hosts file maps `name` to.
fn nsswitch_check(
    name: &str,
    sources: &NameSources,
    addresses: &[IpAddr],
    subject: &str,
    missing: &Remedy,
) -> Check {
    let file = hosts_file(sources.platform);
    let wildcard = name.starts_with("*.");
    let order_sources = match &sources.sources {
        Ok(order) => order,
        Err(why) => {
            return Check::unknown(
                name,
                format!("{why}, so status can't tell how {name} resolves."),
                Some(missing.clone()),
            );
        }
    };
    let order = if sources.default_order {
        format!("glibc's default order, which applies as {RESOLVER_FILE} gives none,")
    } else {
        format!("the order in {RESOLVER_FILE}")
    };
    for source in order_sources {
        let source_name = source.name.as_str();
        if source_name == "files" && !wildcard && !addresses.is_empty() {
            return Check::ready(
                name,
                format!("{file} maps {name} to {}.", listed(addresses)),
            )
            .with_addresses(addresses);
        }
        if LOOPBACK_SOURCES.contains(&source_name) && under_localhost(name) {
            let loopback = [
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ];
            return Check::ready(
                name,
                format!(
                    "{name} resolves to loopback on this machine: {order} asks {source_name} \
                     before any source that can send a lookup off it, and {source_name} resolves \
                     every name under localhost to loopback, as RFC 6761 reserves them."
                ),
            )
            .with_addresses(&loopback);
        }
        if !(LOCAL_SOURCES.contains(&source_name) || LOOPBACK_SOURCES.contains(&source_name)) {
            return Check::unknown(
                name,
                format!(
                    "{subject}, and {order} asks {source_name}, which can send the lookup off this \
                     machine, before any source that resolves {name} on it, so status can't tell \
                     how {name} resolves without sending a lookup."
                ),
                Some(missing.clone()),
            )
            .with_addresses(&[]);
        }
        if source.ends_on_miss {
            break;
        }
    }
    Check::gap(
        name,
        format!("{subject}, and no source in {order} resolves {name} on this machine."),
        missing.clone(),
    )
    .with_addresses(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_VAULTS: &str = "*.vault.azure-double.localhost";

    #[test]
    fn only_names_other_than_localhost_and_addresses_are_checked() {
        let endpoints = json!({
            "portal": "http://127.0.0.1:7400/",
            "resourceManager": "https://management.team.localhost:7401/",
            "authority": "https://localhost:7402/",
            "graph": "http://[::1]:7403/",
            "keyVault": "https://*.vault.team.localhost:7404/",
            "devOps": "https://management.team.localhost:7405/",
        });
        let team = CloudProfile::azure_double("team.localhost").expect("a valid suffix");
        let vaults = vault_host(&team, "*");
        let named = ["management.team.localhost", "*.vault.team.localhost"];
        assert_eq!(served_names(&endpoints, Some(&vaults)), named);
        assert_eq!(
            served_names(&endpoints, None),
            named,
            "the wildcard Key Vault origin gives the same name as the vault names"
        );
        assert_eq!(
            served_names(&Value::Null, Some(&vaults)),
            Vec::<String>::new()
        );

        let default = json!({
            "resourceManager": "https://localhost:7401/",
            "keyVault": "https://localhost:7404/",
        });
        assert_eq!(
            served_names(&default, Some(&vault_host(&CloudProfile::public(), "*"))),
            [DEFAULT_VAULTS],
            "under the default, vault names are under vault.azure-double.localhost"
        );
    }

    #[test]
    fn only_a_readiness_report_lets_status_check_the_machine() {
        let ready = json!({
            "status": "ready",
            "addressing": "localhost",
            "endpoints": {
                "portal": "http://127.0.0.1:7400/",
                "keyVault": "https://localhost:7404/",
            },
        });
        let report = readiness(&ready).expect("a readiness report");
        assert!(!report.named);
        assert_eq!(report.endpoints, ready["endpoints"]);

        let without = |field: &str| {
            let mut status = ready.clone();
            status
                .as_object_mut()
                .expect("an object")
                .remove(field)
                .expect("the field");
            status
        };
        for status in [
            json!({}),
            json!([]),
            without("status"),
            without("addressing"),
            without("endpoints"),
            json!({"status": "starting", "addressing": "localhost", "endpoints": ready["endpoints"]}),
            json!({"status": "ready", "addressing": "other", "endpoints": ready["endpoints"]}),
            json!({"status": "ready", "addressing": "localhost", "endpoints": {}}),
            json!({"status": "ready", "addressing": "localhost",
                   "endpoints": {"portal": "http://127.0.0.1:7400/", "keyVault": 7404}}),
            json!({"status": "ready", "addressing": "localhost",
                   "endpoints": {"portal": "ftp://127.0.0.1:7400/"}}),
            json!({"status": "ready", "addressing": "named",
                   "endpoints": {"portal": "http://127.0.0.1:7400/"}}),
        ] {
            assert!(readiness(&status).is_err(), "{status}");
        }

        let named = json!({
            "status": "ready",
            "addressing": "named",
            "cloud": {"name": "team.localhost"},
            "endpoints": {"portal": "http://127.0.0.1:7400/"},
        });
        let report = readiness(&named).expect("a readiness report");
        assert!(report.named);
        assert_eq!(vault_host(&report.cloud, "*"), "*.vault.team.localhost");
    }

    #[test]
    fn an_origin_is_a_scheme_a_name_and_a_port() {
        for origin in [
            "http://127.0.0.1:7400/",
            "https://localhost:7404",
            "https://*.vault.team.localhost:7404/",
            "http://[::1]:7403/",
            "https://management.team.localhost/",
            "http://localhost/",
        ] {
            assert!(is_origin(origin), "{origin}");
        }
        for origin in [
            "",
            "localhost:7400",
            "ftp://localhost:7400/",
            "https://:7400/",
            "https://localhost:7400/path",
            "https://localhost:port/",
        ] {
            assert!(!is_origin(origin), "{origin}");
        }
    }

    #[test]
    fn a_host_this_azure_double_does_not_know_is_unknown() {
        let checks = unknown_endpoints(&json!({
            "portal": "http://127.0.0.1:7400/",
            "futureService": "https://localhost:7499/",
        }));
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].name, "futureService");
        assert_eq!(checks[0].state, State::Unknown);
    }

    #[test]
    fn nsswitch_sources_keep_their_order_and_what_ends_a_lookup() {
        assert_eq!(
            hosts_line("# hosts: dns\npasswd: files\nhosts:  files myhostname # comment\n"),
            Some("  files myhostname ")
        );
        assert_eq!(hosts_line("passwd: files\n"), None);
        let parsed =
            sources("files [NOTFOUND=return] mdns4_minimal dns[!UNAVAIL=return] myhostname");
        let names: Vec<_> = parsed.iter().map(|source| source.name.as_str()).collect();
        assert_eq!(names, ["files", "mdns4_minimal", "dns", "myhostname"]);
        let ends: Vec<_> = parsed.iter().map(|source| source.ends_on_miss).collect();
        assert_eq!(ends, [true, false, true, false]);
        assert!(!sources("files [UNAVAIL=return] myhostname")[0].ends_on_miss);
        assert!(!sources("files [!NOTFOUND=return] myhostname")[0].ends_on_miss);
    }

    #[test]
    fn hosts_lines_give_names_and_addresses() {
        let entries = hosts_entries(
            "127.0.0.1 localhost Contoso.vault.azure-double.localhost # a vault\n\
             # 10.0.0.1 commented.localhost\n\
             not-an-address name.localhost\n\
             ::1 six.localhost\n",
        );
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(
            entries,
            [
                ("localhost".to_owned(), loopback),
                ("contoso.vault.azure-double.localhost".to_owned(), loopback),
                ("six.localhost".to_owned(), IpAddr::V6(Ipv6Addr::LOCALHOST)),
            ]
        );
    }

    fn linux(nsswitch: Option<&str>, hosts: &str) -> NameSources {
        NameSources::from_files(Platform::Linux, Ok(hosts.to_owned()), Ok(nsswitch))
    }

    fn vault_check(sources: &NameSources) -> Check {
        name_check(DEFAULT_VAULTS, sources, &Remedy::Resolver, &|listed| {
            Remedy::Unmap {
                name: listed.to_owned(),
                file: "/etc/hosts",
            }
        })
    }

    #[test]
    fn on_linux_a_vault_name_resolves_only_through_a_source_that_stays_on_the_machine() {
        let ready = vault_check(&linux(Some("hosts: files myhostname\n"), ""));
        assert_eq!(ready.state, State::Ready, "{}", ready.detail);
        assert_eq!(
            ready.addresses,
            Some(vec!["127.0.0.1".to_owned(), "::1".to_owned()])
        );
        assert_eq!(
            vault_check(&linux(
                Some("hosts: files resolve [!UNAVAIL=return] dns\n"),
                ""
            ))
            .state,
            State::Ready
        );

        let dns_first = vault_check(&linux(Some("hosts: files dns myhostname\n"), ""));
        assert_eq!(dns_first.state, State::Unknown, "{}", dns_first.detail);
        assert_eq!(dns_first.remedy, Some(Remedy::Resolver));
        assert!(
            dns_first.detail.contains("asks dns"),
            "{}",
            dns_first.detail
        );

        let default_order = vault_check(&linux(None, ""));
        assert_eq!(
            default_order.state,
            State::Unknown,
            "glibc's default order asks dns first"
        );
        assert!(
            default_order.detail.contains("glibc's default order"),
            "{}",
            default_order.detail
        );

        let files_only = vault_check(&linux(Some("hosts: files\n"), ""));
        assert_eq!(files_only.state, State::Gap, "{}", files_only.detail);
        assert_eq!(files_only.remedy, Some(Remedy::Resolver));
        assert_eq!(
            vault_check(&linux(
                Some("hosts: files [NOTFOUND=return] myhostname\n"),
                ""
            ))
            .state,
            State::Gap,
            "the lookup ends before myhostname"
        );

        let one_line = vault_check(&linux(
            Some("hosts: files\n"),
            "127.0.0.1 contoso.vault.azure-double.localhost\n",
        ));
        assert_eq!(
            one_line.state,
            State::Gap,
            "a line for one vault doesn't resolve every vault name"
        );

        let unreadable = NameSources::from_files(
            Platform::Linux,
            Ok(String::new()),
            Err("Cannot read /etc/nsswitch.conf".to_owned()),
        );
        assert_eq!(vault_check(&unreadable).state, State::Unknown);
    }

    #[test]
    fn on_linux_a_concrete_name_resolves_through_the_hosts_file() {
        let fix = Remedy::Run(LOCALHOST);
        let check = |nsswitch, hosts| {
            name_check(
                "management.team.localhost",
                &linux(nsswitch, hosts),
                &fix,
                &|_| fix.clone(),
            )
        };
        let line = "127.0.0.1 management.team.localhost\n";
        assert_eq!(check(Some("hosts: files dns\n"), line).state, State::Ready);
        assert_eq!(
            check(Some("hosts: dns files\n"), line).state,
            State::Unknown,
            "dns is asked before the hosts file"
        );
        assert_eq!(check(Some("hosts: files\n"), "").state, State::Gap);
        let elsewhere = check(
            Some("hosts: files myhostname\n"),
            "10.0.0.1 management.team.localhost\n",
        );
        assert_eq!(elsewhere.state, State::Gap);
        assert_eq!(elsewhere.remedy, Some(fix.clone()));
        assert_eq!(elsewhere.addresses, Some(vec!["10.0.0.1".to_owned()]));
    }

    #[test]
    fn on_windows_and_macos_a_hosts_line_for_a_vault_is_checked_where_it_is_read() {
        for platform in [Platform::Windows, Platform::MacOs] {
            let file = hosts_file(platform);
            let remedy = vault_remedy(platform, &CloudProfile::public());
            let check = |hosts: &str| {
                name_check(
                    DEFAULT_VAULTS,
                    &NameSources::from_files(platform, Ok(hosts.to_owned()), Ok(None)),
                    &remedy,
                    &|listed| Remedy::Unmap {
                        name: listed.to_owned(),
                        file,
                    },
                )
            };
            let before = check("127.0.0.1 localhost\n");
            assert_eq!(before.state, State::Unknown, "{}", before.detail);
            assert_eq!(before.remedy, Some(remedy.clone()));

            let after = check("127.0.0.1 contoso.vault.azure-double.localhost\n");
            assert_eq!(after.state, State::Ready, "{}", after.detail);
            assert!(
                after
                    .detail
                    .contains("contoso.vault.azure-double.localhost"),
                "{}",
                after.detail
            );

            let elsewhere = check("10.0.0.1 contoso.vault.azure-double.localhost\n");
            assert_eq!(elsewhere.state, State::Gap);
            assert_eq!(
                elsewhere.remedy,
                Some(Remedy::Unmap {
                    name: "contoso.vault.azure-double.localhost".to_owned(),
                    file,
                })
            );

            let unreadable = name_check(
                DEFAULT_VAULTS,
                &NameSources::from_files(platform, Err("Cannot read".to_owned()), Ok(None)),
                &remedy,
                &|_| remedy.clone(),
            );
            assert_eq!(unreadable.state, State::Unknown);
        }
    }

    #[test]
    fn a_listener_gets_the_name_a_client_sends() {
        assert_eq!(
            server_name("*.vault.team.localhost"),
            "azure-double-status.vault.team.localhost"
        );
        assert_eq!(server_name("[::1]"), "::1");
        assert_eq!(server_name("localhost"), "localhost");
        assert_eq!(
            connect_addresses("::1", 7404),
            [SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 7404)]
        );
        assert_eq!(
            connect_addresses("management.team.localhost", 7401).len(),
            2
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
}
