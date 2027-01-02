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
//! Windows and macOS. When another program uses the portal's port, no one command closes the gap,
//! so the check's detail says what to do instead. It changes nothing: Azure Double never edits the
//! hosts file or the resolver configuration.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use azure_double_keyvault::vault_host;
use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::registry::Protocol;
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
use crate::server::reached_at;

/// The label `status` puts in place of a wildcard's `*` for the server name it sends in a TLS
/// handshake, such as `azure-double-status.vault.azure-double.localhost` for
/// `*.vault.azure-double.localhost`.
const WILDCARD_LABEL: &str = "azure-double-status";

/// How long `status` waits for each TLS listener to connect and to finish a handshake.
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);

/// The placeholder for a vault's name in the hosts-file line `status` prints.
const VAULT_NAME: &str = "<vault-name>";

/// Stands for a resource's name in the hosts-file line that a wildcard needs for each resource.
const ANY_NAME: &str = "<name>";

const START: &str = "azure-double start";
const LOCALHOST: &str = "azure-double start --addressing localhost";

/// The `/etc/nsswitch.conf` line under which glibc resolves every name under `localhost` to
/// loopback, as RFC 6761 reserves them.
const RESOLVER_SETTING: &str = "hosts: files myhostname";
const RESOLVER_FILE: &str = "/etc/nsswitch.conf";
const FILES_FIRST: &str = "in the hosts line, put files first and return when files succeeds";
/// The addresses that nss-myhostname and systemd-resolved give every name under `localhost`.
const LOOPBACK: [IpAddr; 2] = [
    IpAddr::V4(Ipv4Addr::LOCALHOST),
    IpAddr::V6(Ipv6Addr::LOCALHOST),
];
const VAULTS_DOCS: &str = "https://github.com/Azure/double/blob/main/docs/services/key-vault/seed.md#before-you-create-a-vault";

/// The order in which glibc asks sources for a host when `/etc/nsswitch.conf` doesn't exist or
/// has no `hosts` line: the hosts file, then DNS, since glibc 2.35 (`nss/nss_database.c`, glibc
/// bug 28700). Earlier releases asked DNS first.
const GLIBC_DEFAULT_HOSTS: &str = "files dns";

