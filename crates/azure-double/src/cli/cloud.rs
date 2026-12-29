//! The `azure-double cloud` command group. `register` adds the cloud a running Azure Double
//! serves, with the endpoints it serves at, to each installed client that keeps a list of
//! clouds: the Azure CLI and Azure PowerShell. `unregister` removes what `register` added and
//! selects again what it replaced. Each command states every change before it makes it, with
//! the command that undoes it, and changes nothing else. `settings` prints the settings each
//! client needs to use the running instance, and changes nothing. `azure-double status`, which
//! reads the same running instance and options, reports whether this machine is ready for the
//! instance's addressing, and changes nothing.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode, Stdio};

use azure_double_provider::cloud::CloudProfile;
use azure_double_provider::registry::{Protocol, Registry};
use azure_double_provider::{Host, Origins, usage_error};
use serde_json::{Map, Value, json};

use super::certificate::{NO_STATE_DIRECTORY, state_directory};
use super::change::state_change;
use super::management::DEFAULT_PORTAL;
use super::management::client::{self, Failure, Portal};
use crate::environment::{Environment, Variable};

mod options;
mod settings;
mod status;

/// The operating system whose commands and files `status` names. It's a parameter so that tests
/// on one system check the text for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Linux,
    Windows,
    MacOs,
}

impl Platform {
    const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// The cloud the Azure CLI selects when nothing else was selected before `register`.
const AZURE_CLI_DEFAULT_CLOUD: &str = "AzureCloud";

/// The file in Azure Double's state directory that records what `register` added to each client
/// and what the client had selected before, so `unregister` removes the one and selects the other
/// again.
const RECORD: &str = "cloud-registration.json";

/// The help before its options, which [`options::options`] gives.
const HELP: &str = "\
Usage: azure-double cloud register [--portal <url>] [--client azure-cli|azure-powershell]...
                                   [--output json]
       azure-double cloud unregister [--client azure-cli|azure-powershell]... [--output json]
       azure-double cloud settings [--portal <url>] [--output json]

Registers the cloud a running Azure Double serves in the clients on this machine that keep a
list of clouds, or removes it, or prints each client's settings for it. Register reads the
cloud's name and endpoints from the running instance, so they are the addresses and ports it
serves at. The cloud is named AzureDouble under the default addressing, and after the name
suffix, such as azure-double.localhost, under --addressing named.
Before each change, the command states the change, what it affects, and the command that undoes
it. It changes nothing else.

Commands:
  register    Add the cloud to the Azure CLI and select it, and add it as an environment to
              Azure PowerShell, each when it's installed. Azure PowerShell selects an
              environment when you sign in: Connect-AzAccount -Environment <name>. When no
              instance answers, register changes nothing.
  unregister  Remove the cloud register added from each client, and select again the cloud or
              context that was selected before register. A cloud or environment that was
              there before register stays.
  settings    Print the settings each client needs to use the running instance: the root
              trust command for one shell, environment variables, the Azure CLI and Azure
              PowerShell commands, and a snippet for each of .NET, Python and JavaScript,
              with the gap each has. On Windows, every line is for PowerShell.
              Changes nothing.

";

const HELP_COMMAND: &str = "azure-double cloud --help";

const STATUS_HELP: &str = "\
Usage: azure-double status [--portal <url>] [--output json]

Checks whether this machine is ready for the addressing of the running Azure Double: that an
instance answers, that the system trust store holds the installation root when the instance
serves HTTPS, and that each name the instance serves, other than localhost and IP addresses,
resolves to loopback, as does a sample name under the vault names. Each gap names what closes
it on this system: a command, the resolver setting on Linux, or a hosts-file line on Windows
and macOS. When another program uses the portal's port, the check says what to do instead. It
changes nothing. Exits with 1 when any check isn't ready.

Options:
  --portal <url>
           The running instance's portal address.
           Default: http://127.0.0.1:7400/
  --output json
           Print one JSON document instead of text. It lists each check, its state, and what
           closes a gap.
  --help   Show this help.
";

const STATUS_HELP_COMMAND: &str = "azure-double status --help";

/// The endpoints and identifiers a client needs to use Azure Double as a cloud.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Registration {
    /// The name clients list the cloud under, from the cloud profile.
    pub(super) name: String,
    /// The Resource Manager endpoint, ending in `/`.
    pub(super) resource_manager: String,
    /// The sign-in authority, without a trailing `/`, the way the Azure CLI writes the public
    /// cloud's.
    pub(super) authority: String,
    /// The audience of Resource Manager tokens.
    pub(super) audience: String,
    /// The Microsoft Graph endpoint, which is also its resource ID.
    pub(super) graph: String,
    /// The DNS suffix of vault names, without a leading `.`, when vaults have names under one.
    pub(super) key_vault_suffix: Option<String>,
}

impl Registration {
    /// The registration of `cloud` for the listeners at these origins, which end in `/`, and
    /// the DNS suffix of vault names when vaults have names under one.
    pub(super) fn for_listeners(
        cloud: &CloudProfile,
        resource_manager: &str,
        authority: &str,
        graph: &str,
        key_vault_suffix: Option<String>,
    ) -> Self {
        Self {
            name: cloud.name.clone(),
            resource_manager: resource_manager.to_owned(),
            authority: authority.trim_end_matches('/').to_owned(),
            audience: cloud.resource_manager_audience().to_owned(),
            graph: graph.to_owned(),
            key_vault_suffix,
        }
    }

    /// The registration of the cloud the hosts at `origins` serve, or `None` when Resource
    /// Manager, the authority, or Microsoft Graph doesn't run.
    pub(crate) fn of(origins: &Origins) -> Option<Self> {
        Some(Self::for_listeners(
            origins.cloud(),
            origins.get(Host::ResourceManager)?,
            origins.get(Host::Authority)?,
            origins.get(Host::Graph)?,
            origins.key_vault_dns_suffix(),
        ))
    }

    /// The registration as the portal's `/api/status` reports it, in its `cloud` field.
    pub(crate) fn to_json(&self) -> Value {
        let mut cloud = json!({
            "name": self.name,
            "resourceManager": self.resource_manager,
            "authority": self.authority,
            "resourceManagerAudience": self.audience,
            "graph": self.graph,
        });
        if let Some(suffix) = &self.key_vault_suffix {
            cloud["keyVaultDnsSuffix"] = json!(suffix);
        }
        cloud
    }

    fn from_json(cloud: &Value) -> Option<Self> {
        let text = |key: &str| -> Option<String> { Some(cloud.get(key)?.as_str()?.to_owned()) };
        Some(Self {
            name: text("name")?,
            resource_manager: text("resourceManager")?,
            authority: text("authority")?,
            audience: text("resourceManagerAudience")?,
            graph: text("graph")?,
            key_vault_suffix: text("keyVaultDnsSuffix"),
        })
    }

    /// The arguments to `az` that register this cloud, from `cloud register` on. The Key Vault
    /// listener of `localhost` addressing has an address, not a DNS suffix to append to vault
    /// names, so that registration leaves the suffix unset.
    pub(super) fn azure_cli_arguments(&self) -> Vec<String> {
        let mut arguments: Vec<String> = [
            "cloud",
            "register",
            "--name",
            &self.name,
            "--endpoint-resource-manager",
            &self.resource_manager,
            "--endpoint-active-directory",
            &self.authority,
            "--endpoint-active-directory-resource-id",
            &self.audience,
            "--endpoint-microsoft-graph-resource-id",
            &self.graph,
        ]
        .map(str::to_owned)
        .into();
        if let Some(suffix) = &self.key_vault_suffix {
            arguments.extend(["--suffix-keyvault-dns".to_owned(), format!(".{suffix}")]);
        }
        arguments.push("--skip-endpoint-discovery".to_owned());
        arguments
    }

