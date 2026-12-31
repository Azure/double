//! The `azure-double start` command. It runs the portal and each emulated Azure service, each on
//! its own listener unless HTTPS services share a port, and the managed identity listener when
//! asked to, and prints what a client needs to reach them.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::SystemTime;

use azure_double_ambient::{Randomness, Space};
use azure_double_provider::authority::listener_host;
use azure_double_provider::registry::{Endpoint, Protocol, Registry, Roster};
use azure_double_provider::{Host, Origins, usage_error};
use azure_double_tls::{
    HostCertificate, HostResolver, InstallationRoot, is_local_dns_name, is_local_wildcard_name,
    load_trust_roots, server_config,
};

use super::addressing::{ADDRESSING_OPTION, AddressingOptions, NAME_SUFFIX_OPTION, name_suffix};
use super::certificate::{NO_STATE_DIRECTORY, now, state_directory};
use crate::assembly::{Assembly, Conditions};
use crate::environment::{Environment, Variable};
use crate::requests;
use crate::server::{self, Failure, Listener, Transport};

mod managed_identity;
mod origin;
mod plan;
mod report;

pub(crate) use report::endpoints;
mod seed;

use managed_identity::HttpOrigin;
use origin::HostCertificateFiles;
pub(super) use origin::TlsOrigin;
use plan::{Plan, plan};
use report::{ManagedIdentity, Reach, banner, help, ready_json};

/// One listener that `start` runs.
#[derive(Clone, Copy)]
struct Service {
    host: Host,
    /// Labels the endpoint in the startup banner.
    label: &'static str,
    /// Names the listener in help and errors, as in "the portal listener".
    listener: &'static str,
    /// What the listener speaks.
    protocol: Protocol,
    /// The option that sets the listener's port.
    option: &'static str,
    /// The option that makes the listener use TLS at an origin. The portal has none, since
    /// the management commands reach it only over plain HTTP.
    origin: Option<&'static str>,
    /// The port the listener uses without its option, or `None` for an opt-in listener.
    port: Option<u16>,
}

/// The listeners supplied by the platform, in the order `start` reports them.
const PLATFORM: [Service; 5] = [
    Service {
        host: Host::Portal,
        label: "Portal",
        listener: "portal",
        protocol: Protocol::Http,
        option: "--portal-port",
        origin: None,
        port: Some(7400),
    },
    Service {
        host: Host::ResourceManager,
        label: "Resource Manager",
        listener: "Resource Manager",
        protocol: Protocol::Http,
        option: "--resource-manager-port",
        origin: Some("--resource-manager-origin"),
        port: Some(7401),
    },
    Service {
        host: Host::Authority,
        label: "Sign-in authority",
        listener: "sign-in authority",
        protocol: Protocol::Http,
        option: "--authority-port",
        origin: Some("--authority-origin"),
        port: Some(7402),
    },
    Service {
        host: Host::Graph,
        label: "Microsoft Graph",
        listener: "Microsoft Graph",
        protocol: Protocol::Http,
        option: "--graph-port",
        origin: Some("--graph-origin"),
        port: Some(7403),
    },
    Service {
        host: Host::KeyVault,
        label: "Key Vault",
        listener: "Key Vault",
        protocol: Protocol::Http,
        option: "--key-vault-port",
        origin: Some("--key-vault-origin"),
        port: Some(7404),
    },
];

fn inventory(endpoints: &[Endpoint]) -> Result<Vec<Service>, String> {
    let mut services = PLATFORM.to_vec();
    for endpoint in endpoints {
        if let Some(option) = [endpoint.port_option, endpoint.origin_option]
            .into_iter()
            .find(|option| StartOption::parse(OsStr::new(option), &PLATFORM).is_some())
        {
            return Err(format!(
                "The listener '{}' uses the reserved start option {option}.",
                endpoint.host.name()
            ));
        }
        services.push(Service {
            host: endpoint.host,
            label: endpoint.label,
            listener: endpoint.listener,
            protocol: endpoint.protocol,
            option: endpoint.port_option,
            origin: Some(endpoint.origin_option),
            port: None,
        });
    }
    Ok(services)
}

const HELP_COMMAND: &str = "azure-double start --help";