/// The socket through which nss-resolve asks systemd-resolved, as nss-resolve(8) names it.
/// Without it, nss-resolve answers that it's unavailable.
const RESOLVED_SOCKET: &str = "/run/systemd/resolve/io.systemd.Resolve";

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
    Run(String),
    /// [`RESOLVER_SETTING`], which only the machine's owner can set. It's Linux-only.
    Resolver,
    /// A hosts-file line for each vault.
    HostsLine { line: String, file: &'static str },
    /// Removing what maps `name` to an address other than loopback, such as a line in `file`.
    Unmap { name: String, file: &'static str },
    /// Each change that `name` needs to reach its dedicated listener through the hosts file.
    MapName {
        name: String,
        /// The addresses to remove from the hosts-file entries for `name`.
        remove: Vec<IpAddr>,
        /// The hosts-file line to add.
        add: Option<String>,
        file: &'static str,
        /// Whether Linux must also ask the hosts file first.
        files_first: bool,
    },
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
    addresses: Option<Vec<IpAddr>>,
    /// A local resolver other than the hosts file that can end the lookup.
    resolver: Option<String>,
}

impl Check {
    fn new(name: &str, state: State, detail: String, remedy: Option<Remedy>) -> Self {
        Self {
            name: name.to_owned(),
            state,
            detail,
            remedy,
            addresses: None,
            resolver: None,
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
        self.addresses = Some(addresses.to_vec());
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
            Some(Remedy::MapName {
                name,
                remove,
                add,
                file,
                files_first,
            }) => {
                if !remove.is_empty() {
                    check["remove"] = json!(name);
                    check["removeAddresses"] = json!(remove);
                }
                if let Some(line) = add {
                    check["hostsLine"] = json!(line);
                }
                let edits_hosts = !remove.is_empty() || add.is_some();
                if edits_hosts {
                    check["file"] = json!(file);
                }
                if *files_first {
                    check["setting"] = json!(FILES_FIRST);
                    let key = if edits_hosts { "resolverFile" } else { "file" };
                    check[key] = json!(RESOLVER_FILE);
                }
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
    /// The running hosts' bind addresses, when the instance reports them.
    binds: Value,
    /// The cloud the instance serves, which gives the vault names.
    cloud: CloudProfile,
}

pub(super) fn run(
    request: &Request,
    environment: &Environment,
    platform: Platform,
    hosts: &[Host],
    streams: &[(Host, &str)],
) -> io::Result<ExitCode> {
    let url = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (instance, report) = instance(url, hosts, streams);
    let mut checks = vec![instance];
    let tls = report
        .as_ref()
        .is_some_and(|report| serves_tls(&report.endpoints, streams));
    checks.push(if report.is_some() && !tls {
        let unfamiliar = report
            .as_ref()
            .is_some_and(|report| has_unfamiliar_scheme(&report.endpoints, streams));
        let detail = if unfamiliar {
            "No endpoint whose scheme this azure-double can identify uses TLS, so none of those \
             needs clients to trust the installation root. It can't tell whether a listener with \
             an unfamiliar scheme uses TLS."
        } else {
            "No endpoint the instance serves uses TLS, so no client needs to trust the \
             installation root."
        };
        Check::new("root trust", State::NotNeeded, detail.to_owned(), None)
    } else {
        root_trust(environment, platform)
    });
    if let Some(report) = &report {
        let sources = NameSources::read(platform, environment);
        let names = name_checks(report, &sources, hosts, url);
        if tls {
            checks.extend(served_certificates(
                environment,
                report,
                hosts,
                streams,
                &names,
            ));
        }
        checks.extend(unknown_endpoints(&report.endpoints, hosts));
        checks.extend(off_machine_addresses(&report.endpoints));
        checks.extend(localhost_checks(report, hosts));
        checks.extend(names);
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

/// Whether an origin of `host` with `scheme` uses TLS, or `None` when the host doesn't have such an
/// origin. `streams` gives the host and the scheme without TLS of each stream listener that a
/// provider declares, because one listener's TLS scheme can be another's plain one. For a host with
/// no such listener, only HTTP and HTTPS say whether it uses TLS: another listener's scheme can
/// mean something else on a host that a newer Azure Double reports.
fn uses_tls(host: &str, scheme: &str, streams: &[(Host, &str)]) -> Option<bool> {
    let speaks = |plain: &str| {
        if scheme == plain {
            Some(false)
        } else {
            (scheme.strip_suffix('s') == Some(plain)).then_some(true)
        }
    };
    if let Some((_, plain)) = streams.iter().find(|(stream, _)| stream.name() == host) {
        return speaks(plain);
    }
    speaks("http")
}

/// Whether any of `endpoints`, the running hosts' origins from `/api/status`, uses TLS.
fn serves_tls(endpoints: &Value, streams: &[(Host, &str)]) -> bool {
    endpoints.as_object().is_some_and(|endpoints| {
        endpoints.iter().any(|(host, origin)| {
            origin
                .as_str()
                .is_some_and(|origin| uses_tls(host, origin_parts(origin).0, streams) == Some(true))
        })
    })
}

fn has_unfamiliar_scheme(endpoints: &Value, streams: &[(Host, &str)]) -> bool {
    endpoints.as_object().is_some_and(|endpoints| {
        endpoints.iter().any(|(host, origin)| {
            origin
                .as_str()
                .is_some_and(|origin| uses_tls(host, origin_parts(origin).0, streams).is_none())
        })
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

fn name_checks(report: &Report, sources: &NameSources, hosts: &[Host], url: &str) -> Vec<Check> {
    let fix = start_remedy(if report.named { LOCALHOST } else { START }, url);
    let vaults = vault_host(&report.cloud, "*");
    let file = hosts_file(sources.platform);
    let unmap = |listed: &str| Remedy::Unmap {
        name: listed.to_owned(),
        file,
    };
    served_names(&report.endpoints, Some(&vaults), hosts)
        .into_iter()
        .map(|(host, name)| {
            if host == Host::KeyVault && name == vaults && !report.named {
                name_check(
                    &name,
                    sources,
                    &vault_remedy(sources.platform, &report.cloud),
                    &unmap,
                )
            } else if host.is_dedicated()
                && let Some(binds) = report.binds.get(host.name())
            {
                dedicated_check(&name, sources, binds)
            } else {
                name_check(&name, sources, &fix, &|_| fix.clone())
            }
        })
        .collect()
}

/// The check for `name`, a name or wildcard that a dedicated listener serves at `binds`. A hosts
/// file has no wildcards, so for a wildcard this checks each name under it that the file lists.
fn dedicated_check(name: &str, sources: &NameSources, binds: &Value) -> Check {
    let mut names: Vec<String> = sources
        .hosts
        .iter()
        .flatten()
        .map(|(listed, _)| listed.to_ascii_lowercase())
        .filter(|listed| !listed.contains('*') && host_matches(name, listed))
        .collect();
    names.sort_unstable();
    names.dedup();
    if !name.starts_with("*.") || names.is_empty() {
        return dedicated_name_check(name, sources, binds);
    }
    let mut addresses = Vec::new();
    for listed in &names {
        let mut check = dedicated_name_check(listed, sources, binds);
        if check.state != State::Ready {
            name.clone_into(&mut check.name);
            return check;
        }
        addresses.extend(check.addresses.unwrap_or_default());
    }
    addresses.sort_unstable();
    addresses.dedup();
    Check::ready(
        name,
        format!(
            "These names reach the listener: {}. Add a line to {} for each other name under \
             {name} that doesn't resolve.",
            names.join(", "),
            hosts_file(sources.platform)
        ),
    )
    .with_addresses(&addresses)
}

fn dedicated_name_check(name: &str, sources: &NameSources, binds: &Value) -> Check {
    let addresses = bind_addresses(Some(binds));
    let mut reached = addresses
        .iter()
        .copied()
        .map(reached_at)
        .filter(|ip| on_machine(*ip))
        .peekable();
    if reached.peek().is_none() {
        return Check::unknown(
            name,
            format!("The instance reports no loopback bind address for {name}."),
            None,
        );
    }
    let Some(address) = reached.find(|ip| ip.to_canonical().is_ipv4()) else {
        return ipv6_only_check(name, sources.platform, &addresses);
    };
    // glibc answers an IPv4-only lookup with 127.0.0.1 when the hosts file maps the name to ::1.
    let bound = |ip: &IpAddr| {
        on_machine(*ip)
            && accepts_address(&addresses, *ip)
            && (sources.platform != Platform::Linux
                || *ip != Ipv6Addr::LOCALHOST
                || accepts_address(&addresses, Ipv4Addr::LOCALHOST.into()))
    };
    let entry = name
        .strip_prefix("*.")
        .map_or_else(|| name.to_owned(), |parent| format!("{ANY_NAME}.{parent}"));
    let (mapped, conflicts) = hosts_conflicts(sources, &entry, bound);
    // Only glibc is known to give an IPv4-only lookup an address for an IPv6 entry.
    let has_mapping = mapped
        .iter()
        .any(|ip| sources.platform == Platform::Linux || ip.to_canonical().is_ipv4());
    let files_first = skips_hosts_entry(sources, &entry, bound);
    let needs_change = !has_mapping || !conflicts.is_empty() || files_first;
    let remedy = Remedy::MapName {
        add: (!has_mapping).then(|| format!("{address} {entry}")),
        name: entry,
        remove: conflicts,
        file: hosts_file(sources.platform),
        files_first,
    };
    let mut check = name_check(name, sources, &remedy, &|_| remedy.clone());
    if check.state == State::Ready {
        let found = check.addresses.clone().unwrap_or_default();
        let outside: Vec<_> = found.iter().copied().filter(|ip| !bound(ip)).collect();
        if outside.is_empty() {
            if has_mapping || sources.platform == Platform::Linux {
                return check;
            }
            return Check::unknown(
                name,
                format!(
                    "{} maps {name} only to {}, so status can't tell what an IPv4-only lookup \
                     finds.",
                    hosts_file(sources.platform),
                    listed(&found)
                ),
                Some(remedy),
            )
            .with_addresses(&found);
        }
        let source = check.resolver.map_or_else(String::new, |source| {
            format!(" {source} can answer instead of the hosts file.")
        });
        return Check::gap(
            name,
            format!(
                "{name} resolves to {}, outside the listener's bind addresses.{source}",
                listed(&outside)
            ),
            remedy,
        )
        .with_addresses(&found);
    }
    if check.state == State::Gap
        && let (Platform::Linux, Err(why)) = (sources.platform, &sources.sources)
    {
        check.detail = format!(
            "{} {why}, so status can't tell which source answers after that change.",
            check.detail
        );
    }
    if !needs_change {
        check.remedy = None;
    }
    check
}

/// The check for `name` when its listener accepts only IPv6 connections, at `binds`. No hosts-file
/// entry lets an IPv4-only client reach it.
fn ipv6_only_check(name: &str, platform: Platform, binds: &[IpAddr]) -> Check {
    let binds = listed(binds);
    let remedy = "Also give --bind 127.0.0.1 when you start it.";
    if platform == Platform::Linux {
        Check::new(
            name,
            State::Gap,
            format!(
                "The listener for {name} binds only to {binds}, so a client that looks up only \
                 IPv4 addresses can't reach it. {remedy}"
            ),
            None,
        )
    } else {
        Check::unknown(
            name,
            format!(
                "The listener for {name} binds only to {binds}, and status can't tell what an \
                 IPv4-only lookup finds. {remedy}"
            ),
            None,
        )
    }
}

/// Whether a lookup of `name` on Linux can end outside the listener's addresses, which `bound`
/// accepts, even after the hosts file maps `name` only to them. An order that can't be read
/// or parsed doesn't tell.
fn skips_hosts_entry(sources: &NameSources, name: &str, bound: impl Fn(&IpAddr) -> bool) -> bool {
    let (Platform::Linux, Ok(order)) = (sources.platform, &sources.sources) else {
        return false;
    };
    let serves_loopback = LOOPBACK.iter().all(bound);
    !sources
        .lookup_ends(order, name, true)
        .iter()
        .all(|end| matches!(end, LookupEnd::Found(by) if by == "files" || serves_loopback))
}

/// The addresses in the hosts-file entries for `name`: those that `bound` accepts, and the others.
fn hosts_conflicts(
    sources: &NameSources,
    name: &str,
    bound: impl Fn(&IpAddr) -> bool,
) -> (Vec<IpAddr>, Vec<IpAddr>) {
    let mut mapped = Vec::new();
    let mut conflicts = Vec::new();
    for (_, ip) in sources
        .hosts
        .iter()
        .flatten()
        .filter(|(listed, _)| listed.eq_ignore_ascii_case(name))
    {
        if bound(ip) {
            mapped.push(*ip);
        } else {
            conflicts.push(*ip);
        }
    }
    conflicts.sort_unstable();
    conflicts.dedup();
    (mapped, conflicts)
}

/// Whether a listener at `binds` accepts connections to `address`. A connection to an IPv4-mapped
/// address reaches the IPv4 listener.
fn accepts_address(binds: &[IpAddr], address: IpAddr) -> bool {
    let address = address.to_canonical();
    binds.iter().any(|bind| {
        bind.to_canonical() == address
            || (bind.is_unspecified() && bind.is_ipv4() == address.is_ipv4())
    })
}

/// A localhost origin must accept at least one standard loopback address. This checks the
/// server's bind options, without a resolver lookup.
fn localhost_checks(report: &Report, hosts: &[Host]) -> Vec<Check> {
    hosts
        .iter()
        .filter_map(|host| {
            let host = host.name();
            let origin = report.endpoints.get(host)?.as_str()?;
            if !origin_parts(origin).1.eq_ignore_ascii_case("localhost") {
                return None;
            }
            let addresses = bind_addresses(Some(report.binds.get(host)?));
            if addresses.is_empty()
                || [Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()]
                    .into_iter()
                    .any(|address| accepts_address(&addresses, address))
            {
                return None;
            }
            Some(
                Check::new(
                    host,
                    State::Gap,
                    format!(
                        "{origin} uses localhost, but the listener binds to {}. Start it with \
                         --bind 127.0.0.1 or --bind ::1 to serve a standard localhost address.",
                        listed(&addresses)
                    ),
                    None,
                )
                .with_addresses(&addresses),
            )
        })
        .collect()
}

/// `command`, which starts an instance, with `--portal-port` when the portal at `url` isn't on the
/// default port, so the instance it starts answers where status looked.
fn start_remedy(command: &str, url: &str) -> Remedy {
    let default = Portal::parse(DEFAULT_PORTAL).map(|portal| portal.port);
    Remedy::Run(match Portal::parse(url).map(|portal| portal.port) {
        Some(port) if Some(port) != default => format!("{command} --portal-port {port}"),
        _ => command.to_owned(),
    })
}

/// The instance check for the portal at `url`, with the readiness report the instance gives when
/// it answers with one.
fn instance(url: &str, hosts: &[Host], streams: &[(Host, &str)]) -> (Check, Option<Report>) {
    let pass = "pass --portal with the portal address 'azure-double start' prints";
    let (why, in_use) = match Portal::parse(url).map(|portal| instance_status(&portal)) {
        Some(Ok(status)) => {
            return match readiness(&status, hosts, streams) {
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
        Some(Err(NoStatus::Unreachable(error))) => (
            format!("No Azure Double instance answers at {url} ({error})."),
            false,
        ),
        Some(Err(NoStatus::NoAnswer(error))) => (
            format!(
                "Something at {url} accepted the connection but didn't answer as Azure Double \
                 does ({error})."
            ),
            true,
        ),
        Some(Err(NoStatus::NotAzureDouble(code))) => (
            format!("{url} didn't answer as Azure Double's portal does (status {code})."),
            true,
        ),
        None => (format!("{url} isn't a loopback http:// address."), false),
    };
    let check = if in_use {
        // A start command for a port another program uses usually fails, so the check names none.
        let detail = format!(
            "{why} Stop the program that uses that port, then start Azure Double, or start it on \
             another port with --portal-port. To check an instance on another port, {pass}."
        );
        Check::new("instance", State::Gap, detail, None)
    } else {
        Check::gap(
            "instance",
            format!("{why} Start one, or {pass}."),
            start_remedy(START, url),
        )
    };
    (check, None)
}

/// The readiness report in `status`, an answer from `/api/status`, or why it isn't one: it must
/// say it's ready, whether it serves the default or Azure Double's own cloud, the origin of each
/// running host, the portal among them, and under Azure Double's own cloud the cloud's name.
fn readiness(status: &Value, hosts: &[Host], streams: &[(Host, &str)]) -> Result<Report, String> {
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
                && endpoints.iter().all(|(host, origin)| {
                    origin.as_str().is_some_and(|origin| {
                        is_origin(host, origin, streams)
                            || (!hosts.iter().any(|known| known.name() == host)
                                && is_listener_origin(origin))
                    })
                })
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
        binds: status["bindAddresses"].clone(),
        cloud,
    })
}

/// Whether `origin` is an origin of `host` as `start` reports one: a scheme, a name, a port, and an
/// optional trailing slash. The scheme is one that [`uses_tls`] knows for the host. Only `http` and
/// `https` have a default port, which can be left out.
fn is_origin(host: &str, origin: &str, streams: &[(Host, &str)]) -> bool {
    let (scheme, name, port) = origin_parts(origin);
    let bare = origin.strip_suffix('/').unwrap_or(origin);
    let default = match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    };
    uses_tls(host, scheme, streams).is_some()
        && !name.is_empty()
        && (bare == format!("{scheme}://{name}:{port}")
            || (default == Some(port) && bare == format!("{scheme}://{name}")))
}

/// Whether `origin` is a scheme, a name, a port, and an optional trailing slash, as a stream
/// listener that this `azure-double` doesn't know can report. The scheme follows the rule a
/// provider's stream scheme follows.
fn is_listener_origin(origin: &str) -> bool {
    let (scheme, name, port) = origin_parts(origin);
    let bare = origin.strip_suffix('/').unwrap_or(origin);
    Protocol::is_stream_scheme(scheme)
        && !name.is_empty()
        && bare == format!("{scheme}://{name}:{port}")
}

/// An unknown check for each host in `endpoints` that this `azure-double` doesn't know, as a
/// newer Azure Double may run, since `status` can't tell what a client needs to reach it.
fn unknown_endpoints(endpoints: &Value, hosts: &[Host]) -> Vec<Check> {
    endpoints
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(host, _)| !hosts.iter().any(|known| known.name() == host.as_str()))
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

/// Whether `address` is on this machine: a loopback address, as itself or mapped into IPv6.
fn on_machine(address: IpAddr) -> bool {
    address.to_canonical().is_loopback()
}

/// The address `name`, an origin's name, gives, without brackets, or `None` for a name.
fn origin_address(name: &str) -> Option<IpAddr> {
    name.strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(name)
        .parse()
        .ok()
}

/// An unknown check for each host in `endpoints` that the instance reports at an address that
/// isn't loopback, which a client would leave this machine to reach and `status` doesn't check.
fn off_machine_addresses(endpoints: &Value) -> Vec<Check> {
    endpoints
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(host, origin)| {
            let origin = origin.as_str()?;
            let address = origin_address(origin_parts(origin).1)?;
            (!on_machine(address)).then(|| {
                Check::unknown(
                    host,
                    format!(
                        "The instance reports {host} at {origin}, whose address {address} isn't \
                         loopback, so a client would leave this machine to reach it. Status \
                         checks only this machine and doesn't connect there."
                    ),
                    None,
                )
            })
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
            Some(Remedy::MapName {
                name,
                remove,
                add,
                file,
                files_first,
            }) => {
                let mut lines = Vec::new();
                if !remove.is_empty() {
                    lines.push(format!(
                        "Remove: entries in {file} that map {name} to {}",
                        listed(remove)
                    ));
                }
                if let Some(line) = add {
                    let each = if name.starts_with(ANY_NAME) {
                        ", one line for each name"
                    } else {
                        ""
                    };
                    lines.push(format!("Add: {line} to {file}{each}"));
                }
                if *files_first {
                    lines.push(format!("Set: {FILES_FIRST} in {RESOLVER_FILE}"));
                }
                lines
            }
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
            Remedy::Run(command.to_owned()),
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
            Remedy::Run(command.to_owned()),
        ),
        RootTrust::Unchecked(fingerprint) => Check::unknown(
            name,
            format!(
                "Azure Double doesn't read this system's trust store, so it can't tell whether \
                 it holds the installation root {fingerprint}. If clients refuse Azure Double's \
                 HTTPS certificates, trust it for this user."
            ),
            Some(Remedy::Run(command.to_owned())),
        ),
        RootTrust::Unknown(why) => Check::unknown(name, why, None),
    }
}

/// Whether each TLS listener in `report` presents a certificate that chains to the
/// installation root, which root trust puts in the system trust store. A listener can present
/// another certificate, such as one `start --host-certificate` names, which clients that trust
/// only the installation root refuse. It sends each listener the name a client sends: its
/// origin's name, a name under a wildcard, and under the default a vault name to the Key Vault
/// listener. `None` when there's no installation root, which the root trust check reports.
fn served_certificates(
    environment: &Environment,
    report: &Report,
    hosts: &[Host],
    streams: &[(Host, &str)],
    names: &[Check],
) -> Option<Check> {
    let root = InstallationRoot::load(&state_directory(environment)?).ok()??;
    let mut targets = Vec::new();
    let mut add = |name: String, port: u16, addresses| {
        let target = (name, port, addresses);
        if !targets.contains(&target) {
            targets.push(target);
        }
    };
    for host in hosts {
        let Some(origin) = report.endpoints[host.name()].as_str() else {
            continue;
        };
        let (scheme, name, port) = origin_parts(origin);
        if uses_tls(host.name(), scheme, streams) != Some(true) {
            continue;
        }
        let binds = report.binds.get(host.name());
        let sni = server_name(name);
        let addresses = if host.is_dedicated() {
            resolved_probe(name, port, binds, names)
        } else {
            None
        };
        let addresses = addresses.or_else(|| connect_addresses(&sni, port, binds));
        add(sni, port, addresses);
        if *host == Host::KeyVault && name.eq_ignore_ascii_case("localhost") {
            let vault = vault_host(&report.cloud, WILDCARD_LABEL);
            let addresses = connect_addresses(&vault, port, binds);
            add(vault, port, addresses);
        }
    }
    let mut verified = Vec::new();
    let mut refused = Vec::new();
    let mut elsewhere = Vec::new();
    for (name, port, addresses) in &targets {
        let Some(addresses) = addresses else {
            elsewhere.push(format!("{name} on port {port}"));
            continue;
        };
        match verify_served_chain(root.certificate_der(), addresses, name, HANDSHAKE_LIMIT) {
            Ok(()) => verified.push(format!("{name} on port {port}")),
            Err(error) => refused.push(format!("{name} on port {port}: {error}")),
        }
    }
    let fingerprint = root.fingerprint();
    let name = "served certificates";
    Some(if refused.is_empty() && elsewhere.is_empty() {
        Check::ready(
            name,
            format!(
                "Each TLS listener presents a certificate that chains to the installation root \
                 {fingerprint}: {}.",
                verified.join(", ")
            ),
        )
    } else {
        let mut why = Vec::new();
        if !refused.is_empty() {
            why.push(format!(
                "A handshake that trusts only the installation root {fingerprint} failed for {}. \
                 A listener that presents a certificate that doesn't chain to that root, such as \
                 one 'azure-double start --host-certificate' names, may present one clients here \
                 don't trust, so status can't tell whether they reach it.",
                refused.join("; ")
            ));
        }
        if !elsewhere.is_empty() {
            why.push(format!(
                "For {}, the origin's address isn't loopback or the listener has no loopback \
                 bind address. Status checks only this machine and doesn't connect there.",
                elsewhere.join(", ")
            ));
        }
        Check::unknown(name, why.join(" "), None)
    })
}

/// Named probes can leave the standard loopback addresses only after the name check
/// confirms the hosts-file addresses and the listener serves them all.
fn resolved_probe(
    name: &str,
    port: u16,
    binds: Option<&Value>,
    names: &[Check],
) -> Option<Vec<SocketAddr>> {
    let binds = bind_addresses(Some(binds?));
    let addresses = names
        .iter()
        .filter(|check| {
            check.name == name && check.state == State::Ready && check.resolver.is_none()
        })
        .filter_map(|check| check.addresses.as_deref())
        .find(|addresses| {
            !addresses.is_empty()
                && addresses
                    .iter()
                    .all(|&ip| on_machine(ip) && accepts_address(&binds, ip))
        })?;
    Some(
        addresses
            .iter()
            .map(|&ip| SocketAddr::new(ip, port))
            .collect(),
    )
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

fn bind_addresses(binds: Option<&Value>) -> Vec<IpAddr> {
    match binds {
        Some(value) => value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|ip| ip.as_str()?.parse().ok())
            .collect(),
        None => vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()],
    }
}

/// For an IP origin, probe that address when it's loopback. Use reported bind addresses only
/// for localhost, whose reachability is checked separately. Other names keep the legacy
/// probe on the standard loopback addresses.
fn connect_addresses(name: &str, port: u16, binds: Option<&Value>) -> Option<Vec<SocketAddr>> {
    if let Ok(address) = name.parse::<IpAddr>() {
        return on_machine(address).then(|| vec![SocketAddr::new(address, port)]);
    }
    let binds = binds.filter(|_| name.eq_ignore_ascii_case("localhost"));
    let addresses: Vec<_> = bind_addresses(binds)
        .into_iter()
        .map(reached_at)
        .filter(|address| on_machine(*address))
        .map(|address| SocketAddr::new(address, port))
        .collect();
    (!addresses.is_empty()).then_some(addresses)
}

/// Each name in `endpoints`, the running hosts' origins from `/api/status`, that a client must
/// resolve, in the order `start` lists the hosts. `localhost` and IP addresses need no lookup.
/// When Key Vault runs, `vaults`, the vault names, follows its origin's name. A name that several
/// hosts serve comes once, for the dedicated listener if there is one. The vault names also stay
/// with Key Vault, because its listener and a dedicated one can have different bind addresses.
fn served_names(endpoints: &Value, vaults: Option<&str>, hosts: &[Host]) -> Vec<(Host, String)> {
    let mut names: Vec<(Host, String)> = Vec::new();
    let mut add = |host: Host, name: &str| {
        let separate = |other: Host| {
            vaults == Some(name)
                && (host == Host::KeyVault && other.is_dedicated()
                    || host.is_dedicated() && other == Host::KeyVault)
        };
        if let Some((previous, _)) = names
            .iter_mut()
            .find(|(other, served)| served == name && !separate(*other))
        {
            if host.is_dedicated() {
                *previous = host;
            }
        } else {
            names.push((host, name.to_owned()));
        }
    };
    for host in hosts {
        let Some(origin) = endpoints[host.name()].as_str() else {
            continue;
        };
        let (_, name, _) = origin_parts(origin);
        let address = origin_address(name).is_some();
        if !(name.eq_ignore_ascii_case("localhost") || address) {
            add(*host, name);
        }
        if let (Host::KeyVault, Some(vaults)) = (host, vaults) {
            add(*host, vaults);
        }
    }
    names
}

/// What a source's lookup gives, as nsswitch.conf(5) names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Success,
    NotFound,
    Unavail,
    TryAgain,
}

impl Status {
    const ALL: [Self; 4] = [Self::Success, Self::NotFound, Self::Unavail, Self::TryAgain];

    /// The status `name` names, in any case, as glibc reads it.
    fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|status| status.name().eq_ignore_ascii_case(name))
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::NotFound => "NOTFOUND",
            Self::Unavail => "UNAVAIL",
            Self::TryAgain => "TRYAGAIN",
        }
    }
}

/// What glibc does after a source gives a status, as nsswitch.conf(5) names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Return,
    Continue,
    /// Asks the next source too and merges what both find. glibc merges only group entries.
    Merge,
}

impl Action {
    fn parse(name: &str) -> Option<Self> {
        [
            ("return", Self::Return),
            ("continue", Self::Continue),
            ("merge", Self::Merge),
        ]
        .into_iter()
        .find_map(|(action, parsed)| action.eq_ignore_ascii_case(name).then_some(parsed))
    }
}

/// One `/etc/nsswitch.conf` source for a host, with the action that follows each status it can
/// give: `return` after `SUCCESS` and `continue` after any other, unless `[STATUS=ACTION]` after
/// it says otherwise.
#[derive(Debug, PartialEq, Eq)]
struct Source {
    name: String,
    /// The action after each status, in the order of [`Status::ALL`].
    actions: [Action; 4],
}

impl Source {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            actions: [
                Action::Return,
                Action::Continue,
                Action::Continue,
                Action::Continue,
            ],
        }
    }

    fn action(&self, status: Status) -> Action {
        self.actions[status as usize]
    }

    /// Sets the action after `status`, or with `negated` after every other status, as
    /// `[!STATUS=ACTION]` says.
    fn set(&mut self, status: Status, negated: bool, action: Action) {
        for other in Status::ALL {
            if (other == status) != negated {
                self.actions[other as usize] = action;
            }
        }
    }
}