    /// The PowerShell command that adds this cloud to Azure PowerShell as an environment.
    fn add_az_environment(&self) -> String {
        let quote = |value: &str| azure_double_tls::powershell_string(value);
        let mut command = format!(
            "Add-AzEnvironment -Name {} -ResourceManagerEndpoint {} -ActiveDirectoryEndpoint {} \
             -ActiveDirectoryServiceEndpointResourceId {} -MicrosoftGraphUrl {} \
             -MicrosoftGraphEndpointResourceId {}",
            quote(&self.name),
            quote(&self.resource_manager),
            quote(&format!("{}/", self.authority)),
            quote(&self.audience),
            quote(&self.graph),
            quote(&self.graph),
        );
        if let Some(suffix) = &self.key_vault_suffix {
            command.push_str(" -AzureKeyVaultDnsSuffix ");
            command.push_str(&quote(suffix));
            command.push_str(" -AzureKeyVaultServiceEndpointResourceId ");
            command.push_str(&quote(&format!("https://{suffix}")));
        }
        command
    }
}

/// A client that keeps a list of clouds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Client {
    AzureCli,
    AzurePowerShell,
}

impl Client {
    const ALL: [Self; 2] = [Self::AzureCli, Self::AzurePowerShell];

    fn parse(name: &OsStr) -> Option<Self> {
        Self::ALL.into_iter().find(|client| name == client.name())
    }

    fn name(self) -> &'static str {
        match self {
            Self::AzureCli => "azure-cli",
            Self::AzurePowerShell => "azure-powershell",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::AzureCli => "the Azure CLI",
            Self::AzurePowerShell => "Azure PowerShell",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    Register,
    Unregister,
    Settings,
    /// `azure-double status`, which isn't in the `cloud` group but reads the same options.
    Status,
}

impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Register => "register",
            Self::Unregister => "unregister",
            Self::Settings => "settings",
            Self::Status => "status",
        }
    }
}

/// A parsed command line.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    command: Command,
    /// The portal address `--portal` gives, already checked to be one.
    portal: Option<String>,
    /// The clients `--client` names, or none to mean each installed client.
    clients: Vec<Client>,
    json: bool,
}

/// What one client's change came to.
struct Outcome {
    /// The client's entry in `--output json`.
    entry: Map<String, Value>,
    /// The line the text output ends the client's report with.
    line: String,
    failed: bool,
}

impl Outcome {
    fn new(client: Client, outcome: &str, line: String) -> Self {
        let mut entry = Map::new();
        entry.insert("client".to_owned(), json!(client.name()));
        entry.insert("outcome".to_owned(), json!(outcome));
        Self {
            entry,
            line,
            failed: false,
        }
    }

    fn failed(client: Client, error: String) -> Self {
        let entry = json!(error);
        let mut outcome = Self::new(client, "failed", error);
        outcome.entry.insert("error".to_owned(), entry);
        outcome.failed = true;
        outcome
    }

    fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.entry.insert(key.to_owned(), value.into());
        self
    }
}

/// `azure-double cloud register`, for `client` alone when one is given, with `--portal` when
/// `portal` isn't the default, as `platform`'s shell reads it, so it registers the cloud of the
/// instance whose portal is at `portal`.
fn register_command(platform: Platform, portal: &str, client: Option<Client>) -> String {
    let mut command = vec!["azure-double", "cloud", "register"];
    if let Some(client) = client {
        command.extend(["--client", client.name()]);
    }
    if portal.trim_end_matches('/') != DEFAULT_PORTAL.trim_end_matches('/') {
        command.extend(["--portal", portal]);
    }
    let command: Vec<String> = command.into_iter().map(str::to_owned).collect();
    settings::shell_command(platform, &command)
}

/// Runs `azure-double cloud` with the arguments after it.
pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    environment: &Environment,
) -> io::Result<ExitCode> {
    match parse(None, args) {
        Ok(Some(request)) if request.command == Command::Settings => {
            settings::run(&request, environment, Platform::current())
        }
        Ok(Some(request)) => change(&request, environment),
        Ok(None) => help(&format!("{HELP}{}", options::help(&options::options()))),
        Err(Usage(message, argument)) => usage_error(message, &argument, HELP_COMMAND),
    }
}

/// Runs `azure-double status` with the arguments after it.
pub(super) fn status(
    args: impl Iterator<Item = OsString>,
    environment: &Environment,
    registry: &Registry,
) -> io::Result<ExitCode> {
    match parse(Some(Command::Status), args) {
        Ok(Some(request)) => match registry.endpoints() {
            Ok(endpoints) => {
                let hosts: Vec<Host> =
                    Host::including(endpoints.iter().map(|endpoint| endpoint.host)).collect();
                let streams: Vec<(Host, &str)> = endpoints
                    .iter()
                    .filter_map(|endpoint| match endpoint.protocol {
                        Protocol::Http => None,
                        Protocol::Stream { scheme } => Some((endpoint.host, scheme)),
                    })
                    .collect();
                status::run(&request, environment, Platform::current(), &hosts, &streams)
            }
            Err(problem) => {
                writeln!(io::stderr().lock(), "{problem}")?;
                Ok(ExitCode::FAILURE)
            }
        },
        Ok(None) => help(STATUS_HELP),
        Err(Usage(message, argument)) => usage_error(message, &argument, STATUS_HELP_COMMAND),
    }
}