/// An option `start` takes, each followed by a value.
#[derive(Clone, Copy)]
enum StartOption {
    /// A listener's port option, by its index in the inventory.
    Port(usize),
    /// A listener's origin option, by its index in the inventory, and the option's name.
    Origin(usize, &'static str),
    HostCertificate,
    TrustRoot,
    ManagedIdentityOrigin,
    ManagedIdentityHeader,
    Output,
    RequestLog,
    Bind,
    PortalBind,
    Service,
    Seed,
    Addressing,
    NameSuffix,
}

impl StartOption {
    fn parse(arg: &OsStr, services: &[Service]) -> Option<Self> {
        if let Some(index) = services.iter().position(|service| arg == service.option) {
            return Some(Self::Port(index));
        }
        let origin = services.iter().enumerate().find_map(|(index, service)| {
            service
                .origin
                .filter(|origin| arg == *origin)
                .map(|origin| Self::Origin(index, origin))
        });
        if origin.is_some() {
            return origin;
        }
        if arg == "--host-certificate" {
            return Some(Self::HostCertificate);
        }
        if arg == "--trust-root" {
            return Some(Self::TrustRoot);
        }
        if arg == "--request-log" {
            return Some(Self::RequestLog);
        }
        if arg == managed_identity::ORIGIN_OPTION {
            return Some(Self::ManagedIdentityOrigin);
        }
        if arg == managed_identity::HEADER_OPTION {
            return Some(Self::ManagedIdentityHeader);
        }
        if arg == "--bind" {
            return Some(Self::Bind);
        }
        if arg == "--portal-bind" {
            return Some(Self::PortalBind);
        }
        if arg == "--service" {
            return Some(Self::Service);
        }
        if arg == "--seed" {
            return Some(Self::Seed);
        }
        if arg == ADDRESSING_OPTION {
            return Some(Self::Addressing);
        }
        if arg == NAME_SUFFIX_OPTION {
            return Some(Self::NameSuffix);
        }
        (arg == "--output").then_some(Self::Output)
    }
}

/// What the command line asks for.
struct Arguments {
    inventory: Vec<Service>,
    ports: Vec<Option<u16>>,
    /// Each listener's origin and the option that gave it.
    origins: Vec<Option<(&'static str, TlsOrigin)>>,
    host_certificates: Vec<HostCertificateFiles>,
    /// The files `--trust-root` names, in order.
    trust_roots: Vec<PathBuf>,
    managed_identity: Option<HttpOrigin>,
    identity_header: Option<String>,
    json: bool,
    /// The file `--request-log` names, if any.
    request_log: Option<PathBuf>,
    /// The addresses `--bind` names, in order.
    binds: Vec<IpAddr>,
    /// The address `--portal-bind` names, if any.
    portal_bind: Option<IpAddr>,
    /// The services --service names, in order. Empty starts every service.
    services: Vec<String>,
    /// The tenant documents `--seed` names, in order.
    seeds: Vec<PathBuf>,
    /// What `--addressing` and `--name-suffix` say.
    addressing: AddressingOptions,
}

/// The services `--service` names in `options`, or, when it names none, those that `variable`, the
/// value of `AZURE_DOUBLE_SERVICES`, lists separated by commas, and whether the variable chose
/// them. The command line replaces the variable instead of adding to it. Spaces around a name and
/// empty entries are ignored, so an empty variable starts every service, as no `--service` does.
fn selection<'a>(options: &'a [String], variable: Option<&'a str>) -> (Vec<&'a str>, bool) {
    match variable {
        Some(list) if options.is_empty() => (
            list.split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .collect(),
            true,
        ),
        _ => (options.iter().map(String::as_str).collect(), false),
    }
}

/// The environment's [`Space`], whose network address is `variable`, the value of
/// `AZURE_DOUBLE_NETWORK_ADDRESS`, when it's set.
///
/// # Errors
///
/// Returns a message that says how to set the variable when its value isn't an IP address.
fn space(variable: Option<&OsStr>) -> Result<Space, String> {
    let mut space = Space::default();
    if let Some(value) = variable {
        let address = value
            .to_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| {
                format!(
                    "{} is {}, which isn't an IP address. Set it to an address such as \
                     203.0.113.7, or unset it to report the address of each connection.",
                    Variable::NetworkAddress.name(),
                    value.to_string_lossy()
                )
            })?;
        space.set_network_address(address);
    }
    Ok(space)
}

/// Whether errors show secrets: `variable`, the value of `AZURE_DOUBLE_SHOW_SECRETS`, is `1`.
///
/// # Errors
///
/// Returns a message that says how to set the variable when it has another value.
fn show_secrets(variable: Option<&OsStr>) -> Result<bool, String> {
    match variable {
        None => Ok(false),
        Some(value) if value == "1" => Ok(true),
        Some(value) => Err(format!(
            "{} is {}, which isn't 1. Set it to 1 to show secrets in errors, or unset it to \
             redact them.",
            Variable::ShowSecrets.name(),
            value.to_string_lossy()
        )),
    }
}