/// How one way a lookup can go, through the sources glibc asks, ends.
#[derive(Debug, PartialEq, Eq)]
enum LookupEnd {
    /// It reaches this source, which can send the lookup off this machine.
    Leaves(String),
    /// It merges what this source finds with the next source's, which glibc doesn't define for
    /// a host.
    Merges(String),
    /// It ends with what this source found, which is loopback.
    Found(String),
    /// It ends without an address.
    Missing,
}

/// What `status` reads to tell how a name resolves on this machine without looking it up.
struct NameSources {
    platform: Platform,
    /// Each name the hosts file lists, in lowercase, with an address it maps the name to, or why
    /// the file can't be read.
    hosts: Result<Vec<(String, IpAddr)>, String>,
    /// Whether the hosts file exists. Without it, glibc's `files` source is unavailable.
    hosts_exist: bool,
    /// On Linux, the sources glibc asks for a host, in order, or why `/etc/nsswitch.conf` can't
    /// be read or glibc can't parse its `hosts` line.
    sources: Result<Vec<Source>, String>,
    /// Whether the sources are glibc's default order, which applies when `/etc/nsswitch.conf`
    /// gives none.
    default_order: bool,
    /// Whether systemd-resolved can answer nss-resolve, as its socket exists. Without it,
    /// nss-resolve is unavailable.
    resolved: bool,
}