fn help(text: &str) -> io::Result<ExitCode> {
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

/// Runs `register` or `unregister`.
fn change(request: &Request, environment: &Environment) -> io::Result<ExitCode> {
    let Some(state) = state_directory(environment) else {
        writeln!(io::stderr().lock(), "{NO_STATE_DIRECTORY}")?;
        return Ok(ExitCode::FAILURE);
    };
    let portal = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let registration = if request.command == Command::Register {
        match running_registration(portal) {
            Ok(registration) => Some(registration),
            Err(message) => {
                writeln!(io::stderr().lock(), "{message}")?;
                return Ok(ExitCode::FAILURE);
            }
        }
    } else {
        None
    };
    let session = Session {
        request,
        registration,
        portal: portal.to_owned(),
        record: state.join(RECORD),
        state,
        configuration: environment
            .get(Variable::AzureConfigDir)
            .map(|directory| directory.to_string_lossy().into_owned()),
    };
    let clients = if request.clients.is_empty() {
        Client::ALL.to_vec()
    } else {
        request.clients.clone()
    };
    let mut outcomes = Vec::new();
    for client in clients {
        let named = !request.clients.is_empty();
        let outcome = match session.change(client) {
            Ok(Some(outcome)) => outcome,
            Ok(None) if named => Outcome::failed(
                client,
                format!(
                    "{} isn't installed, so azure-double cloud {} changed nothing in it.",
                    capitalized(client.label()),
                    request.command.name()
                ),
            ),
            Ok(None) => Outcome::new(
                client,
                "skipped",
                format!("Skipped {}: it isn't installed.", client.label()),
            )
            .with("reason", "not installed"),
            Err(error) => Outcome::failed(client, error),
        };
        if !request.json {
            if outcome.failed {
                writeln!(io::stderr().lock(), "{}", outcome.line)?;
            } else {
                writeln!(io::stdout().lock(), "{}", outcome.line)?;
            }
        }
        outcomes.push(outcome);
    }
    let failed = outcomes.iter().any(|outcome| outcome.failed);
    if request.json {
        let mut document = json!({
            "clients": outcomes.into_iter().map(|outcome| Value::Object(outcome.entry)).collect::<Vec<_>>(),
        });
        if let Some(registration) = &session.registration {
            document["cloud"] = json!(registration.name);
            document["portal"] = json!(portal);
        }
        let mut stdout = io::stdout().lock();
        serde_json::to_writer_pretty(&mut stdout, &document)?;
        writeln!(stdout)?;
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// The registration of the cloud the instance whose portal is at `url` serves, which its
/// `/api/status` reports from the same origins `start` prints.
pub(super) fn running_registration(url: &str) -> Result<Registration, String> {
    running_cloud(
        url,
        "so azure-double cloud register changed nothing",
        "register",
    )
    .map(|(_, registration)| registration)
}

/// The `/api/status` report of the instance whose portal is at `url`, and the registration of
/// the cloud it serves. When there's none, the error says why, that the command `unchanged`
/// describes did nothing, and how to `purpose` an instance that runs.
fn running_cloud(
    url: &str,
    unchanged: &str,
    purpose: &str,
) -> Result<(Value, Registration), String> {
    let pass = "pass --portal with the portal address 'azure-double start' prints";
    let portal = Portal::parse(url)
        .ok_or_else(|| format!("{url} isn't a loopback http:// address, {unchanged}."))?;
    let status = instance_status(&portal).map_err(|failure| match failure {
        NoStatus::Unreachable(error) => format!(
            "No Azure Double instance answers at {url} ({error}), {unchanged}. Start one with \
             'azure-double start', or {pass}."
        ),
        NoStatus::NoAnswer(error) => format!(
            "Something at {url} accepted the connection but didn't answer as Azure Double does \
             ({error}), {unchanged}. To {purpose} an instance that runs, {pass}."
        ),
        NoStatus::NotAzureDouble(status) => format!(
            "{url} didn't answer as Azure Double's portal does (status {status}), {unchanged}. \
             To {purpose} an instance that runs, {pass}."
        ),
    })?;
    let registration = Registration::from_json(&status["cloud"]).ok_or_else(|| {
        format!(
            "The instance at {url} doesn't run Resource Manager, the authority, and Microsoft \
             Graph, so it serves no cloud to {purpose}, {unchanged}. Start an instance that \
             runs them with 'azure-double start'."
        )
    })?;
    Ok((status, registration))
}

/// The cloud profile of the instance whose `/api/status` is `status`: the public profile under
/// the default, and under named addressing Azure Double's own cloud, which
/// [`CloudProfile::azure_double`] names after its suffix. `None` when the instance reports
/// named addressing without a valid cloud name.
fn cloud_profile(status: &Value) -> Option<CloudProfile> {
    if status["addressing"] == "named" {
        CloudProfile::azure_double(status["cloud"]["name"].as_str()?).ok()
    } else {
        Some(CloudProfile::public())
    }
}

/// Why the instance at a portal address gave no status report.
enum NoStatus {
    /// Nothing accepted the connection.
    Unreachable(io::Error),
    /// Something accepted the connection but didn't answer.
    NoAnswer(io::Error),
    /// Something answered with this status code, or with a body that isn't JSON.
    NotAzureDouble(u16),
}

/// What the running instance whose portal is at `portal` reports at `/api/status`.
fn instance_status(portal: &Portal) -> Result<Value, NoStatus> {
    let request = client::Request {
        method: "GET",
        path: "/api/status",
        if_match: None,
        body: None,
    };
    let answer = client::send(portal, &request).map_err(|failure| match failure {
        Failure::Unreachable(error) => NoStatus::Unreachable(error),
        Failure::NoAnswer(error) => NoStatus::NoAnswer(error),
    })?;
    (answer.status == 200)
        .then(|| serde_json::from_slice(&answer.body).ok())
        .flatten()
        .ok_or(NoStatus::NotAzureDouble(answer.status))
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}

/// A usage error: its message and the argument it names.
#[derive(Debug, PartialEq, Eq)]
struct Usage(&'static str, OsString);

/// Reads the arguments after `cloud`, or after `status` when `command` is
/// [`Command::Status`]. `None` means the help.
fn parse(
    mut command: Option<Command>,
    mut args: impl Iterator<Item = OsString>,
) -> Result<Option<Request>, Usage> {
    let mut portal = None;
    let mut clients = Vec::new();
    let mut json = false;
    let mut wants_help = false;
    while let Some(arg) = args.next() {
        let value = |args: &mut dyn Iterator<Item = OsString>| match args.next() {
            Some(value) if !value.is_empty() && !value.as_encoded_bytes().starts_with(b"-") => {
                Ok(value)
            }
            _ => Err(Usage("Missing a value for", arg.clone())),
        };
        if arg == "--help" && !wants_help {
            wants_help = true;
        } else if arg == "--portal"
            && portal.is_none()
            && matches!(
                command,
                Some(Command::Register | Command::Settings | Command::Status)
            )
        {
            let given = value(&mut args)?;
            match given.to_str().filter(|url| Portal::parse(url).is_some()) {
                Some(url) => portal = Some(url.to_owned()),
                None => {
                    return Err(Usage(
                        "--portal must be a loopback http:// address, such as \
                         http://127.0.0.1:7400/, not",
                        given,
                    ));
                }
            }
        } else if arg == "--client"
            && matches!(command, Some(Command::Register | Command::Unregister))
        {
            let given = value(&mut args)?;
            match Client::parse(&given) {
                Some(client) if !clients.contains(&client) => clients.push(client),
                Some(_) => return Err(Usage("Repeated client", given)),
                None => return Err(Usage("Unknown client", given)),
            }
        } else if arg == "--output" && !json && command.is_some() {
            let given = value(&mut args)?;
            if given != "json" {
                return Err(Usage("Unknown output format", given));
            }
            json = true;
        } else if command.is_none() && !wants_help {
            command = Some(match arg.to_str() {
                Some("register") => Command::Register,
                Some("unregister") => Command::Unregister,
                Some("settings") => Command::Settings,
                _ => return Err(Usage("Unknown cloud command or option", arg)),
            });
        } else {
            return Err(Usage("Unexpected argument", arg));
        }
    }
    let Some(command) = command.filter(|_| !wants_help) else {
        return Ok(None);
    };
    Ok(Some(Request {
        command,
        portal,
        clients,
        json,
    }))
}

/// One run of `register` or `unregister`.
struct Session<'a> {
    request: &'a Request,
    /// What `register` registers, or `None` for `unregister`, which reads what to remove from
    /// the record.
    registration: Option<Registration>,
    /// The portal `register` read the cloud from, which the record keeps for the undo of
    /// `unregister`.
    portal: String,
    state: PathBuf,
    record: PathBuf,
    /// `AZURE_CONFIG_DIR`, when it's set.
    configuration: Option<String>,
}

impl Session<'_> {
    /// Makes the change in `client`. `None` means the client isn't installed.
    fn change(&self, client: Client) -> Result<Option<Outcome>, String> {
        match (&self.registration, client) {
            (Some(registration), Client::AzureCli) => self.register_azure_cli(registration),
            (Some(registration), Client::AzurePowerShell) => {
                self.register_azure_powershell(registration)
            }
            (None, Client::AzureCli) => self.unregister_azure_cli(),
            (None, Client::AzurePowerShell) => self.unregister_azure_powershell(),
        }
    }

    /// States a change, unless the output is JSON, which lists it in the client's entry.
    fn announce(&self, change: &str, affects: &str, undo: &str) -> Result<(), String> {
        if self.request.json {
            return Ok(());
        }
        state_change(change, affects, undo).map_err(|error| error.to_string())
    }

    /// The command that registers again what `unregister` removes, from the instance whose
    /// portal `register` read.
    fn register_undo(client: Client, portal: &str) -> String {
        register_command(Platform::current(), portal, Some(client))
    }

    /// The command that removes what `register` adds.
    fn unregister_undo(client: Client) -> String {
        format!("azure-double cloud unregister --client {}", client.name())
    }

    /// The Azure CLI configuration directory, as the change names it.
    fn azure_cli_configuration(&self) -> String {
        self.configuration.clone().unwrap_or_else(|| {
            if cfg!(windows) {
                "%USERPROFILE%\\.azure".to_owned()
            } else {
                "~/.azure".to_owned()
            }
        })
    }

    /// The key of this configuration directory in the record.
    fn record_key(&self) -> String {
        self.configuration.clone().unwrap_or_default()
    }

    fn register_azure_cli(&self, registration: &Registration) -> Result<Option<Outcome>, String> {
        let cloud = registration.name.as_str();
        let client = Client::AzureCli;
        let Some(clouds) = azure_cli_clouds()? else {
            return Ok(None);
        };
        // The record is read, and written, before the client changes, so a record that can't be
        // read or written stops the command before it changes anything.
        let mut record = self.read_record()?;
        let recorded = record.azure_cli.get(&self.record_key()).cloned();
        if let Some(earlier) = recorded.as_ref().filter(|earlier| earlier.cloud != cloud) {
            return Err(format!(
                "The Azure CLI configuration in {} has the cloud {} from an earlier \
                 azure-double cloud register, so register changed nothing in it. Run \
                 'azure-double cloud unregister --client azure-cli' first.",
                self.azure_cli_configuration(),
                earlier.cloud
            ));
        }
        let active = active_cloud(&clouds)
            .unwrap_or(AZURE_CLI_DEFAULT_CLOUD)
            .to_owned();
        let existing = clouds.iter().find(|listed| listed["name"] == cloud);
        let undo = Self::unregister_undo(client);
        let affects = format!(
            "Azure CLI commands that use the configuration in {} send sign-ins and requests to \
             Azure Double until another cloud is selected.",
            self.azure_cli_configuration()
        );
        let change = match existing {
            Some(listed) if !same_azure_cli_cloud(listed, registration) => {
                return Err(azure_cli_other_endpoints(cloud, active == cloud));
            }
            Some(_) if active == cloud => {
                return Ok(Some(
                    Outcome::new(
                        client,
                        "unchanged",
                        format!(
                            "The Azure CLI already has the cloud {cloud} registered and \
                             selected. Nothing changed."
                        ),
                    )
                    .with("cloud", cloud)
                    .with("selected", true),
                ));
            }
            Some(_) => None,
            None => Some(format!(
                "Register the cloud {cloud} in the Azure CLI, with Resource Manager at {} and \
                 the authority at {}, and select it in place of {active}.",
                registration.resource_manager, registration.authority
            )),
        };
        let registers = change.is_some();
        // Unregister removes only a cloud register added, in this run or an earlier one, and
        // leaves one the person registered.
        let added = registers || recorded.as_ref().is_some_and(|earlier| earlier.added);
        let previous = recorded.map_or_else(|| active.clone(), |earlier| earlier.previous);
        record.azure_cli.insert(
            self.record_key(),
            AzureCliEntry {
                cloud: cloud.to_owned(),
                added,
                previous: previous.clone(),
                portal: self.portal.clone(),
            },
        );
        self.write_record(&record).map_err(|error| {
            format!("{error}, so azure-double cloud register changed nothing in the Azure CLI.")
        })?;
        let change = change.unwrap_or_else(|| {
            format!("Select the cloud {cloud} in the Azure CLI in place of {active}.")
        });
        self.announce(&change, &affects, &undo)?;
        let with_undo =
            |error: String| format!("{error}\nTo remove what register changed, run '{undo}'.");
        if registers {
            azure_cli(&registration.azure_cli_arguments()).map_err(with_undo)?;
        }
        azure_cli(&["cloud", "set", "--name", cloud]).map_err(with_undo)?;
        let line = if registers {
            format!("Registered the cloud {cloud} in the Azure CLI and selected it.")
        } else {
            format!("Selected the cloud {cloud} in the Azure CLI.")
        };
        Ok(Some(
            Outcome::new(
                client,
                if registers { "registered" } else { "selected" },
                line,
            )
            .with("cloud", cloud)
            .with("selected", true)
            .with("previous", previous)
            .with("change", change)
            .with("affects", affects)
            .with("undo", undo),
        ))
    }

    fn unregister_azure_cli(&self) -> Result<Option<Outcome>, String> {
        let client = Client::AzureCli;
        let Some(clouds) = azure_cli_clouds()? else {
            return Ok(None);
        };
        let mut record = self.read_record()?;
        let key = self.record_key();
        let Some(entry) = record.azure_cli.get(&key).cloned() else {
            return Ok(Some(Outcome::new(
                client,
                "unchanged",
                format!(
                    "azure-double cloud register added no cloud to the Azure CLI configuration \
                     in {}. Nothing changed.",
                    self.azure_cli_configuration()
                ),
            )));
        };
        let cloud = entry.cloud.as_str();
        if !clouds.iter().any(|listed| listed["name"] == cloud) {
            record.azure_cli.remove(&key);
            self.write_record(&record)?;
            return Ok(Some(
                Outcome::new(
                    client,
                    "unchanged",
                    format!("The Azure CLI has no cloud named {cloud}. Nothing changed."),
                )
                .with("cloud", cloud),
            ));
        }
        // Writing the record as it is before the client changes shows that it can be written
        // once the client has changed.
        self.write_record(&record).map_err(|error| {
            format!("{error}, so azure-double cloud unregister changed nothing in the Azure CLI.")
        })?;
        let selected = active_cloud(&clouds) == Some(cloud);
        let restore = selected.then(|| {
            Some(entry.previous.as_str())
                .filter(|previous| {
                    *previous != cloud && clouds.iter().any(|listed| listed["name"] == *previous)
                })
                .unwrap_or(AZURE_CLI_DEFAULT_CLOUD)
                .to_owned()
        });
        if !entry.added && restore.is_none() {
            record.azure_cli.remove(&key);
            self.write_record(&record)?;
            return Ok(Some(
                Outcome::new(
                    client,
                    "unchanged",
                    format!(
                        "The Azure CLI no longer selects the cloud {cloud}, and register didn't \
                         add it, so it stays. Nothing changed."
                    ),
                )
                .with("cloud", cloud),
            ));
        }
        let (change, line) = azure_cli_unregister_texts(cloud, restore.as_deref(), entry.added);
        let affects = format!(
            "Azure CLI commands that use the configuration in {} no longer reach Azure Double.",
            self.azure_cli_configuration()
        );
        let undo = Self::register_undo(client, &entry.portal);
        self.announce(&change, &affects, &undo)?;
        if let Some(previous) = &restore {
            azure_cli(&["cloud", "set", "--name", previous])?;
        }
        if entry.added {
            azure_cli(&["cloud", "unregister", "--name", cloud])?;
        }
        record.azure_cli.remove(&key);
        self.write_record(&record)?;
        let mut outcome = Outcome::new(
            client,
            if entry.added {
                "unregistered"
            } else {
                "restored"
            },
            line,
        )
        .with("cloud", cloud)
        .with("removed", entry.added)
        .with("change", change)
        .with("affects", affects)
        .with("undo", undo);
        if let Some(previous) = restore {
            outcome = outcome.with("restored", previous);
        }
        Ok(Some(outcome))
    }

    fn register_azure_powershell(
        &self,
        registration: &Registration,
    ) -> Result<Option<Outcome>, String> {
        let cloud = registration.name.as_str();
        let client = Client::AzurePowerShell;
        let Some(found) = azure_powershell_state(cloud)? else {
            return Ok(None);
        };
        let mut record = self.read_record()?;
        let recorded = record.azure_powershell.clone();
        if let Some(earlier) = recorded
            .as_ref()
            .filter(|earlier| earlier.environment != cloud)
        {
            return Err(format!(
                "Azure PowerShell has the environment {} from an earlier azure-double cloud \
                 register, so register changed nothing in it. Run 'azure-double cloud \
                 unregister --client azure-powershell' first.",
                earlier.environment
            ));
        }
        let sign_in = format!("Connect-AzAccount -Environment {cloud}");
        if let Some(environment) = found.environment {
            if same_az_environment(&environment, registration) {
                return Ok(Some(
                    Outcome::new(
                        client,
                        "unchanged",
                        format!(
                            "Azure PowerShell already has the environment {cloud}. Nothing \
                             changed. Sign in to use it: {sign_in}"
                        ),
                    )
                    .with("cloud", cloud)
                    .with("signIn", sign_in),
                ));
            }
            return Err(format!(
                "Azure PowerShell already has an environment named {cloud} with other endpoints, \
                 so azure-double cloud register changed nothing in it. To remove that \
                 environment, run 'Remove-AzEnvironment -Name {cloud}', then run register again."
            ));
        }
        let previous = match recorded {
            Some(earlier) => earlier.previous_context,
            None => found
                .context
                .filter(|context| context.environment != cloud)
                .map(|context| context.name),
        };
        record.azure_powershell = Some(AzurePowerShellEntry {
            environment: cloud.to_owned(),
            previous_context: previous.clone(),
            portal: self.portal.clone(),
        });
        self.write_record(&record).map_err(|error| {
            format!("{error}, so azure-double cloud register changed nothing in Azure PowerShell.")
        })?;
        let undo = Self::unregister_undo(client);
        let selects = format!(
            "Azure PowerShell lists the environment {cloud} for this user. Register doesn't \
             select it: a session uses it once it signs in with {sign_in}, which makes its \
             context the default."
        );
        let affects = match &previous {
            Some(previous) => format!(
                "{selects} Unregister selects the context {previous}, the default now, again."
            ),
            None => selects,
        };
        let change = format!(
            "Add the environment {cloud} to Azure PowerShell, with Resource Manager at {} and the \
             authority at {}.",
            registration.resource_manager, registration.authority
        );
        self.announce(&change, &affects, &undo)?;
        azure_powershell(&format!("{} | Out-Null", registration.add_az_environment()))
            .and_then(|ran| {
                ran.ok_or_else(|| "Azure PowerShell stopped being available.".to_owned())
            })
            .map_err(|error| format!("{error}\nTo remove what register changed, run '{undo}'."))?;
        let mut outcome = Outcome::new(
            client,
            "registered",
            format!(
                "Added the environment {cloud} to Azure PowerShell. Next, sign in to use it: \
                 {sign_in}"
            ),
        )
        .with("cloud", cloud)
        .with("selected", false)
        .with("signIn", sign_in)
        .with("change", change)
        .with("affects", affects);
        if let Some(previous) = previous {
            outcome = outcome.with("previous", previous);
        }
        Ok(Some(outcome.with("undo", undo)))
    }

    fn unregister_azure_powershell(&self) -> Result<Option<Outcome>, String> {
        let client = Client::AzurePowerShell;
        let mut record = self.read_record()?;
        let Some(entry) = record.azure_powershell.clone() else {
            return Ok(azure_powershell("$null")?.map(|_| {
                Outcome::new(
                    client,
                    "unchanged",
                    "azure-double cloud register added no environment to Azure PowerShell. \
                     Nothing changed."
                        .to_owned(),
                )
            }));
        };
        let cloud = entry.environment.as_str();
        let Some(found) = azure_powershell_state(cloud)? else {
            return Ok(None);
        };
        if found.environment.is_none() {
            record.azure_powershell = None;
            self.write_record(&record)?;
            return Ok(Some(
                Outcome::new(
                    client,
                    "unchanged",
                    format!("Azure PowerShell has no environment named {cloud}. Nothing changed."),
                )
                .with("cloud", cloud),
            ));
        }
        self.write_record(&record).map_err(|error| {
            format!(
                "{error}, so azure-double cloud unregister changed nothing in Azure PowerShell."
            )
        })?;
        let selected = found
            .context
            .as_ref()
            .is_some_and(|context| context.environment == cloud);
        let restore = entry
            .previous_context
            .filter(|previous| selected && found.contexts.contains(previous));
        let quote = azure_double_tls::powershell_string;
        let change = match &restore {
            Some(previous) => format!(
                "Select the context {previous} in Azure PowerShell, then remove the environment \
                 {cloud} from it."
            ),
            None => format!("Remove the environment {cloud} from Azure PowerShell."),
        };
        let undo = Self::register_undo(client, &entry.portal);
        let affects =
            format!("Azure PowerShell sessions can no longer sign in with -Environment {cloud}.");
        self.announce(&change, &affects, &undo)?;
        let select = restore
            .as_ref()
            .map(|previous| format!("Select-AzContext -Name {} | Out-Null; ", quote(previous)))
            .unwrap_or_default();
        azure_powershell(&format!(
            "{select}Remove-AzEnvironment -Name {} | Out-Null",
            quote(cloud)
        ))?
        .ok_or_else(|| "Azure PowerShell stopped being available.".to_owned())?;
        record.azure_powershell = None;
        self.write_record(&record)?;
        let line = match &restore {
            Some(previous) => format!(
                "Selected the context {previous} in Azure PowerShell and removed the environment \
                 {cloud}."
            ),
            None => format!("Removed the environment {cloud} from Azure PowerShell."),
        };
        let mut outcome = Outcome::new(client, "unregistered", line)
            .with("cloud", cloud)
            .with("change", change)
            .with("affects", affects)
            .with("undo", undo);
        if let Some(previous) = restore {
            outcome = outcome.with("restored", previous);
        }
        Ok(Some(outcome))
    }

    /// Reads the record. A record that can't be read stops the command before it changes
    /// anything, since without it `unregister` can't tell what to remove or select again.
    fn read_record(&self) -> Result<Record, String> {
        let command = self.request.command.name();
        match fs::read(&self.record) {
            Ok(bytes) => Record::from_json(&bytes).ok_or_else(|| {
                format!(
                    "{} isn't a record Azure Double wrote, so azure-double cloud {command} \
                     changed nothing. It records what register changed in each client. Move it \
                     aside, then run the command again.",
                    self.record.display()
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(error) => Err(format!(
                "Could not read {} ({error}), so azure-double cloud {command} changed nothing.",
                self.record.display()
            )),
        }
    }

    /// Writes the record, or removes it when it's empty.
    fn write_record(&self, record: &Record) -> Result<(), String> {
        let failed =
            |error: io::Error| format!("Could not write {} ({error})", self.record.display());
        if record.azure_cli.is_empty() && record.azure_powershell.is_none() {
            return match fs::remove_file(&self.record) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(error)),
                _ => Ok(()),
            };
        }
        create_state_directory(&self.state).map_err(failed)?;
        let temporary = self.record.with_extension("json.tmp");
        let text =
            serde_json::to_vec_pretty(&record.to_json()).map_err(|error| error.to_string())?;
        fs::write(&temporary, text)
            .and_then(|()| fs::rename(&temporary, &self.record))
            .map_err(failed)
    }
}

/// The cloud `register` selected in one Azure CLI configuration, whether `register` added it,
/// the cloud selected before, and the portal of the instance the cloud came from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AzureCliEntry {
    cloud: String,
    /// Whether `register` ran `az cloud register`. When it didn't, the cloud was there before,
    /// so `unregister` selects the previous cloud again and leaves this one.
    added: bool,
    previous: String,
    portal: String,
}

/// The environment `register` added to Azure PowerShell, and the name of the default context
/// before, when there was one on another environment, and the portal of the instance the
/// environment came from.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AzurePowerShellEntry {
    environment: String,
    previous_context: Option<String>,
    portal: String,
}

/// What `register` added to each client, and what each had selected, which `unregister` removes
/// and selects again.
#[derive(Default, Debug, PartialEq, Eq)]
struct Record {
    /// For each Azure CLI configuration directory, by `AZURE_CONFIG_DIR` or `""` for the
    /// default one.
    azure_cli: BTreeMap<String, AzureCliEntry>,
    azure_powershell: Option<AzurePowerShellEntry>,
}

impl Record {
    fn from_json(bytes: &[u8]) -> Option<Self> {
        let document: Value = serde_json::from_slice(bytes).ok()?;
        let text = |value: &Value, key: &str| -> Option<String> {
            Some(value.get(key)?.as_str()?.to_owned())
        };
        let mut azure_cli = BTreeMap::new();
        if let Some(configurations) = document.get("azureCli") {
            for (directory, entry) in configurations.as_object()? {
                let entry = AzureCliEntry {
                    cloud: text(entry, "cloud")?,
                    added: entry.get("added")?.as_bool()?,
                    previous: text(entry, "previous")?,
                    portal: text(entry, "portal")?,
                };
                azure_cli.insert(directory.clone(), entry);
            }
        }
        let azure_powershell = match document.get("azurePowerShell") {
            Some(entry) => Some(AzurePowerShellEntry {
                environment: text(entry, "environment")?,
                previous_context: match entry.get("previousContext") {
                    None | Some(Value::Null) => None,
                    Some(context) => Some(context.as_str()?.to_owned()),
                },
                portal: text(entry, "portal")?,
            }),
            None => None,
        };
        Some(Self {
            azure_cli,
            azure_powershell,
        })
    }

    fn to_json(&self) -> Value {
        let mut document = Map::new();
        if !self.azure_cli.is_empty() {
            let configurations: Map<String, Value> = self
                .azure_cli
                .iter()
                .map(|(directory, entry)| {
                    (
                        directory.clone(),
                        json!({
                            "cloud": entry.cloud,
                            "added": entry.added,
                            "previous": entry.previous,
                            "portal": entry.portal,
                        }),
                    )
                })
                .collect();
            document.insert("azureCli".to_owned(), Value::Object(configurations));
        }
        if let Some(entry) = &self.azure_powershell {
            document.insert(
                "azurePowerShell".to_owned(),
                json!({
                    "environment": entry.environment,
                    "previousContext": entry.previous_context,
                    "portal": entry.portal,
                }),
            );
        }
        Value::Object(document)
    }
}

#[cfg(unix)]
fn create_state_directory(state: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(state)
}

#[cfg(not(unix))]
fn create_state_directory(state: &Path) -> io::Result<()> {
    fs::create_dir_all(state)
}

/// The program that runs the Azure CLI.
pub(super) const AZURE_CLI: &str = if cfg!(windows) { "az.cmd" } else { "az" };

/// The settings that keep the Azure CLI and PowerShell from sending telemetry or
/// checking for a newer version while Azure Double runs them, so no data leaves the machine
/// (P2). They apply only to the programs Azure Double starts and change no setting of the
/// person's. Azure PowerShell's own data collection is turned off in the same process by
/// [`azure_powershell`]. Azure PowerShell documents the `CheckForUpgrade` option but not its
/// variable, `AZUREPS_CHECK_FOR_UPGRADE`. A version without the option ignores the variable.
const CLIENT_OPT_OUTS: [(&str, &str); 5] = [
    ("AZURE_CORE_COLLECT_TELEMETRY", "false"),
    ("AZURE_CORE_CHECK_VERSION", "false"),
    ("POWERSHELL_TELEMETRY_OPTOUT", "1"),
    ("POWERSHELL_UPDATECHECK", "Off"),
    ("AZUREPS_CHECK_FOR_UPGRADE", "false"),
];

/// Runs `program` with `args` and [`CLIENT_OPT_OUTS`]. `None` means the program isn't
/// installed.
fn run_program(program: &str, args: &[&str]) -> Result<Option<process::Output>, String> {
    match client_command(program).args(args).output() {
        Ok(output) => Ok(Some(output)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Could not run {program}: {error}")),
    }
}

/// Starts a client with process-only telemetry and update opt-outs and no interactive input.
pub(super) fn client_command(program: impl AsRef<OsStr>) -> process::Command {
    let mut command = process::Command::new(program);
    command.envs(CLIENT_OPT_OUTS).stdin(Stdio::null());
    command
}

/// Runs `az` with `args`, and fails with its error output when it fails.
fn azure_cli<S: AsRef<str>>(args: &[S]) -> Result<String, String> {
    let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let output = run_program(AZURE_CLI, &args)?
        .ok_or_else(|| "The Azure CLI stopped being available.".to_owned())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "az {} failed ({}):\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        ))
    }
}

/// The Azure CLI's clouds, or `None` when it isn't installed.
fn azure_cli_clouds() -> Result<Option<Vec<Value>>, String> {
    if run_program(AZURE_CLI, &["version", "--output", "none"])?.is_none() {
        return Ok(None);
    }
    let listed = azure_cli(&["cloud", "list", "--output", "json"])?;
    match serde_json::from_str::<Value>(&listed) {
        Ok(Value::Array(clouds)) => Ok(Some(clouds)),
        _ => Err(format!(
            "az cloud list printed something other than a list:\n{listed}"
        )),
    }
}

fn active_cloud(clouds: &[Value]) -> Option<&str> {
    clouds
        .iter()
        .find(|cloud| cloud["isActive"] == true)
        .and_then(|cloud| cloud["name"].as_str())
}

/// The change unregister announces in the Azure CLI, and the line it reports once it's made,
/// for a cloud it selects `restore` in place of, and removes when register `added` it.
fn azure_cli_unregister_texts(cloud: &str, restore: Option<&str>, added: bool) -> (String, String) {
    match (restore, added) {
        (Some(previous), true) => (
            format!(
                "Select the cloud {previous} in the Azure CLI, then remove the cloud {cloud} \
                 from it."
            ),
            format!(
                "Selected the cloud {previous} in the Azure CLI and removed the cloud {cloud}."
            ),
        ),
        (Some(previous), false) => (
            format!(
                "Select the cloud {previous} in the Azure CLI in place of {cloud}, which stays \
                 registered: register didn't add it."
            ),
            format!("Selected the cloud {previous} in the Azure CLI."),
        ),
        (None, _) => (
            format!("Remove the cloud {cloud} from the Azure CLI."),
            format!("Removed the cloud {cloud} from the Azure CLI."),
        ),
    }
}

/// Two endpoints are the same when they differ at most by a trailing `/`.
fn same_endpoint(listed: &Value, expected: &str) -> bool {
    listed
        .as_str()
        .is_some_and(|listed| listed.trim_end_matches('/') == expected.trim_end_matches('/'))
}

/// The refusal when the Azure CLI has a cloud named `cloud` with other endpoints. Register didn't
/// add that cloud, so `cloud unregister` wouldn't remove it: the message names the Azure CLI's own
/// commands, which refuse to unregister the selected cloud.
fn azure_cli_other_endpoints(cloud: &str, selected: bool) -> String {
    if selected {
        format!(
            "The Azure CLI already has a cloud named {cloud} with other endpoints, and has \
             it selected, so azure-double cloud register changed nothing in it. To remove that \
             cloud, run 'az cloud set --name {AZURE_CLI_DEFAULT_CLOUD}', then 'az cloud \
             unregister --name {cloud}', then run register again."
        )
    } else {
        format!(
            "The Azure CLI already has a cloud named {cloud} with other endpoints, so \
             azure-double cloud register changed nothing in it. To remove that cloud, run 'az \
             cloud unregister --name {cloud}', then run register again."
        )
    }
}

/// Whether a cloud `az cloud list` lists has this registration's endpoints.
fn same_azure_cli_cloud(cloud: &Value, registration: &Registration) -> bool {
    let endpoints = &cloud["endpoints"];
    let suffix = cloud["suffixes"]["keyvaultDns"]
        .as_str()
        .map(|suffix| suffix.trim_start_matches('.'));
    same_endpoint(
        &endpoints["resourceManager"],
        &registration.resource_manager,
    ) && same_endpoint(&endpoints["activeDirectory"], &registration.authority)
        && endpoints["activeDirectoryResourceId"] == registration.audience.as_str()
        && same_endpoint(&endpoints["microsoftGraphResourceId"], &registration.graph)
        && suffix == registration.key_vault_suffix.as_deref()
}

/// Whether an environment Azure PowerShell lists has this registration's endpoints.
fn same_az_environment(environment: &Value, registration: &Registration) -> bool {
    same_endpoint(
        &environment["ResourceManagerUrl"],
        &registration.resource_manager,
    ) && same_endpoint(
        &environment["ActiveDirectoryAuthority"],
        &registration.authority,
    ) && environment["ActiveDirectoryServiceEndpointResourceId"] == registration.audience.as_str()
}

/// The marker Azure Double's PowerShell scripts start each line they report with, so the
/// lines Azure PowerShell prints itself don't count.
const MARKER: &str = "azure-double:";

/// The PowerShell programs that may have Az.Accounts, in the order they're tried. On Windows,
/// Windows PowerShell keeps its modules apart from PowerShell 7's, so Az.Accounts may be
/// installed for either.
const POWERSHELLS: &[&str] = if cfg!(windows) {
    &["pwsh", "powershell"]
} else {
    &["pwsh"]
};

/// What one PowerShell program has.
#[derive(Debug, PartialEq, Eq)]
enum Found<T> {
    /// The program isn't installed.
    Missing,
    /// The program runs, without Az.Accounts.
    Absent,
    /// The program runs with Az.Accounts, and this is what it printed.
    Present(T),
}

/// Runs `run` with each program in turn until one has Az.Accounts. `None` means none has.
fn first_with_az_accounts<T>(
    programs: &[&str],
    mut run: impl FnMut(&str) -> Result<Found<T>, String>,
) -> Result<Option<T>, String> {
    for program in programs {
        if let Found::Present(printed) = run(program)? {
            return Ok(Some(printed));
        }
    }
    Ok(None)
}

/// The lines a script printed after [`MARKER`].
fn marked_lines(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| line.trim_end().strip_prefix(MARKER).map(str::to_owned))
        .collect()
}