/// The environment's [`Randomness`], whose seed is `variable`, the value of
/// `AZURE_DOUBLE_RANDOM_SEED`, when it's set. Without it, the seed comes from the host.
///
/// # Errors
///
/// Returns a message that says how to set the variable when its value isn't a seed.
fn randomness(variable: Option<&OsStr>) -> Result<Randomness, String> {
    let Some(value) = variable else {
        return Ok(Randomness::new());
    };
    value
        .to_str()
        .and_then(|text| text.parse().ok())
        .map(Randomness::from_seed)
        .ok_or_else(|| {
            format!(
                "{} is {}, which isn't a seed. Set it to a whole number from 0 to {}, or unset \
                 it to draw a seed.",
                Variable::RandomSeed.name(),
                value.to_string_lossy(),
                u64::MAX
            )
        })
}

/// Builds the services `plan` selects, then imports its seeds into their directory. Both happen
/// before any listener binds, so a plan that can't run fails with its reason and no port taken.
fn assemble(
    registry: Registry,
    plan: &Plan,
    environment: &Environment,
) -> Result<(Assembly, Startup), String> {
    let variable = environment
        .get(Variable::Services)
        .map(OsStr::to_string_lossy);
    let (selection, from_variable) = selection(&plan.services, variable.as_deref());
    let space = space(environment.get(Variable::NetworkAddress))?;
    let show_secrets = show_secrets(environment.get(Variable::ShowSecrets))?;
    let randomness = randomness(environment.get(Variable::RandomSeed))?;
    let random_seed = randomness.seed();
    let conditions = Conditions {
        space,
        randomness,
        show_secrets,
    };
    let assembly = Assembly::new(registry, &selection, true, conditions).map_err(|error| {
        if from_variable {
            format!(
                "{error} {} chose the services: {}.",
                Variable::Services.name(),
                selection.join(", ")
            )
        } else {
            error
        }
    })?;
    let seeds = seed::Seeds::choose(&plan.seeds, environment.get(Variable::Seed));
    let startup = Startup {
        seeding: seed::Seeding {
            tenants: seed::import(assembly.directory.as_deref(), &seeds)?,
            sign_in: sign_in(assembly.catalog.roster()),
        },
        random_seed,
    };
    Ok((assembly, startup))
}

/// What `start` reports about the instance it built.
struct Startup {
    seeding: seed::Seeding,
    /// The seed of the environment's generated identifiers and random draws.
    random_seed: u64,
}

/// Whether the authority service runs. Another provider can serve the authority's listener too,
/// so only the sign-in service itself, found by its name, means a seeded tenant's users can sign in.
fn sign_in(roster: &Roster) -> seed::SignIn {
    if roster.names().contains(&azure_double_entra::SERVICE) {
        seed::SignIn::Running
    } else if roster
        .not_started()
        .iter()
        .any(|service| service.name == azure_double_entra::SERVICE)
    {
        seed::SignIn::NotStarted
    } else {
        seed::SignIn::Absent
    }
}

impl Arguments {
    /// Adds the address that a `--bind` names, or returns the problem with it.
    fn add_bind(&mut self, text: Option<&str>) -> Result<(), &'static str> {
        let address = bind_address(
            text,
            "Give --bind the IPv4 form of the IPv4-mapped address",
            "Invalid bind address",
        )?;
        self.binds.push(address);
        Ok(())
    }

    /// Sets the address that `--portal-bind` names, or returns the problem with it.
    fn set_portal_bind(&mut self, text: Option<&str>) -> Result<(), &'static str> {
        let address = bind_address(
            text,
            "Give --portal-bind the IPv4 form of the IPv4-mapped address",
            "Invalid portal bind address",
        )?;
        // The management API answers only requests addressed to 127.0.0.1, localhost, or [::1],
        // so the portal's page works only at an address that one of those names reaches.
        if !(address.is_unspecified()
            || address == Ipv4Addr::LOCALHOST
            || address == Ipv6Addr::LOCALHOST)
        {
            return Err("Give --portal-bind 0.0.0.0, ::, 127.0.0.1, or ::1, not");
        }
        if self.portal_bind.is_some() {
            return Err("Give --portal-bind once. It is given again with");
        }
        self.portal_bind = Some(address);
        Ok(())
    }
}