impl NameSources {
    fn read(platform: Platform, environment: &Environment) -> Self {
        let hosts = read_optional(&hosts_path(platform, environment));
        let nsswitch = match platform {
            Platform::Linux => read_optional(Path::new(RESOLVER_FILE)),
            Platform::Windows | Platform::MacOs => Ok(None),
        };
        let hosts_exist = !matches!(hosts, Ok(None));
        let mut sources = Self::from_files(
            platform,
            hosts.map(Option::unwrap_or_default),
            nsswitch
                .as_ref()
                .map(Option::as_deref)
                .map_err(Clone::clone),
        );
        sources.hosts_exist = hosts_exist;
        sources.resolved = Path::new(RESOLVED_SOCKET).exists();
        sources
    }

    /// The sources in `hosts`, the hosts file's contents, and `nsswitch`, the contents of
    /// `/etc/nsswitch.conf` when it exists, with systemd-resolved answering nss-resolve.
    fn from_files(
        platform: Platform,
        hosts: Result<String, String>,
        nsswitch: Result<Option<&str>, String>,
    ) -> Self {
        let line = nsswitch.map(|contents| contents.and_then(hosts_line));
        Self {
            platform,
            hosts: hosts.map(|contents| hosts_entries(&contents)),
            hosts_exist: true,
            default_order: matches!(line, Ok(None)),
            sources: line.and_then(|line| sources(line.unwrap_or(GLIBC_DEFAULT_HOSTS))),
            resolved: true,
        }
    }