/// Runs `script` in PowerShell with Az.Accounts imported. The outer `None` means PowerShell or
/// Az.Accounts isn't installed. The lines are the ones the script prints after [`MARKER`].
///
/// Before the script, `Update-AzConfig -EnableDataCollection $false -Scope Process` turns off
/// Azure PowerShell's data collection for this process only, so no telemetry leaves the machine
/// (P2) and the person's own setting stays as it is.
fn azure_powershell(script: &str) -> Result<Option<Vec<String>>, String> {
    let script = format!(
        "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; \
         if (-not (Get-Module -ListAvailable -Name Az.Accounts)) {{ '{MARKER}absent'; exit 0 }}; \
         Import-Module Az.Accounts -WarningAction SilentlyContinue | Out-Null; \
         Update-AzConfig -EnableDataCollection $false -Scope Process | Out-Null; {script}; \
         '{MARKER}done'"
    );
    let args = [
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ];
    let found = first_with_az_accounts(POWERSHELLS, |program| {
        let Some(output) = run_program(program, &args)? else {
            return Ok(Found::Missing);
        };
        let lines = marked_lines(&output.stdout);
        Ok(if lines.first().is_some_and(|line| line == "absent") {
            Found::Absent
        } else {
            Found::Present((output, lines))
        })
    })?;
    let Some((output, lines)) = found else {
        return Ok(None);
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || lines.last().is_none_or(|line| line != "done") {
        return Err(format!(
            "Azure PowerShell failed ({}):\n{}{}",
            output.status,
            stdout.trim_end(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    Ok(Some(lines))
}

/// Azure PowerShell's default context: its name and the environment it signs in to.
struct Context {
    name: String,
    environment: String,
}

/// What Azure PowerShell holds that `register` and `unregister` read.
struct AzurePowerShell {
    /// The environment named for Azure Double's cloud.
    environment: Option<Value>,
    /// The default context.
    context: Option<Context>,
    /// The name of each context.
    contexts: Vec<String>,
}

/// What Azure PowerShell holds for Azure Double's cloud, or `None` when it isn't installed.
fn azure_powershell_state(cloud: &str) -> Result<Option<AzurePowerShell>, String> {
    let Some(lines) = azure_powershell(&format!(
        "$environment = Get-AzEnvironment -Name {}; $context = Get-AzContext; \
         '{MARKER}' + (@{{ environment = ($environment | Select-Object ResourceManagerUrl, \
         ActiveDirectoryAuthority, ActiveDirectoryServiceEndpointResourceId); context = if \
         ($context) {{ @{{ name = $context.Name; environment = $context.Environment.Name }} }}; \
         contexts = @(Get-AzContext -ListAvailable | ForEach-Object Name) }} | ConvertTo-Json \
         -Compress -Depth 3)",
        azure_double_tls::powershell_string(cloud)
    ))?
    else {
        return Ok(None);
    };
    let [listed, _] = lines.as_slice() else {
        return Err(format!(
            "Azure PowerShell printed unexpected lines: {lines:?}"
        ));
    };
    let unreadable = |error: String| {
        format!("Azure PowerShell listed something Azure Double can't read: {error}")
    };
    let mut listed: Value =
        serde_json::from_str(listed).map_err(|error| unreadable(error.to_string()))?;
    let context = match &listed["context"] {
        Value::Null => None,
        context => Some(Context {
            name: context["name"].as_str().unwrap_or_default().to_owned(),
            environment: context["environment"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        }),
    };
    let contexts = match listed["contexts"].take() {
        Value::Null => Vec::new(),
        Value::String(name) => vec![name],
        contexts => {
            serde_json::from_value(contexts).map_err(|error| unreadable(error.to_string()))?
        }
    };
    Ok(Some(AzurePowerShell {
        environment: Some(listed["environment"].take())
            .filter(|environment| !environment.is_null()),
        context,
        contexts,
    }))
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use azure_double_provider::cloud::CloudProfile;
    use azure_double_provider::{Host, Origins};

    use super::{
        AzureCliEntry, AzurePowerShellEntry, Client, Command, Found, Platform, Record,
        Registration, Request, Usage, first_with_az_accounts, parse, register_command,
    };

    fn parsed(args: &[&str]) -> Result<Option<Request>, Usage> {
        parse(None, args.iter().map(OsString::from))
    }

    /// Each option's summary names the commands that accept it and no others, so the help and
    /// the guide say where each option works.
    #[test]
    fn each_option_s_summary_names_the_commands_that_accept_it() {
        let commands = [
            Command::Register,
            Command::Unregister,
            Command::Settings,
            Command::Status,
        ];
        for option in super::options::options() {
            let args: Vec<&str> = option
                .usage
                .split(' ')
                .map(|word| match word {
                    "<url>" => "http://127.0.0.1:7400/",
                    "<client>" => "azure-cli",
                    word => word,
                })
                .collect();
            let accepting: Vec<&str> = commands
                .into_iter()
                .filter(|&command| {
                    let accepted = if command == Command::Status {
                        parse(Some(command), args.iter().map(OsString::from))
                    } else {
                        parsed(&[&[command.name()], args.as_slice()].concat())
                    };
                    matches!(accepted, Ok(Some(_)))
                })
                .map(Command::name)
                .collect();
            let named: Vec<&str> = commands
                .into_iter()
                .map(Command::name)
                .filter(|name| {
                    option
                        .summary
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| word == *name)
                })
                .collect();
            assert_eq!(named, accepting, "{}", option.usage);
        }
    }

    /// The register command names the portal it was read from unless it's the default, quoted
    /// for each shell, so the shell passes it to `azure-double` unchanged.
    #[test]
    fn the_register_command_keeps_a_portal_that_is_not_the_default() {
        for platform in [Platform::Linux, Platform::MacOs, Platform::Windows] {
            for portal in ["http://127.0.0.1:7400/", "http://127.0.0.1:7400"] {
                assert_eq!(
                    register_command(platform, portal, None),
                    "azure-double cloud register"
                );
            }
        }
        assert_eq!(
            register_command(
                Platform::Linux,
                "http://127.0.0.1:17400/",
                Some(Client::AzureCli)
            ),
            "azure-double cloud register --client azure-cli --portal http://127.0.0.1:17400/"
        );
        assert_eq!(
            register_command(Platform::MacOs, "http://[::1]:17400/", None),
            "azure-double cloud register --portal 'http://[::1]:17400/'"
        );
        assert_eq!(
            register_command(Platform::Windows, "http://[::1]:17400/", None),
            "azure-double cloud register --portal 'http://[::1]:17400/'"
        );
    }

    #[test]
    fn registration_names_the_listeners_it_is_given_ports_and_all() {
        let registration = Registration::for_listeners(
            &CloudProfile::public(),
            "https://localhost:17401/",
            "https://localhost:17402/",
            "https://localhost:17403/",
            None,
        );
        assert_eq!(
            registration.azure_cli_arguments().join(" "),
            "cloud register --name AzureDouble --endpoint-resource-manager \
             https://localhost:17401/ --endpoint-active-directory https://localhost:17402 \
             --endpoint-active-directory-resource-id https://management.core.windows.net/ \
             --endpoint-microsoft-graph-resource-id https://localhost:17403/ \
             --skip-endpoint-discovery"
        );
    }

    #[test]
    fn a_wildcard_key_vault_origin_registers_its_dns_suffix() {
        let origins = Origins::new(vec![
            (Host::ResourceManager, "https://localhost:17401/".to_owned()),
            (Host::Authority, "https://localhost:17402/".to_owned()),
            (Host::Graph, "https://localhost:17403/".to_owned()),
            (
                Host::KeyVault,
                "https://*.vault.azure-double.localhost:17404/".to_owned(),
            ),
        ]);
        let registration = Registration::of(&origins).expect("the cloud's hosts run");
        assert_eq!(
            registration.azure_cli_arguments().join(" "),
            "cloud register --name AzureDouble --endpoint-resource-manager \
             https://localhost:17401/ --endpoint-active-directory https://localhost:17402 \
             --endpoint-active-directory-resource-id https://management.core.windows.net/ \
             --endpoint-microsoft-graph-resource-id https://localhost:17403/ \
             --suffix-keyvault-dns .vault.azure-double.localhost:17404 --skip-endpoint-discovery"
        );
        assert_eq!(
            registration.add_az_environment(),
            "Add-AzEnvironment -Name 'AzureDouble' -ResourceManagerEndpoint \
             'https://localhost:17401/' -ActiveDirectoryEndpoint 'https://localhost:17402/' \
             -ActiveDirectoryServiceEndpointResourceId 'https://management.core.windows.net/' \
             -MicrosoftGraphUrl 'https://localhost:17403/' -MicrosoftGraphEndpointResourceId \
             'https://localhost:17403/' -AzureKeyVaultDnsSuffix \
             'vault.azure-double.localhost:17404' -AzureKeyVaultServiceEndpointResourceId \
             'https://vault.azure-double.localhost:17404'"
        );
        assert_eq!(
            Registration::from_json(&registration.to_json()),
            Some(registration)
        );
    }

    /// Under Azure Double's own cloud, the registration adds the Key Vault DNS suffix, and gives
    /// Azure PowerShell the resource a vault under it challenges for: the suffix, such as
    /// `vault.<name-suffix>` with the vault's port, after `https://`. Azure PowerShell asks for
    /// Key Vault tokens for that resource, so any other value fails its sign-in to the vault.
    #[test]
    fn named_registration_adds_the_key_vault_suffix() {
        for (label, resource) in [
            ("vault", "https://vault.team.localhost:17404"),
            ("keys", "https://keys.team.localhost:17404"),
        ] {
            let origins = Origins::new(vec![
                (
                    Host::ResourceManager,
                    "https://management.team.localhost:17401/".to_owned(),
                ),
                (
                    Host::Authority,
                    "https://login.team.localhost:17402/".to_owned(),
                ),
                (
                    Host::Graph,
                    "https://graph.team.localhost:17403/".to_owned(),
                ),
                (
                    Host::KeyVault,
                    format!("https://*.{label}.team.localhost:17404/"),
                ),
            ])
            .with_cloud(CloudProfile::azure_double("team.localhost").expect("a valid suffix"));
            let registration = Registration::of(&origins).expect("the cloud's hosts run");
            assert_eq!(
                registration.azure_cli_arguments().join(" "),
                format!(
                    "cloud register --name team.localhost --endpoint-resource-manager \
                     https://management.team.localhost:17401/ --endpoint-active-directory \
                     https://login.team.localhost:17402 --endpoint-active-directory-resource-id \
                     https://management.team.localhost/ --endpoint-microsoft-graph-resource-id \
                     https://graph.team.localhost:17403/ --suffix-keyvault-dns \
                     .{label}.team.localhost:17404 --skip-endpoint-discovery"
                )
            );
            assert!(
                registration.add_az_environment().ends_with(&format!(
                    " -AzureKeyVaultDnsSuffix '{label}.team.localhost:17404' \
                     -AzureKeyVaultServiceEndpointResourceId '{resource}'"
                )),
                "{}",
                registration.add_az_environment()
            );
        }
    }

    #[test]
    fn the_record_reads_back_what_it_writes_and_refuses_anything_else() {
        let mut record = Record::default();
        record.azure_cli.insert(
            String::new(),
            AzureCliEntry {
                cloud: "AzureDouble".to_owned(),
                added: true,
                previous: "AzureChinaCloud".to_owned(),
                portal: "http://127.0.0.1:17400/".to_owned(),
            },
        );
        record.azure_powershell = Some(AzurePowerShellEntry {
            environment: "AzureDouble".to_owned(),
            previous_context: None,
            portal: "http://127.0.0.1:7400/".to_owned(),
        });
        let written = serde_json::to_vec(&record.to_json()).expect("JSON");
        assert_eq!(Record::from_json(&written), Some(record));
        for unreadable in [
            &b"not json"[..],
            br#"{"azureCli":{"":"AzureCloud"}}"#,
            br#"{"azureCli":{"":{"cloud":"AzureDouble","previous":"AzureCloud"}}}"#,
            br#"{"azureCli":{"":{"cloud":"AzureDouble","previous":"AzureCloud","portal":"http://127.0.0.1:7400/"}}}"#,
            br#"{"azurePowerShell":{"previousContext":"previous"}}"#,
        ] {
            assert_eq!(Record::from_json(unreadable), None);
        }
    }

    #[test]
    fn each_powershell_is_tried_until_one_has_az_accounts() {
        let programs = ["pwsh", "powershell"];
        for (pwsh, expected) in [
            (Found::Missing, Some("powershell")),
            (Found::Absent, Some("powershell")),
            (Found::Present("pwsh"), Some("pwsh")),
        ] {
            let mut pwsh = Some(pwsh);
            let mut tried = Vec::new();
            let found = first_with_az_accounts(&programs, |program| {
                tried.push(program.to_owned());
                Ok(match program {
                    "pwsh" => pwsh.take().expect("pwsh runs once"),
                    _ => Found::Present("powershell"),
                })
            });
            assert_eq!(found, Ok(expected));
            let all_tried = expected == Some("powershell");
            assert_eq!(tried.len(), if all_tried { 2 } else { 1 }, "{tried:?}");
        }
        let found = first_with_az_accounts(&programs, |_| Ok(Found::<()>::Absent));
        assert_eq!(found, Ok(None));
    }

    #[test]
    fn register_reads_the_portal_clients_and_output() {
        assert_eq!(
            parsed(&[
                "register",
                "--portal",
                "http://127.0.0.1:17400/",
                "--client",
                "azure-powershell",
                "--output",
                "json"
            ]),
            Ok(Some(Request {
                command: Command::Register,
                portal: Some("http://127.0.0.1:17400/".to_owned()),
                clients: vec![Client::AzurePowerShell],
                json: true,
            }))
        );
        assert_eq!(
            parsed(&["unregister"]),
            Ok(Some(Request {
                command: Command::Unregister,
                portal: None,
                clients: Vec::new(),
                json: false,
            }))
        );
        assert_eq!(parsed(&[]), Ok(None));
        assert_eq!(parsed(&["register", "--help"]), Ok(None));
    }

    #[test]
    fn register_refuses_portals_off_the_machine_and_options_it_does_not_take() {
        for (args, message) in [
            (
                &["register", "--portal", "http://example.com:7400/"][..],
                "--portal must be a loopback http:// address, such as http://127.0.0.1:7400/, not",
            ),
            (
                &["unregister", "--portal", "http://127.0.0.1:7400/"],
                "Unexpected argument",
            ),
            (
                &["register", "--addressing", "named"],
                "Unexpected argument",
            ),
            (&["register", "--client", "terraform"], "Unknown client"),
            (
                &["register", "--client", "azure-cli", "--client", "azure-cli"],
                "Repeated client",
            ),
            (&["setup"], "Unknown cloud command or option"),
            (&["status"], "Unknown cloud command or option"),
        ] {
            assert!(
                matches!(parsed(args), Err(Usage(found, _)) if found == message),
                "{args:?}"
            );
        }
    }
}