/// The IP address in `text`, or the problem with it: `invalid` when it's no IP address, and
/// `mapped` for an IPv4-mapped address, which names an IPv4 address (RFC 4291, section 2.5.5.2)
/// that an IPv6-only socket can't bind.
fn bind_address(
    text: Option<&str>,
    mapped: &'static str,
    invalid: &'static str,
) -> Result<IpAddr, &'static str> {
    match text.and_then(|text| text.parse().ok()) {
        Some(IpAddr::V6(address)) if address.to_ipv4_mapped().is_some() => Err(mapped),
        Some(address) => Ok(address),
        None => Err(invalid),
    }
}

pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    registry: Registry,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let inventory = match registry
        .endpoints()
        .map_err(|error| error.to_string())
        .and_then(inventory)
    {
        Ok(inventory) => inventory,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let plan = match parse(args, inventory).and_then(plan) {
        Ok(plan) => plan,
        Err(exit) => return exit,
    };
    start(registry, &plan, environment)
}

fn start(registry: Registry, plan: &Plan, environment: &Environment) -> io::Result<ExitCode> {
    let (assembly, startup) = match assemble(registry, plan, environment) {
        Ok(assembled) => assembled,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    if let Some(path) = &plan.request_log {
        match requests::open_file(path) {
            Ok(file) => assembly.services.requests.append_to(file),
            Err(error) => {
                writeln!(
                    io::stderr().lock(),
                    "The file {} that --request-log names can't be opened to append to: {error}",
                    path.display()
                )?;
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    let mut listeners = match listeners(plan, environment) {
        Ok(listeners) => listeners,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let Ok(secret) = app_service_secret(plan) else {
        writeln!(
            io::stderr().lock(),
            "Azure Double could not read the operating system's random source to make the App \
             Service secret. Give one with {}.",
            managed_identity::HEADER_OPTION
        )?;
        return Ok(ExitCode::FAILURE);
    };
    if let Some(origin) = &plan.managed_identity {
        // Released clients look for the managed identity endpoints only at the address the origin
        // names, so --bind doesn't move this listener.
        listeners.push(Listener {
            port: origin.port,
            addresses: vec![IpAddr::V4(origin.address)],
            ipv6_loopback: false,
            localhost_name: false,
            transport: Transport::Http(Host::ManagedIdentity),
        });
    }
    let reported = server::run(
        listeners,
        &assembly.providers,
        assembly.catalog,
        assembly.services,
        secret.clone(),
        plan.cloud.clone(),
        |origins, bound| ready(plan, origins, bound, &startup, secret.as_deref()),
    );
    let message = match reported {
        Ok(()) => return Ok(ExitCode::SUCCESS),
        Err(failure) => failure_message(plan, failure),
    };
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
}

fn ready(
    plan: &Plan,
    origins: &Origins,
    bound: &[Vec<SocketAddr>],
    startup: &Startup,
    secret: Option<&str>,
) -> io::Result<()> {
    warn_beyond_loopback(&plan.binds, plan.portal_bind)?;
    let managed_identity = plan
        .managed_identity
        .as_ref()
        .zip(secret)
        .map(|(origin, secret)| {
            let sockets = &bound[plan.listeners.len()];
            ManagedIdentity {
                reach: Reach {
                    scheme: "http".to_owned(),
                    host: origin.address.to_string(),
                    port: sockets.first().map_or(0, SocketAddr::port),
                    bind: sockets.iter().map(SocketAddr::ip).collect(),
                },
                secret,
            }
        });
    let text = if plan.json {
        ready_json(
            origins,
            &plan.inventory,
            &reach(plan, bound),
            managed_identity.as_ref(),
            &startup.seeding,
            startup.random_seed,
        )
    } else {
        banner(
            origins,
            &plan.inventory,
            managed_identity.as_ref(),
            &startup.seeding,
        )
    };
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

/// The App Service secret when the managed identity listener runs: the one the operator chose, or
/// a new random one, or `None` when the listener doesn't run.
fn app_service_secret(plan: &Plan) -> Result<Option<String>, NoRandomSource> {
    if plan.managed_identity.is_none() {
        return Ok(None);
    }
    plan.identity_header
        .clone()
        .or_else(managed_identity::new_secret)
        .map(Some)
        .ok_or(NoRandomSource)
}

/// The operating system's random source couldn't be read.
struct NoRandomSource;

/// The option that chose `address` for the listener of `services`, if one did: `--portal-bind`
/// for the portal's listener, and `--bind` for any other.
fn bind_option(plan: &Plan, services: &[usize], address: IpAddr) -> Option<&'static str> {
    if services
        .iter()
        .any(|&index| plan.inventory[index].host == Host::Portal)
    {
        (plan.portal_bind == Some(address)).then_some("--portal-bind")
    } else {
        plan.binds.contains(&address).then_some("--bind")
    }
}

/// Explains why the servers in `plan` stopped with `failure`.
fn failure_message(plan: &Plan, failure: Failure) -> String {
    match failure {
        Failure::Bind {
            listener,
            port,
            source,
            ..
        } if listener == plan.listeners.len() => {
            managed_identity_bind_failure(plan.managed_identity.as_ref(), port, &source)
        }
        Failure::Bind {
            listener,
            address,
            port,
            source,
        } => {
            let services = &plan.listeners[listener].services;
            let options = in_words(services.iter().map(|&index| plan.chosen_by[index]));
            let listener = match services.as_slice() {
                [index] => format!("the {} listener", plan.inventory[*index].listener),
                _ => format!(
                    "the listener that {} share",
                    in_words(services.iter().map(|&index| plan.inventory[index].listener))
                ),
            };
            let place = if address == IpAddr::V4(Ipv4Addr::LOCALHOST) {
                String::new()
            } else {
                format!(" on {address}")
            };
            if source.kind() == io::ErrorKind::AddrInUse {
                format!(
                    "Port {port}{place} is already in use, so {listener} can't start. Stop the \
                     program that uses it, or choose another port with {options}."
                )
            } else if let Some(option) = bind_option(plan, services, address) {
                format!(
                    "{} can't listen on {address}: {source}. Choose an address this machine has \
                     with {option}.",
                    capitalized(&listener)
                )
            } else {
                format!(
                    "{} can't listen on port {port}{place}: {source}. Choose another port with \
                     {options}.",
                    capitalized(&listener)
                )
            }
        }
        Failure::Io(error) => format!("Azure Double could not run: {error}"),
    }
}

/// Explains why the managed identity listener at `origin` couldn't listen on `port`.
fn managed_identity_bind_failure(
    origin: Option<&HttpOrigin>,
    port: u16,
    source: &io::Error,
) -> String {
    let listener = managed_identity::LISTENER;
    let option = managed_identity::ORIGIN_OPTION;
    match source.kind() {
        io::ErrorKind::AddrNotAvailable => {
            let address = origin.map_or(Ipv4Addr::UNSPECIFIED, |origin| origin.address);
            format!(
                "The {listener} listener can't listen on {address}, because no network interface \
                 here has that address. Add the address first, as '{HELP_COMMAND}' describes, or \
                 choose a loopback origin with {option}."
            )
        }
        io::ErrorKind::AddrInUse => format!(
            "Port {port} is already in use, so the {listener} listener can't start. Stop the \
             program that uses it, or choose another port with {option}."
        ),
        _ => format!(
            "The {listener} listener can't listen on port {port}: {source}. Choose another port \
             with {option}."
        ),
    }
}

/// Writes a warning for each address in `binds` and `portal_bind` beyond loopback, which other
/// machines may reach. The management API has no authentication, so only the portal's listener
/// serves it, and that listener stays on 127.0.0.1 unless `--portal-bind` moves it (CWE-306,
/// missing authentication for critical functionality).
fn warn_beyond_loopback(binds: &[IpAddr], portal_bind: Option<IpAddr>) -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    // --portal-bind gets its own warning, so this one names the portal only when it stays.
    let portal = if portal_bind.is_none() {
        " The portal and the management API stay on 127.0.0.1."
    } else {
        ""
    };
    for address in binds.iter().filter(|address| !address.is_loopback()) {
        writeln!(
            stderr,
            "Warning: --bind {address} lets any machine that reaches this address call the \
             emulated services.{portal}"
        )?;
    }
    if let Some(address) = portal_bind.filter(|address| !address.is_loopback()) {
        writeln!(
            stderr,
            "Warning: --portal-bind {address} lets any machine that reaches this address use \
             the portal and its management API, which have no authentication. In a container, \
             publish its port only on the host's loopback address, as in -p 127.0.0.1:7400:7400."
        )?;
    }
    stderr.flush()
}

/// Where clients reach each service, in inventory order, given the sockets each listener in the
/// plan is bound to.
fn reach(plan: &Plan, bound: &[Vec<SocketAddr>]) -> Vec<Option<Reach>> {
    plan.origins
        .iter()
        .zip(&plan.listener_of)
        .zip(&plan.inventory)
        .map(|((origin, &listener), service)| {
            let sockets = &bound[listener?];
            let first = sockets.first();
            let host = match origin {
                Some(origin) => origin.host.clone(),
                None => first.map_or_else(
                    || Ipv4Addr::LOCALHOST.to_string(),
                    |socket| {
                        server::advertised_http_name(
                            socket.ip(),
                            advertises_localhost(service.host, &plan.binds),
                        )
                    },
                ),
            };
            Some(Reach {
                scheme: service.protocol.scheme(origin.is_some()),
                host,
                port: first.map_or(0, SocketAddr::port),
                bind: sockets.iter().map(SocketAddr::ip).collect(),
            })
        })
        .collect()
}

/// Reads the command line. An `Err` holds the outcome of a request for help, or of a usage error
/// this has already reported.
fn parse(
    mut args: impl Iterator<Item = OsString>,
    inventory: Vec<Service>,
) -> Result<Arguments, io::Result<ExitCode>> {
    let count = inventory.len();
    let mut arguments = Arguments {
        inventory,
        ports: vec![None; count],
        origins: (0..count).map(|_| None).collect(),
        host_certificates: Vec::new(),
        trust_roots: Vec::new(),
        managed_identity: None,
        identity_header: None,
        json: false,
        request_log: None,
        binds: Vec::new(),
        portal_bind: None,
        services: Vec::new(),
        seeds: Vec::new(),
        addressing: AddressingOptions::default(),
    };
    while let Some(arg) = args.next() {
        if arg == "--help" {
            let written = io::stdout()
                .lock()
                .write_all(help(&arguments.inventory).as_bytes());
            return Err(written.map(|()| ExitCode::SUCCESS));
        }
        let Some(option) = StartOption::parse(&arg, &arguments.inventory) else {
            return Err(usage_error("Unexpected argument", &arg, HELP_COMMAND));
        };
        let Some(value) = args.next() else {
            return Err(usage_error("Missing a value for", &arg, HELP_COMMAND));
        };
        if let Err(problem) = arguments.apply(option, &value) {
            return Err(usage_error(problem, &value, HELP_COMMAND));
        }
    }
    Ok(arguments)
}

impl Arguments {
    /// Records `value` for `option`, or names what's wrong with it.
    fn apply(&mut self, option: StartOption, value: &OsStr) -> Result<(), &'static str> {
        let text = value.to_str();
        match option {
            StartOption::Port(index) => match text.and_then(|text| text.parse().ok()) {
                Some(port) => {
                    self.ports[index] = Some(port);
                    Ok(())
                }
                None => Err("Invalid port"),
            },
            StartOption::Origin(index, option) => {
                let protocol = self.inventory[index].protocol;
                match text.and_then(|text| TlsOrigin::parse_as(protocol, text)) {
                    Some(origin) => {
                        self.origins[index] = Some((option, origin));
                        Ok(())
                    }
                    None if protocol == Protocol::Http => Err("Invalid HTTPS origin"),
                    None => Err("Invalid origin"),
                }
            }
            StartOption::HostCertificate => match text.and_then(HostCertificateFiles::parse) {
                Some(files) => {
                    self.host_certificates.push(files);
                    Ok(())
                }
                None => Err("Invalid host certificate"),
            },
            StartOption::TrustRoot if value.is_empty() => Err("Invalid trust root"),
            StartOption::TrustRoot => {
                self.trust_roots.push(PathBuf::from(value));
                Ok(())
            }
            StartOption::ManagedIdentityOrigin => match text.and_then(HttpOrigin::parse) {
                Some(origin) => {
                    self.managed_identity = Some(origin);
                    Ok(())
                }
                None => Err("Invalid HTTP origin"),
            },
            StartOption::ManagedIdentityHeader => {
                match text.filter(|text| managed_identity::valid_secret(text)) {
                    Some(secret) => {
                        self.identity_header = Some(secret.to_owned());
                        Ok(())
                    }
                    None => Err("Invalid identity header"),
                }
            }
            StartOption::Output if value == "json" => {
                self.json = true;
                Ok(())
            }
            StartOption::Output => Err("Unsupported output format"),
            StartOption::RequestLog => {
                self.request_log = Some(PathBuf::from(value));
                Ok(())
            }
            StartOption::Service => match text.filter(|text| !text.is_empty()) {
                Some(name) => {
                    self.services.push(name.to_owned());
                    Ok(())
                }
                None => Err("Invalid service name"),
            },
            StartOption::Bind => self.add_bind(text),
            StartOption::PortalBind => self.set_portal_bind(text),
            StartOption::Seed if value.is_empty() => Err("Invalid seed"),
            StartOption::Seed => {
                self.seeds.push(PathBuf::from(value));
                Ok(())
            }
            StartOption::Addressing => self.addressing.set_addressing(text),
            StartOption::NameSuffix => self.addressing.set_name_suffix(text),
        }
    }
}

/// Joins `items` as a list in a sentence: "a", "a and b", or "a, b, and c".
fn in_words<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let items: Vec<&str> = items.collect();
    match items.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// `text` with its first letter in uppercase.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Writes a usage problem that isn't about one argument, and returns exit status 2, as
/// [`usage_error`] does.
fn usage_problem(problem: &str) -> io::Result<ExitCode> {
    writeln!(
        io::stderr().lock(),
        "{problem} Run '{HELP_COMMAND}' for usage."
    )?;
    Ok(ExitCode::from(2))
}

/// The listeners to run, in the plan's order, each listener with an origin with a TLS acceptor
/// for its own hosts. An `Err` holds the message that explains why TLS can't start.
///
/// Each listener listens on the addresses `--bind` names, or on 127.0.0.1 without it. The
/// portal's listener listens on the address `--portal-bind` names, or on 127.0.0.1 without it,
/// whatever `--bind` says, since the management API it serves has no authentication. A listener
/// on 127.0.0.1 whose HTTPS hosts include a name under `localhost` also listens on `::1` when this
/// machine has it, since clients can resolve `localhost` to either address, and some, such as
/// those on Debian, try `::1` first.
fn listeners(plan: &Plan, environment: &Environment) -> Result<Vec<Listener>, String> {
    let resolver = if plan.origins.iter().any(Option::is_some) {
        Some(host_resolver(plan, environment)?)
    } else {
        None
    };
    plan.listeners
        .iter()
        .map(|listener| {
            let first = listener.services[0];
            let service = &plan.inventory[first];
            let transport = match (&plan.origins[first], &resolver) {
                (Some(origin), Some(resolver)) => {
                    let hosts = tls_hosts(plan, &listener.services);
                    let names = hosts.iter().map(|(_, name)| name.clone());
                    let config = server_config(Arc::new(resolver.for_listener(&hosts, names)?))
                        .map_err(tls_problem)?;
                    let roots = resolver.roots.clone();
                    let certificates = resolver.certificates.clone();
                    match service.protocol {
                        Protocol::Http => Transport::Https {
                            hosts,
                            tls: server::tls_acceptor(config),
                            roots,
                            certificates,
                        },
                        Protocol::Stream { .. } => Transport::StreamTls {
                            host: service.host,
                            scheme: service.protocol.scheme(true),
                            name: origin.host.clone(),
                            tls: server::stream_tls_acceptor(config),
                            roots,
                            certificates,
                        },
                    }
                }
                _ => match service.protocol {
                    Protocol::Http => Transport::Http(service.host),
                    Protocol::Stream { .. } => Transport::Stream {
                        host: service.host,
                        scheme: service.protocol.scheme(false),
                    },
                },
            };
            let portal = listener
                .services
                .iter()
                .any(|&index| plan.inventory[index].host == Host::Portal);
            let (addresses, ipv6_loopback) =
                if let (true, Some(address)) = (portal, plan.portal_bind) {
                    (vec![address], false)
                } else if plan.binds.is_empty() || portal {
                    let local = listener
                        .services
                        .iter()
                        .filter_map(|&index| plan.origins[index].as_ref())
                        .any(|TlsOrigin { host, .. }| {
                            is_local_dns_name(host) || is_local_wildcard_name(host)
                        });
                    (vec![IpAddr::V4(Ipv4Addr::LOCALHOST)], local)
                } else {
                    (plan.binds.clone(), false)
                };
            Ok(Listener {
                port: listener.port,
                addresses,
                ipv6_loopback,
                localhost_name: advertises_localhost(service.host, &plan.binds),
                transport,
            })
        })
        .collect()
}

/// The portal and DevOps report their bound address instead of a DNS name.
fn advertises_localhost(host: Host, binds: &[IpAddr]) -> bool {
    binds.is_empty() && !matches!(host, Host::Portal | Host::DevOps)
}

/// The services with TLS on the listener and their configured origin names.
fn tls_hosts(plan: &Plan, services: &[usize]) -> Vec<(Host, String)> {
    let mut hosts = Vec::with_capacity(services.len());
    for &index in services {
        let Some(origin) = &plan.origins[index] else {
            continue;
        };
        let host = plan.inventory[index].host;
        hosts.push((host, origin.host.clone()));
    }
    hosts
}

/// The certificates the HTTPS listeners present and the roots and certificates every provider
/// trusts. `hosts` holds each operator's certificate, `root` issues each listener's own leaf at
/// `now` for the names under `suffix` that the listener serves, `roots` holds the DER of each root
/// to trust, and `certificates` each operator's name and certificate DER.
struct Resolver {
    hosts: HostResolver,
    root: InstallationRoot,
    now: SystemTime,
    suffix: String,
    roots: Vec<Vec<u8>>,
    certificates: Vec<(String, Vec<u8>)>,
}

impl Resolver {
    /// The resolver of the listener that serves `hosts` at the server names `names`: each
    /// operator's certificate for those names, and otherwise a new leaf from the installation
    /// root that names only these hosts, so a client that reaches the listener by another
    /// listener's name rejects the handshake. The leaf of a listener that serves Key Vault at
    /// `<vault>.vault.<suffix>`, where a vault created through the Resource Manager is reached,
    /// also names `*.vault.<suffix>`, whatever name its origin has.
    fn for_listener(
        &self,
        hosts: &[(Host, String)],
        names: impl Iterator<Item = String>,
    ) -> Result<HostResolver, String> {
        let vaults = format!("*.vault.{}", self.suffix);
        let under_vaults = format!(".vault.{}", self.suffix);
        let mut served: Vec<&str> = hosts
            .iter()
            .map(|(host, name)| {
                let vault = *host == Host::KeyVault
                    && name
                        .strip_suffix(&under_vaults)
                        .is_some_and(|name| !name.is_empty() && !name.contains('.'));
                if vault {
                    vaults.as_str()
                } else {
                    name.as_str()
                }
            })
            .collect();
        let created = format!("vault{under_vaults}");
        if listener_host(hosts, Some(&created), Some(&created)) == Some(Host::KeyVault) {
            served.push(&vaults);
        }
        let leaf = self
            .root
            .issue_leaf(served, self.now)
            .map_err(tls_problem)?;
        Ok(self.hosts.for_listener(names, leaf))
    }
}

/// The certificates each HTTPS listener presents: a new leaf from the installation root for the
/// listener's own names, and each operator's certificate, with the roots every provider trusts
/// and each operator's name and certificate DER, which a provider trusts for the names it lists.
/// The roots are the installation root and each certificate in a file `--trust-root` names. A
/// certificate that follows the first in an operator's file is only part of the chain the
/// listener presents. The first HTTPS listener creates the installation root. An `Err` holds the
/// message that explains why TLS can't start.
fn host_resolver(plan: &Plan, environment: &Environment) -> Result<Resolver, String> {
    let state = state_directory(environment).ok_or(NO_STATE_DIRECTORY)?;
    load_resolver(&state, plan).map_err(tls_problem)
}

/// [`host_resolver`] in the state directory `state`.
fn load_resolver(state: &Path, plan: &Plan) -> Result<Resolver, Box<dyn Error>> {
    let suffix = name_suffix(&plan.cloud);
    let hosts = plan
        .host_certificates
        .iter()
        .map(|files| {
            HostCertificate::load_local(&files.name, suffix, &files.certificate, &files.key)
                .map_err(|error| -> Box<dyn Error> { Box::new(error) })
        })
        .collect::<Result<Vec<_>, _>>()?;
    HostResolver::check_distinct(&hosts)?;
    let now = now();
    let root = InstallationRoot::load_or_create(state, now)?;
    let certificates = hosts
        .iter()
        .map(|host| (host.name().to_owned(), host.certificate_der().to_vec()))
        .collect();
    let mut roots = vec![root.certificate_der().to_vec()];
    for path in &plan.trust_roots {
        for added in load_trust_roots(path)? {
            if !roots.iter().any(|known| known.as_slice() == added.as_ref()) {
                roots.push(added.to_vec());
            }
        }
    }
    let unnamed = root.issue_leaf(std::iter::empty(), now)?;
    Ok(Resolver {
        hosts: HostResolver::new(unnamed, hosts)?,
        root,
        now,
        suffix: suffix.to_owned(),
        roots,
        certificates,
    })
}

/// The message that explains why TLS can't start.
fn tls_problem(error: impl Display) -> String {
    format!("Azure Double can't serve TLS: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declared_listener_cannot_override_a_platform_option() {
        for (port_option, origin_option, reserved) in [
            ("--portal-port", "--example-origin", "--portal-port"),
            (
                "--example-port",
                "--managed-identity-origin",
                "--managed-identity-origin",
            ),
        ] {
            let problem = inventory(&[Endpoint {
                host: Host::Named("example"),
                label: "Example",
                listener: "example",
                protocol: Protocol::Http,
                port_option,
                origin_option,
            }])
            .err()
            .expect("the platform option is reserved");
            assert!(problem.contains("'example'"), "{problem}");
            assert!(problem.contains(reserved), "{problem}");
        }
    }
}