    /// The statuses `source` can give for `name` on this machine, where `listed` says whether
    /// the hosts file maps `name` to loopback, or `None` when `source` can send the lookup off
    /// it. nss-myhostname, and systemd-resolved through nss-resolve, resolve every name under
    /// `localhost` to loopback, as RFC 6761 reserves them.
    fn statuses(&self, source: &str, name: &str, listed: bool) -> Option<&'static [Status]> {
        Some(match source {
            "files" if listed => &[Status::Success],
            "files" if !self.hosts_exist => &[Status::Unavail],
            "myhostname" if under_localhost(name) => &[Status::Success],
            "files" | "myhostname" => &[Status::NotFound],
            "resolve" if !self.resolved => &[Status::Unavail],
            "resolve" if under_localhost(name) => &[Status::Success],
            // nss-mymachines resolves the names of local containers and virtual machines, and
            // nss-systemd answers no host, but either may be unavailable.
            "mymachines" | "systemd" => &[Status::NotFound, Status::Unavail],
            _ => return None,
        })
    }

    /// How each way a lookup of `name` can go through `order`, from the first source, ends.
    fn lookup_ends(&self, order: &[Source], name: &str, listed: bool) -> Vec<LookupEnd> {
        let mut ends = Vec::new();
        self.walk(order, name, listed, None, &mut ends);
        ends
    }

    /// Follows a lookup of `name` through `order`, after `last`, the status the source before
    /// gave and that source's name, and adds how each way it can go ends to `ends`.
    fn walk(
        &self,
        order: &[Source],
        name: &str,
        listed: bool,
        last: Option<(Status, &str)>,
        ends: &mut Vec<LookupEnd>,
    ) {
        let Some((source, rest)) = order.split_first() else {
            ends.push(match last {
                Some((Status::Success, by)) => LookupEnd::Found(by.to_owned()),
                _ => LookupEnd::Missing,
            });
            return;
        };
        let Some(statuses) = self.statuses(&source.name, name, listed) else {
            ends.push(LookupEnd::Leaves(source.name.clone()));
            return;
        };
        for &status in statuses {
            match (source.action(status), status) {
                (Action::Return, Status::Success) => {
                    ends.push(LookupEnd::Found(source.name.clone()));
                }
                (Action::Return, _) => ends.push(LookupEnd::Missing),
                (Action::Merge, Status::Success) => {
                    ends.push(LookupEnd::Merges(source.name.clone()));
                }
                // glibc acts on merge only after SUCCESS, and asks the next source otherwise.
                (Action::Continue | Action::Merge, _) => {
                    self.walk(rest, name, listed, Some((status, &source.name)), ends);
                }
            }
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

/// The sources in `line`, an `/etc/nsswitch.conf` line after `hosts:`, in order, each with the
/// actions `[STATUS=ACTION]` after it gives, as glibc parses them, or why glibc can't parse the
/// line.
fn sources(line: &str) -> Result<Vec<Source>, String> {
    let unparsed = |what: &str| {
        format!(
            "The hosts line of {RESOLVER_FILE}, \"{}\", has {what}, which glibc can't parse",
            line.trim()
        )
    };
    let mut sources: Vec<Source> = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let end = rest
            .find(|character: char| character.is_whitespace() || character == '[')
            .unwrap_or(rest.len());
        if end == 0 {
            return Err(format!(
                "The hosts line of {RESOLVER_FILE}, \"{}\", has an action list that follows no \
                 source, where glibc stops reading sources",
                line.trim()
            ));
        }
        let mut source = Source::new(&rest[..end]);
        rest = rest[end..].trim_start();
        if let Some(criteria) = rest.strip_prefix('[') {
            let (inside, after) = criteria
                .split_once(']')
                .ok_or_else(|| unparsed("an action list without its closing ]"))?;
            let mut criteria = inside.trim_start();
            loop {
                let (negated, status) = criteria
                    .strip_prefix('!')
                    .map_or((false, criteria), |status| (true, status));
                let end = status
                    .find(|character: char| character.is_whitespace() || character == '=')
                    .unwrap_or(status.len());
                let parsed = Status::parse(&status[..end])
                    .ok_or_else(|| unparsed(&format!("the status \"{}\"", &status[..end])))?;
                let action = status[end..]
                    .trim_start()
                    .strip_prefix('=')
                    .ok_or_else(|| unparsed(&format!("the action list [{inside}]")))?
                    .trim_start();
                let end = action
                    .find(|character: char| character.is_whitespace() || character == '=')
                    .unwrap_or(action.len());
                let parsed_action = Action::parse(&action[..end])
                    .ok_or_else(|| unparsed(&format!("the action \"{}\"", &action[..end])))?;
                source.set(parsed, negated, parsed_action);
                criteria = action[end..].trim_start();
                if criteria.is_empty() {
                    break;
                }
            }
            rest = after.trim_start();
        }
        sources.push(source);
    }
    Ok(sources)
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
    if let Some((other, _)) = matching.iter().find(|(_, address)| !on_machine(*address)) {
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
    } else if addresses.is_empty() {
        format!("{file} doesn't list {name}")
    } else {
        format!("{file} maps {name} to {}", listed(&addresses))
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
    let in_hosts = !wildcard && !addresses.is_empty();
    let ends = sources.lookup_ends(order_sources, name, in_hosts);
    if let Some(LookupEnd::Leaves(source)) =
        ends.iter().find(|end| matches!(end, LookupEnd::Leaves(_)))
    {
        return Check::unknown(
            name,
            format!(
                "{subject}, and a lookup in {order} asks {source}, which can send it off this \
                 machine, so status can't tell how {name} resolves without sending a lookup."
            ),
            Some(missing.clone()),
        )
        .with_addresses(&[]);
    }
    if let Some(LookupEnd::Merges(source)) =
        ends.iter().find(|end| matches!(end, LookupEnd::Merges(_)))
    {
        return Check::unknown(
            name,
            format!(
                "{subject}, and {order} merges what {source} finds with what the next source \
                 finds, which glibc defines only for groups, so status can't tell how {name} \
                 resolves."
            ),
            Some(missing.clone()),
        )
        .with_addresses(&[]);
    }
    let found: Vec<&str> = ends
        .iter()
        .filter_map(|end| match end {
            LookupEnd::Found(source) => Some(source.as_str()),
            _ => None,
        })
        .collect();
    if found.is_empty() {
        return Check::gap(
            name,
            format!("{subject}, and no source in {order} resolves {name} on this machine."),
            missing.clone(),
        )
        .with_addresses(&[]);
    }
    if found.len() < ends.len() {
        return Check::unknown(
            name,
            format!(
                "{subject}, and whether a lookup in {order} resolves {name} depends on whether \
                 a source on this machine is available, so status can't tell how it resolves."
            ),
            Some(missing.clone()),
        )
        .with_addresses(&[]);
    }
    if found.iter().all(|source| *source == "files") {
        return Check::ready(
            name,
            format!(
                "{file} maps {name} to {}, and a lookup in {order} ends there.",
                listed(addresses)
            ),
        )
        .with_addresses(addresses);
    }
    let source = found
        .iter()
        .find(|source| **source != "files")
        .unwrap_or(&found[0]);
    let mut check = Check::ready(
        name,
        format!(
            "{name} resolves to loopback on this machine: a lookup in {order} ends with \
             {source} before any source that can send it off the machine, and {source} \
             resolves every name under localhost to loopback, as RFC 6761 reserves them."
        ),
    )
    .with_addresses(&LOOPBACK);
    check.resolver = Some((*source).to_owned());
    check
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each command that starts an instance keeps a portal port that isn't the default, so the
    /// instance it starts answers where status looked.
    #[test]
    fn a_start_remedy_keeps_a_portal_port_that_is_not_the_default() {
        let command = |remedy: Remedy| match remedy {
            Remedy::Run(command) => command,
            _ => panic!("a command"),
        };
        for url in [
            "http://127.0.0.1:7400/",
            "http://localhost:7400",
            "http://[::1]:7400/",
        ] {
            assert_eq!(command(start_remedy(START, url)), START);
            assert_eq!(command(start_remedy(LOCALHOST, url)), LOCALHOST);
        }
        assert_eq!(
            command(start_remedy(START, "http://127.0.0.1:17400/")),
            "azure-double start --portal-port 17400"
        );
        assert_eq!(
            command(start_remedy(LOCALHOST, "http://[::1]:17400/")),
            "azure-double start --addressing localhost --portal-port 17400"
        );
    }

    const DEFAULT_VAULTS: &str = "*.vault.azure-double.localhost";

    #[test]
    fn name_checks_keep_an_opt_in_listener_when_its_name_does_not_resolve() {
        let name = "example.azure-double.localhost";
        let report = Report {
            named: false,
            endpoints: json!({"example": format!("https://{name}:12345/")}),
            binds: json!({"example": ["127.0.0.2"]}),
            cloud: CloudProfile::public(),
        };
        let check = |hosts, order| {
            let sources = NameSources::from_files(Platform::Linux, Ok(hosts), Ok(Some(order)));
            let checks = name_checks(&report, &sources, &[Host::Named("example")], DEFAULT_PORTAL);
            assert_eq!(checks.len(), 1);
            checks[0].to_json()
        };
        let missing = check(String::new(), "hosts: files");
        assert_eq!(missing["hostsLine"], format!("127.0.0.2 {name}"));
        assert!(missing.get("command").is_none(), "{missing}");
        assert!(missing.get("docs").is_none(), "{missing}");
        let elsewhere = check(format!("192.0.2.1 {name}"), "hosts: files");
        assert_eq!(elsewhere["remove"], name);
        assert_eq!(elsewhere["hostsLine"], format!("127.0.0.2 {name}"));
        assert!(elsewhere.get("command").is_none(), "{elsewhere}");
        let wrong_loopback = check(format!("127.0.0.1 {name}"), "hosts: files");
        assert_eq!(wrong_loopback["state"], "gap");
        assert_eq!(wrong_loopback["remove"], name);
        let replacement = wrong_loopback["hostsLine"]
            .as_str()
            .expect("replacement line");
        assert_eq!(replacement, format!("127.0.0.2 {name}"));
        assert_eq!(
            check(replacement.to_owned(), "hosts: files")["state"],
            "ready"
        );
        let mapped = check(format!("127.0.0.2 {name}"), "hosts: files myhostname");
        assert_eq!(mapped["state"], "ready");
        let dns_first = check(format!("127.0.0.2 {name}"), "hosts: dns files");
        assert_eq!(dns_first["state"], "unknown");
        assert!(dns_first.get("hostsLine").is_none(), "{dns_first}");
        let skipped = check(format!("127.0.0.2 {name}"), "hosts: myhostname files");
        assert_eq!(skipped["state"], "gap", "{skipped}");
        assert!(
            skipped["setting"]
                .as_str()
                .is_some_and(|setting| setting.contains("put files first")),
            "{skipped}"
        );
        assert_eq!(skipped["file"], RESOLVER_FILE, "{skipped}");
        assert!(skipped.get("hostsLine").is_none(), "{skipped}");
        assert!(skipped.get("docs").is_none(), "{skipped}");
        let continued = check(
            format!("127.0.0.2 {name}"),
            "hosts: files [SUCCESS=continue] myhostname",
        );
        assert_eq!(continued["state"], "gap", "{continued}");
        assert_eq!(continued["setting"], FILES_FIRST, "{continued}");
        assert_eq!(
            check(
                format!("127.0.0.2 {name}"),
                "hosts: files [SUCCESS=return] myhostname",
            )["state"],
            "ready"
        );
        let absent = check(String::new(), "hosts: myhostname files");
        assert_eq!(absent["hostsLine"], format!("127.0.0.2 {name}"), "{absent}");
        assert_eq!(absent["setting"], FILES_FIRST, "{absent}");
        assert!(absent.get("remove").is_none(), "{absent}");
        let conflicting = check(format!("127.0.0.1 {name}"), "hosts: myhostname files");
        assert_eq!(conflicting["remove"], name, "{conflicting}");
        assert_eq!(conflicting["removeAddresses"], json!(["127.0.0.1"]));
        assert_eq!(conflicting["hostsLine"], format!("127.0.0.2 {name}"));
        assert_eq!(conflicting["file"], "/etc/hosts");
        assert_eq!(conflicting["setting"], FILES_FIRST);
        assert_eq!(conflicting["resolverFile"], RESOLVER_FILE);
        let mixed = check(
            format!("127.0.0.1 {name}\n127.0.0.2 {name}"),
            "hosts: files myhostname",
        );
        assert_eq!(mixed["state"], "gap", "{mixed}");
        assert_eq!(mixed["addresses"], json!(["127.0.0.1", "127.0.0.2"]));
        assert_eq!(mixed["remove"], name, "{mixed}");
        assert!(mixed.get("hostsLine").is_none(), "{mixed}");
    }

    const PARENT: &str = "service-bus.azure-double.localhost";

    fn wildcard_check(
        platform: Platform,
        hosts: &str,
        order: Option<&str>,
        binds: &Value,
    ) -> Check {
        let sources = NameSources::from_files(platform, Ok(hosts.to_owned()), Ok(order));
        dedicated_check(&format!("*.{PARENT}"), &sources, binds)
    }

    #[test]
    fn following_the_remedy_for_a_wildcard_makes_it_ready() {
        for (platform, order, binds) in [
            (Platform::MacOs, None, json!(["127.0.0.1"])),
            (Platform::Windows, None, json!(["127.0.0.1"])),
            (Platform::Linux, Some("hosts: files"), json!(["127.0.0.1"])),
            (
                Platform::Linux,
                Some("hosts: files dns"),
                json!(["127.0.0.1"]),
            ),
            (Platform::Linux, None, json!(["127.0.0.1"])),
            (
                Platform::Linux,
                Some("hosts: files myhostname dns"),
                json!(["127.0.0.1"]),
            ),
        ] {
            let missing = wildcard_check(platform, "", order, &binds);
            let report = missing.to_json();
            assert_ne!(report["state"], "ready", "{report}");
            let line = format!("127.0.0.1 <name>.{PARENT}");
            assert_eq!(report["hostsLine"], line, "{report}");
            let text = to_text(&[missing]);
            let file = hosts_file(platform);
            assert!(
                text.contains(&format!("Add: {line} to {file}, one line for each name")),
                "{text}"
            );
            let added = line.replace("<name>", "orders");
            let order = if report["setting"] == FILES_FIRST {
                Some("hosts: files myhostname dns")
            } else {
                order
            };
            let ready = wildcard_check(platform, &added, order, &binds).to_json();
            assert_eq!(ready["state"], "ready", "{ready}");
            assert_eq!(ready["name"], format!("*.{PARENT}"));
            assert_eq!(ready["addresses"], json!(["127.0.0.1"]));
        }
    }

    #[test]
    fn a_listener_with_the_vault_wildcard_is_checked_at_its_own_addresses() {
        let listener = Host::Named("example");
        let origin = format!("https://{DEFAULT_VAULTS}:12345/");
        let sources = NameSources::from_files(
            Platform::Linux,
            Ok("127.0.0.2 orders.vault.azure-double.localhost".to_owned()),
            Ok(Some("hosts: files myhostname dns")),
        );
        let checks = |endpoints: Value, hosts: &[Host]| {
            let report = Report {
                named: false,
                endpoints,
                binds: json!({"example": ["127.0.0.1"], "keyVault": ["127.0.0.1", "::1"]}),
                cloud: CloudProfile::public(),
            };
            name_checks(&report, &sources, hosts, DEFAULT_PORTAL)
                .iter()
                .map(Check::to_json)
                .collect::<Vec<_>>()
        };
        let gap = |check: &Value| {
            assert_eq!(check["name"], DEFAULT_VAULTS, "{check}");
            assert_eq!(check["state"], "gap", "{check}");
            assert_eq!(
                check["hostsLine"], "127.0.0.1 orders.vault.azure-double.localhost",
                "{check}"
            );
        };

        let alone = checks(json!({"example": origin}), &[listener]);
        assert_eq!(alone.len(), 1, "{alone:?}");
        gap(&alone[0]);

        let vaults = checks(
            json!({"keyVault": "https://localhost:7404/"}),
            &[Host::KeyVault],
        );
        assert_eq!(vaults.len(), 1, "{vaults:?}");
        let endpoints = json!({"example": origin, "keyVault": "https://localhost:7404/"});
        for hosts in [[Host::KeyVault, listener], [listener, Host::KeyVault]] {
            let both = checks(endpoints.clone(), &hosts);
            assert_eq!(both.len(), 2, "{both:?}");
            let at = usize::from(hosts[0] == Host::KeyVault);
            gap(&both[at]);
            assert_eq!(both[1 - at], vaults[0], "Key Vault keeps its own check");
        }
    }

    #[test]
    fn a_wildcard_is_ready_without_a_line_when_the_resolver_serves_every_name() {
        let both = json!(["127.0.0.1", "::1"]);
        let order = Some("hosts: files myhostname dns");
        let check = wildcard_check(Platform::Linux, "", order, &both);
        assert_eq!(check.state, State::Ready, "{check:?}");
    }

    #[test]
    fn a_ready_wildcard_does_not_credit_a_hosts_entry_that_another_source_overrides() {
        let binds = json!(["127.0.0.1", "::1"]);
        let hosts = format!("127.0.0.2 orders.{PARENT}");
        let order = Some("hosts: myhostname files");
        let check = wildcard_check(Platform::Linux, &hosts, order, &binds).to_json();
        assert_eq!(check["state"], "ready", "{check}");
        assert_eq!(check["addresses"], json!(["127.0.0.1", "::1"]), "{check}");
        let reached = format!("These names reach the listener: orders.{PARENT}.");
        assert!(
            check["detail"]
                .as_str()
                .is_some_and(|text| text.starts_with(&reached)),
            "{check}"
        );
    }

    #[test]
    fn a_name_listed_under_a_wildcard_must_reach_the_listener() {
        for (platform, order) in [
            (Platform::MacOs, None),
            (Platform::Windows, None),
            (Platform::Linux, Some("hosts: files myhostname dns")),
        ] {
            let binds = json!(["127.0.0.1", "::1"]);
            let hosts = format!("127.0.0.1 alpha.{PARENT}\n127.0.0.2 orders.{PARENT}");
            let check = wildcard_check(platform, &hosts, order, &binds).to_json();
            let orders = format!("orders.{PARENT}");
            assert_eq!(check["state"], "gap", "{check}");
            assert!(
                check["detail"]
                    .as_str()
                    .is_some_and(|text| text.contains(&orders)),
                "{check}"
            );
            assert_eq!(check["remove"], orders, "{check}");
            assert_eq!(check["removeAddresses"], json!(["127.0.0.2"]));
            assert_eq!(check["hostsLine"], format!("127.0.0.1 {orders}"));
        }
    }

    /// Applies each change that the JSON report `check` names to the hosts file `hosts` and the
    /// resolver order `nsswitch`, and nothing else.
    fn apply(check: &Value, hosts: &str, nsswitch: Option<&str>) -> (String, Option<String>) {
        let removed: Vec<&str> = check["removeAddresses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut lines: Vec<&str> = hosts
            .lines()
            .filter(|line| !removed.iter().any(|ip| line.starts_with(&format!("{ip} "))))
            .collect();
        lines.extend(check["hostsLine"].as_str());
        let nsswitch = if check["setting"] == FILES_FIRST {
            Some("hosts: files myhostname dns".to_owned())
        } else {
            nsswitch.map(str::to_owned)
        };
        (lines.join("\n"), nsswitch)
    }

    #[test]
    fn the_structured_remedy_alone_makes_a_dedicated_name_ready() {
        let name = "queue.azure-double.localhost";
        let right = format!("127.0.0.2 {name}");
        let wrong = format!("127.0.0.1 {name}");
        let elsewhere = format!("192.0.2.1 {name}");
        let mixed = format!("{wrong}\n{right}");
        // Each order, with whether it lets the hosts file answer first.
        let orders = [
            (Some("hosts: files"), true),
            (Some("hosts: files myhostname"), true),
            (Some("hosts: files dns"), true),
            (Some("hosts: myhostname files"), false),
            (Some("hosts: files [SUCCESS=continue] myhostname"), false),
            (Some("hosts: files [SUCCESS=merge] dns"), false),
            (Some("hosts: dns files"), false),
            (Some("hosts: myhostname"), false),
            (None, true),
        ];
        // Each hosts file, with the address to remove and whether a line is missing.
        let files = [
            ("", None, true),
            (right.as_str(), None, false),
            (wrong.as_str(), Some("127.0.0.1"), true),
            (elsewhere.as_str(), Some("192.0.2.1"), true),
            (mixed.as_str(), Some("127.0.0.1"), false),
        ];
        let binds = json!(["127.0.0.2"]);
        for (order, files_first) in orders {
            for (hosts, removed, missing) in files {
                let check = dedicated_name_check(name, &linux(order, hosts), &binds);
                let report = check.to_json();
                let case = format!("{order:?} with {hosts:?}: {report}");
                let changes = removed.is_some() || missing;
                assert_eq!(
                    check.state == State::Ready,
                    files_first && !changes,
                    "{case}"
                );
                assert_eq!(report["removeAddresses"][0].as_str(), removed, "{case}");
                assert_eq!(report.get("remove").is_some(), removed.is_some(), "{case}");
                assert_eq!(report.get("hostsLine").is_some(), missing, "{case}");
                assert_eq!(report.get("setting").is_some(), !files_first, "{case}");
                assert_eq!(
                    report.get("resolverFile").is_some(),
                    changes && !files_first,
                    "{case}"
                );
                let text = to_text(&[check]);
                assert_eq!(text.contains("Remove: "), removed.is_some(), "{text}");
                assert_eq!(text.contains("Add: "), missing, "{text}");
                assert_eq!(text.contains("Set: "), !files_first, "{text}");
                let (hosts, order) = apply(&report, hosts, order);
                let fixed = dedicated_name_check(name, &linux(order.as_deref(), &hosts), &binds);
                assert_eq!(fixed.state, State::Ready, "{case}, then {fixed:?}");
                assert_eq!(fixed.remedy, None, "{case}");
            }
        }
    }

    #[test]
    fn an_order_glibc_cannot_parse_gets_only_the_hosts_file_changes() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["127.0.0.2"]);
        let order = Some("hosts: files [SUCCESS");
        let right = format!("127.0.0.2 {name}");
        let check = |hosts: &str| dedicated_name_check(name, &linux(order, hosts), &binds);
        let mapped = check(&right);
        assert_eq!(mapped.state, State::Unknown);
        assert_eq!(mapped.remedy, None);
        let missing = check("").to_json();
        assert_eq!(missing["state"], "unknown", "{missing}");
        assert_eq!(missing["hostsLine"], right, "{missing}");
        assert!(missing.get("setting").is_none(), "{missing}");
        let elsewhere = check(&format!("192.0.2.1 {name}")).to_json();
        assert_eq!(elsewhere["state"], "gap", "{elsewhere}");
        assert_eq!(
            elsewhere["removeAddresses"],
            json!(["192.0.2.1"]),
            "{elsewhere}"
        );
        assert_eq!(elsewhere["hostsLine"], right, "{elsewhere}");
        assert!(elsewhere.get("setting").is_none(), "{elsewhere}");
        assert!(
            elsewhere["detail"]
                .as_str()
                .unwrap()
                .contains(RESOLVER_FILE),
            "{elsewhere}"
        );
        let unreadable = NameSources::from_files(
            Platform::Linux,
            Err("Cannot read /etc/hosts".to_owned()),
            Ok(Some("hosts: dns files")),
        );
        let unreadable = dedicated_name_check(name, &unreadable, &binds);
        assert_eq!(unreadable.state, State::Unknown);
        assert_eq!(unreadable.remedy, None);
    }

    #[test]
    fn a_missing_hosts_file_needs_only_the_line_when_linux_asks_files_first() {
        let name = "queue.azure-double.localhost";
        let mut sources = linux(Some("hosts: files [UNAVAIL=return] dns"), "");
        sources.hosts_exist = false;
        let check = dedicated_name_check(name, &sources, &json!(["127.0.0.2"])).to_json();
        assert_eq!(check["state"], "gap", "{check}");
        assert_eq!(check["hostsLine"], format!("127.0.0.2 {name}"), "{check}");
        assert!(check.get("setting").is_none(), "{check}");
    }

    #[test]
    fn a_dedicated_listener_must_serve_the_address_an_ipv4_client_uses() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["127.0.0.2"]);
        let sources = linux(Some("hosts: myhostname"), "");
        let check = dedicated_name_check(name, &sources, &binds).to_json();
        assert_eq!(check["state"], "gap", "{check}");
        assert!(
            check["detail"].as_str().unwrap().contains("127.0.0.1"),
            "{check}"
        );
        assert_eq!(check["setting"], FILES_FIRST);
        let hosts = format!("127.0.0.2 {name}");
        let corrected = linux(Some("hosts: files myhostname"), &hosts);
        assert_eq!(
            dedicated_name_check(name, &corrected, &binds).state,
            State::Ready
        );
    }

    #[test]
    fn an_ipv6_only_listener_is_not_ready_for_ipv4_only_lookups() {
        let name = "queue.azure-double.localhost";
        for hosts in ["::1", "::ffff:127.0.0.1", "127.0.0.1"] {
            let hosts = format!("{hosts} {name}");
            for binds in [json!(["::1"]), json!(["::"])] {
                let check = |binds| {
                    let sources = linux(Some("hosts: files [SUCCESS=return] myhostname"), &hosts);
                    dedicated_name_check(name, &sources, binds).to_json()
                };
                let report = check(&binds);
                assert_eq!(report["state"], "gap", "{hosts}: {report}");
                assert!(
                    report["detail"]
                        .as_str()
                        .is_some_and(|text| text.contains("Also give --bind 127.0.0.1")),
                    "{report}"
                );
                // Every entry works once the listener has the IPv4 address too.
                let fixed = check(&json!([binds[0], "127.0.0.1"]));
                assert_eq!(fixed["state"], "ready", "{hosts}: {fixed}");
            }
        }
    }

    #[test]
    fn an_ipv6_hosts_entry_needs_the_ipv4_address_glibc_gives_for_it() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["::1", "127.0.0.2"]);
        let sources = linux(Some("hosts: files myhostname"), &format!("::1 {name}"));
        let check = dedicated_name_check(name, &sources, &binds).to_json();
        assert_eq!(check["state"], "gap", "{check}");
        assert_eq!(check["removeAddresses"], json!(["::1"]), "{check}");
        let right = format!("127.0.0.2 {name}");
        assert_eq!(check["hostsLine"], right, "{check}");
        let fixed = linux(Some("hosts: files myhostname"), &right);
        assert_eq!(
            dedicated_name_check(name, &fixed, &binds).state,
            State::Ready
        );
    }

    #[test]
    fn an_ipv4_mapped_hosts_entry_reaches_the_ipv4_listener() {
        let name = "queue.azure-double.localhost";
        let mapped = format!("::ffff:127.0.0.2 {name}");
        let sources = linux(Some("hosts: files myhostname"), &mapped);
        let check = dedicated_name_check(name, &sources, &json!(["127.0.0.2"])).to_json();
        assert_eq!(check["state"], "ready", "{check}");
        assert_eq!(check["addresses"], json!(["::ffff:127.0.0.2"]), "{check}");
        let other = dedicated_name_check(name, &sources, &json!(["127.0.0.1"])).to_json();
        assert_eq!(other["state"], "gap", "{other}");
        assert_eq!(other["removeAddresses"], json!(["::ffff:127.0.0.2"]));
        let ipv6 = dedicated_name_check(name, &sources, &json!(["::1"])).to_json();
        assert_eq!(ipv6["state"], "gap", "{ipv6}");
    }

    #[test]
    fn status_cannot_tell_ipv4_only_lookups_from_an_ipv6_entry_off_linux() {
        let name = "queue.azure-double.localhost";
        let both = json!(["::1", "127.0.0.1"]);
        for platform in [Platform::Windows, Platform::MacOs] {
            let check = |hosts: &str, binds| {
                let mut sources = linux(None, hosts);
                sources.platform = platform;
                dedicated_name_check(name, &sources, binds).to_json()
            };
            let ipv6 = format!("::1 {name}");
            let report = check(&ipv6, &both);
            assert_eq!(report["state"], "unknown", "{report}");
            let line = format!("127.0.0.1 {name}");
            assert_eq!(report["hostsLine"], line, "{report}");
            let fixed = check(&format!("{ipv6}\n{line}"), &both);
            assert_eq!(fixed["state"], "ready", "{fixed}");
            let only = check(&ipv6, &json!(["::1"]));
            assert_eq!(only["state"], "unknown", "{only}");
        }
    }

    #[test]
    fn the_resolver_must_keep_an_existing_working_hosts_mapping() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["127.0.0.2"]);
        let hosts = format!("127.0.0.2 {name}");
        let mut sources = linux(
            Some("hosts: files [SUCCESS=continue] resolve [UNAVAIL=return]"),
            &hosts,
        );
        sources.resolved = false;
        let check = dedicated_name_check(name, &sources, &binds).to_json();
        assert_eq!(check["state"], "gap", "{check}");
        assert_eq!(check["setting"], FILES_FIRST, "{check}");
        assert_eq!(check["file"], RESOLVER_FILE);
        assert!(check.get("hostsLine").is_none(), "{check}");
        let fixed = linux(
            Some("hosts: files [SUCCESS=return] resolve [UNAVAIL=return]"),
            &hosts,
        );
        assert_eq!(
            dedicated_name_check(name, &fixed, &binds).state,
            State::Ready
        );
    }

    #[test]
    fn fixing_a_skipped_mixed_hosts_mapping_requires_both_changes() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["127.0.0.2"]);
        let wrong = format!("127.0.0.1 {name}");
        let correct = format!("127.0.0.2 {name}");
        let mixed = format!("{wrong}\n{correct}");
        let check = |order, hosts| {
            let mut sources = linux(Some(order), hosts);
            sources.resolved = false;
            dedicated_name_check(name, &sources, &binds)
        };
        let skips = "hosts: files [SUCCESS=continue] resolve [UNAVAIL=return]";
        let keeps = "hosts: files [SUCCESS=return] resolve [UNAVAIL=return]";
        let initial = check(skips, &mixed);
        let report = initial.to_json();
        assert_eq!(report["state"], "gap", "{report}");
        assert_eq!(report["remove"], name, "{report}");
        assert_eq!(report["removeAddresses"], json!(["127.0.0.1"]));
        assert_eq!(report["file"], "/etc/hosts");
        assert_eq!(report["setting"], FILES_FIRST);
        assert_eq!(report["resolverFile"], RESOLVER_FILE);
        assert!(report.get("hostsLine").is_none(), "{report}");
        let text = to_text(&[initial]);
        assert!(
            text.contains(&format!(
                "Remove: entries in /etc/hosts that map {name} to 127.0.0.1"
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!("Set: {FILES_FIRST} in {RESOLVER_FILE}")),
            "{text}"
        );
        assert_eq!(check(keeps, &mixed).state, State::Gap);
        assert_eq!(check(skips, &correct).state, State::Gap);
        assert_eq!(check(keeps, &correct).state, State::Ready);
        let missing = check(skips, &wrong).to_json();
        assert_eq!(missing["remove"], name, "{missing}");
        assert_eq!(missing["hostsLine"], correct, "{missing}");
        assert_eq!(missing["setting"], FILES_FIRST, "{missing}");
        let mut sources = linux(Some(skips), &mixed);
        sources.resolved = false;
        let reversed = dedicated_name_check(name, &sources, &json!(["127.0.0.1"])).to_json();
        assert_eq!(reversed["removeAddresses"], json!(["127.0.0.2"]));
    }

    #[test]
    fn a_named_certificate_probe_uses_only_confirmed_addresses() {
        let name = "queue.azure-double.localhost";
        let binds = json!(["0.0.0.0", "::1"]);
        let probe = |hosts, order| {
            let sources = linux(Some(order), hosts);
            let check = dedicated_name_check(name, &sources, &binds);
            resolved_probe(name, 7443, Some(&binds), &[check])
        };
        let mapped = "127.0.0.2 queue.azure-double.localhost";
        assert_eq!(
            probe(mapped, "hosts: files myhostname"),
            Some(vec!["127.0.0.2:7443".parse().expect("an address")])
        );
        assert_eq!(probe(mapped, "hosts: dns files"), None);
        assert_eq!(probe(mapped, "hosts: myhostname files"), None);
        assert_eq!(
            probe(
                "127.0.0.2 queue.azure-double.localhost\n192.0.2.1 queue.azure-double.localhost",
                "hosts: files"
            ),
            None
        );
    }

    #[test]
    fn a_certificate_probe_uses_the_check_that_its_listener_serves() {
        let name = "queue.azure-double.localhost";
        let check = |address: &str| {
            let sources = linux(Some("hosts: files"), &format!("{address} {name}"));
            dedicated_name_check(name, &sources, &json!([address]))
        };
        let binds = json!(["127.0.0.2"]);
        for order in [["127.0.0.1", "127.0.0.2"], ["127.0.0.2", "127.0.0.1"]] {
            let checks = order.map(check);
            assert_eq!(
                resolved_probe(name, 7443, Some(&binds), &checks),
                Some(vec!["127.0.0.2:7443".parse().expect("an address")])
            );
        }
    }

    #[test]
    fn the_text_report_explains_how_to_replace_a_wrong_hosts_entry() {
        let name = "queue.azure-double.localhost";
        let sources = NameSources::from_files(
            Platform::Linux,
            Ok(format!("127.0.0.1 {name}")),
            Ok(Some("hosts: files")),
        );
        let binds = json!(["127.0.0.2"]);
        let check = dedicated_name_check(name, &sources, &binds);
        let output = to_text(&[check]);
        assert!(
            output.contains(&format!("Remove: entries in /etc/hosts that map {name}")),
            "{output}"
        );
        assert!(
            output.contains(&format!("Add: 127.0.0.2 {name} to /etc/hosts")),
            "{output}"
        );
    }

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
        let named = [
            (Host::DevOps, "management.team.localhost".to_owned()),
            (Host::KeyVault, "*.vault.team.localhost".to_owned()),
        ];
        assert_eq!(served_names(&endpoints, Some(&vaults), Host::ALL), named);
        assert_eq!(
            served_names(&endpoints, None, Host::ALL),
            named,
            "the wildcard Key Vault origin gives the same name as the vault names"
        );
        assert_eq!(
            served_names(&Value::Null, Some(&vaults), Host::ALL),
            Vec::new()
        );

        let default = json!({
            "resourceManager": "https://localhost:7401/",
            "keyVault": "https://localhost:7404/",
        });
        assert_eq!(
            served_names(
                &default,
                Some(&vault_host(&CloudProfile::public(), "*")),
                Host::ALL
            ),
            [(Host::KeyVault, DEFAULT_VAULTS.to_owned())],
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
        let report = readiness(&ready, Host::ALL, &[]).expect("a readiness report");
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
            assert!(readiness(&status, Host::ALL, &[]).is_err(), "{status}");
        }

        let named = json!({
            "status": "ready",
            "addressing": "named",
            "cloud": {"name": "team.localhost"},
            "endpoints": {"portal": "http://127.0.0.1:7400/"},
        });
        let report = readiness(&named, Host::ALL, &[]).expect("a readiness report");
        assert!(report.named);
        assert_eq!(vault_host(&report.cloud, "*"), "*.vault.team.localhost");
    }

    #[test]
    fn an_unfamiliar_listener_needs_a_well_formed_scheme() {
        let with = |origin: &str| {
            json!({"status": "ready", "addressing": "localhost",
                   "endpoints": {"portal": "http://127.0.0.1:7400/", "futureCache": origin}})
        };
        for origin in [
            "redis://localhost:6379/",
            "rediss://localhost:6380",
            "amqp2://localhost:1/",
        ] {
            assert!(readiness(&with(origin), Host::ALL, &[]).is_ok(), "{origin}");
        }
        for origin in [
            "not a scheme://localhost:6379/",
            "Redis://localhost:6379/",
            "2redis://localhost:6379/",
            "redis-tls://localhost:6379/",
            "redis://localhost/",
        ] {
            assert!(
                readiness(&with(origin), Host::ALL, &[]).is_err(),
                "{origin}"
            );
        }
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
            assert!(is_origin("keyVault", origin, &[]), "{origin}");
        }
        for origin in [
            "",
            "localhost:7400",
            "ftp://localhost:7400/",
            "https://:7400/",
            "https://localhost:7400/path",
            "https://localhost:port/",
        ] {
            assert!(!is_origin("keyVault", origin, &[]), "{origin}");
        }
    }

    /// The stream listener that the tests declare.
    const AMQP: [(Host, &str); 1] = [(Host::Named("serviceBus"), "amqp")];

    /// Two stream listeners, where the TLS scheme of the first is the plain scheme of the second.
    const OVERLAPPING: [(Host, &str); 2] = [
        (Host::Named("redis"), "redis"),
        (Host::Named("other"), "rediss"),
    ];

    #[test]
    fn a_stream_origin_has_a_declared_scheme_and_a_port() {
        for origin in ["amqp://localhost:5672/", "amqps://localhost:5671"] {
            assert!(is_origin("serviceBus", origin, &AMQP), "{origin}");
            assert!(!is_origin("keyVault", origin, &[]), "{origin}");
        }
        for origin in [
            "amqps://localhost/",
            "amqp://localhost",
            "amqpss://localhost:5671/",
            "amqps://localhost:5671/path",
            "ftp://localhost:7400/",
        ] {
            assert!(!is_origin("serviceBus", origin, &AMQP), "{origin}");
        }
    }

    #[test]
    fn a_listeners_own_declaration_says_whether_its_scheme_uses_tls() {
        for (host, origin, tls) in [
            ("redis", "redis://localhost:6379/", Some(false)),
            ("redis", "rediss://localhost:6379/", Some(true)),
            ("redis", "redisss://localhost:6379/", None),
            ("other", "redis://localhost:6379/", None),
            ("other", "rediss://localhost:6379/", Some(false)),
            ("other", "redisss://localhost:6379/", Some(true)),
            ("redis", "https://localhost:6379/", None),
            ("portal", "https://localhost:6379/", Some(true)),
            ("future", "rediss://localhost:6379/", None),
            ("future", "redis://localhost:6379/", None),
        ] {
            let mut declared = OVERLAPPING;
            for _ in 0..declared.len() {
                let scheme = origin_parts(origin).0;
                assert_eq!(uses_tls(host, scheme, &declared), tls, "{host} {origin}");
                assert_eq!(
                    is_origin(host, origin, &declared),
                    tls.is_some(),
                    "{origin}"
                );
                let endpoints = json!({"portal": "http://127.0.0.1:7400/", host: origin});
                assert_eq!(
                    serves_tls(&endpoints, &declared),
                    tls == Some(true),
                    "{endpoints}"
                );
                declared.reverse();
            }
        }
    }

    #[test]
    fn a_host_this_azure_double_does_not_know_is_unknown() {
        let checks = unknown_endpoints(
            &json!({
                "portal": "http://127.0.0.1:7400/",
                "example": "https://localhost:7409/",
                "futureService": "https://localhost:7499/",
            }),
            &[Host::Portal, Host::Named("example")],
        );
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].name, "futureService");
        assert_eq!(checks[0].state, State::Unknown);
    }

    #[test]
    fn nsswitch_sources_keep_their_order_and_the_action_after_each_status() {
        assert_eq!(
            hosts_line("# hosts: dns\npasswd: files\nhosts:  files myhostname # comment\n"),
            Some("  files myhostname ")
        );
        assert_eq!(hosts_line("passwd: files\n"), None);
        let parsed = sources(
            "files [NOTFOUND=return] mdns4_minimal dns[!UNAVAIL=return] myhostname \
             resolve [ success = Continue  tryagain=MERGE ]",
        )
        .expect("a line glibc parses");
        let names: Vec<_> = parsed.iter().map(|source| source.name.as_str()).collect();
        assert_eq!(
            names,
            ["files", "mdns4_minimal", "dns", "myhostname", "resolve"]
        );
        let actions = |source: &Source| Status::ALL.map(|status| source.action(status));
        let (r, c, m) = (Action::Return, Action::Continue, Action::Merge);
        assert_eq!(actions(&parsed[0]), [r, r, c, c]);
        assert_eq!(actions(&parsed[1]), [r, c, c, c], "the defaults");
        assert_eq!(
            actions(&parsed[2]),
            [r, r, c, r],
            "! sets every status but the one it names"
        );
        assert_eq!(actions(&parsed[4]), [c, c, c, m]);
        let later = sources("files [!SUCCESS=return SUCCESS=continue]").expect("a line");
        assert_eq!(actions(&later[0]), [c, r, r, r], "a later item wins");

        for line in [
            "files [SUCCESS=stop] myhostname",
            "files [FOUND=return] myhostname",
            "files [SUCCESS return] myhostname",
            "files [SUCCESS=return myhostname",
            "files [] myhostname",
            "files [! SUCCESS=return] myhostname",
            "[NOTFOUND=return] files myhostname",
        ] {
            assert!(sources(line).is_err(), "{line}");
        }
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
            Some(vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()])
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
            "glibc's default order asks dns after the hosts file, which can't list every vault"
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
        let fix = Remedy::Run(LOCALHOST.to_owned());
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
            check(None, line).state,
            State::Ready,
            "glibc's default order reads the hosts file first"
        );
        assert_eq!(
            check(None, "").state,
            State::Unknown,
            "glibc's default order then asks dns"
        );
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
        assert_eq!(
            elsewhere.addresses,
            Some(vec![Ipv4Addr::new(10, 0, 0, 1).into()])
        );
    }

    /// A source that finds a name ends the lookup only when the action after `SUCCESS` is
    /// `return`; after `continue`, or `!` that covers `SUCCESS`, the lookup goes on to the next
    /// source, which can send it off the machine.
    #[test]
    fn on_linux_a_lookup_that_continues_after_success_is_not_ended_by_it() {
        let fix = Remedy::Run(LOCALHOST.to_owned());
        let concrete = |nsswitch: &str| {
            name_check(
                "management.team.localhost",
                &linux(Some(nsswitch), "127.0.0.1 management.team.localhost\n"),
                &fix,
                &|_| fix.clone(),
            )
        };
        for nsswitch in [
            "hosts: files [SUCCESS=continue] dns\n",
            "hosts: files [!NOTFOUND=continue] dns\n",
            "hosts: files [success=merge] dns\n",
        ] {
            let check = concrete(nsswitch);
            assert_eq!(check.state, State::Unknown, "{nsswitch}: {}", check.detail);
            assert_eq!(check.remedy, Some(fix.clone()), "{nsswitch}");
        }
        for nsswitch in [
            "hosts: files myhostname [SUCCESS=continue] dns\n",
            "hosts: files resolve [SUCCESS=continue] dns\n",
            "hosts: files resolve [!NOTFOUND=continue] dns\n",
            "hosts: files myhostname [SUCCESS=merge] dns\n",
            "hosts: files myhostname [SUCCESS=merge]\n",
        ] {
            let check = vault_check(&linux(Some(nsswitch), ""));
            assert_eq!(check.state, State::Unknown, "{nsswitch}: {}", check.detail);
            assert_eq!(check.remedy, Some(Remedy::Resolver), "{nsswitch}");
        }
        for nsswitch in [
            "hosts: files [SUCCESS=continue] myhostname\n",
            "hosts: files myhostname [SUCCESS=continue]\n",
            "hosts: files myhostname [SUCCESS=continue] myhostname [NOTFOUND=return] dns\n",
        ] {
            let check = vault_check(&linux(Some(nsswitch), ""));
            assert_eq!(check.state, State::Ready, "{nsswitch}: {}", check.detail);
        }
    }

    /// glibc doesn't parse a hosts line with a status or an action it doesn't define, so status
    /// can't tell which order applies.
    #[test]
    fn on_linux_an_action_glibc_does_not_define_makes_the_order_unknown() {
        for nsswitch in [
            "hosts: files myhostname [SUCCESS=stop]\n",
            "hosts: files [FOUND=return] myhostname\n",
            "hosts: files myhostname [SUCCESS=return\n",
        ] {
            let check = vault_check(&linux(Some(nsswitch), ""));
            assert_eq!(check.state, State::Unknown, "{nsswitch}: {}", check.detail);
            assert!(check.detail.contains("glibc"), "{}", check.detail);
        }
    }

    /// nss-resolve is unavailable without systemd-resolved, and nss-files without a hosts file,
    /// so the lookup takes the action after `UNAVAIL`.
    #[test]
    fn on_linux_an_unavailable_source_takes_the_action_after_unavail() {
        let mut stopped = linux(Some("hosts: files resolve [!UNAVAIL=return] dns\n"), "");
        stopped.resolved = false;
        let check = vault_check(&stopped);
        assert_eq!(check.state, State::Unknown, "{}", check.detail);
        assert!(check.detail.contains("asks dns"), "{}", check.detail);

        let mut no_hosts = linux(Some("hosts: files [UNAVAIL=return] myhostname\n"), "");
        no_hosts.hosts_exist = false;
        assert_eq!(vault_check(&no_hosts).state, State::Gap);
        no_hosts.hosts_exist = true;
        assert_eq!(vault_check(&no_hosts).state, State::Ready);

        let machines = vault_check(&linux(
            Some("hosts: files mymachines [UNAVAIL=return] myhostname\n"),
            "",
        ));
        assert_eq!(
            machines.state,
            State::Unknown,
            "the lookup ends only if nss-mymachines is unavailable: {}",
            machines.detail
        );
    }

    /// `status` connects only to loopback: to an address a report names only when it's
    /// loopback, and for a name, to the applicable loopback addresses.
    #[test]
    fn status_connects_to_no_address_off_the_machine() {
        for address in ["192.0.2.1", "0.0.0.0", "::", "::ffff:10.0.0.1", "fe80::1"] {
            assert_eq!(connect_addresses(address, 443, None), None, "{address}");
        }
        for address in ["127.0.0.1", "127.0.0.2", "::1", "::ffff:127.0.0.1"] {
            assert_eq!(
                connect_addresses(address, 443, None),
                Some(vec![SocketAddr::new(
                    address.parse().expect("an address"),
                    443
                )]),
                "{address}"
            );
        }
        assert!(
            connect_addresses("management.team.localhost", 443, None)
                .expect("loopback addresses")
                .iter()
                .all(|address| address.ip().is_loopback())
        );
        assert_eq!(
            connect_addresses(
                "LOCALHOST",
                443,
                Some(&json!(["192.0.2.1", "127.0.0.2", "::"]))
            ),
            Some(vec![
                "127.0.0.2:443".parse().expect("an address"),
                "[::1]:443".parse().expect("an address")
            ])
        );
        assert_eq!(
            connect_addresses("localhost", 443, Some(&json!(["192.0.2.1"]))),
            None
        );
        let disjoint_bind = json!(["127.0.0.2"]);
        assert_eq!(
            connect_addresses("127.0.0.1", 443, Some(&disjoint_bind)),
            Some(vec!["127.0.0.1:443".parse().expect("an address")])
        );
        for name in [
            "queue.azure-double.localhost",
            "probe.vault.azure-double.localhost",
        ] {
            assert_eq!(
                connect_addresses(name, 443, Some(&disjoint_bind)),
                connect_addresses(name, 443, None),
                "{name}"
            );
        }
        let checks = off_machine_addresses(&json!({
            "portal": "http://127.0.0.1:7400/",
            "graph": "http://10.0.0.5:7403/",
            "keyVault": "https://[::ffff:127.0.0.1]:7404/",
            "authority": "https://[2001:db8::1]:7402/",
            "resourceManager": "https://localhost:7401/",
        }));
        let mut names: Vec<&str> = checks.iter().map(|check| check.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["authority", "graph"]);
        assert!(checks.iter().all(|check| check.state == State::Unknown));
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
            connect_addresses("::1", 7404, None),
            Some(vec![SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 7404)])
        );
        assert_eq!(
            connect_addresses("management.team.localhost", 7401, None)
                .map(|addresses| addresses.len()),
            Some(2)
        );
    }

    #[test]
    fn a_check_that_could_not_be_made_is_counted_apart_from_gaps() {
        let ready = Check::ready("instance", String::new());
        let gap = || Check::gap("root trust", String::new(), Remedy::Run(START.to_owned()));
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
    fn tls_needs_root_trust_and_http_alone_does_not() {
        assert!(serves_tls(
            &json!({
                "portal": "http://127.0.0.1:7400/",
                "keyVault": "https://localhost:7404/",
            }),
            &[]
        ));
        assert!(!serves_tls(
            &json!({
                "portal": "http://127.0.0.1:7400/",
                "resourceManager": "http://localhost:7401/",
            }),
            &[]
        ));
        assert!(!serves_tls(&Value::Null, &[]));

        let stream =
            |origin: &str| json!({"portal": "http://127.0.0.1:7400/", "serviceBus": origin});
        assert!(serves_tls(&stream("amqps://localhost:5671/"), &AMQP));
        assert!(!serves_tls(&stream("amqp://localhost:5672/"), &AMQP));
        assert!(
            !serves_tls(
                &stream("status://localhost:5672/"),
                &[(Host::Named("serviceBus"), "status")]
            ),
            "a scheme that ends in s isn't TLS by itself"
        );
    }

    #[test]
    fn each_platform_names_a_root_trust_command_that_works_there() {
        let fingerprint = "AB:CD".to_owned();
        let no_root = |platform| trust_check(platform, RootTrust::Untrusted(None));
        let linux = no_root(Platform::Linux);
        assert_eq!(linux.state, State::Gap);
        assert_eq!(
            linux.remedy,
            Some(Remedy::Run("azure-double certificate trust".to_owned()))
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
