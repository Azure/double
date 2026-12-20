//! The `azure-double cloud` command group. `register` adds Azure Double's endpoints, as a cloud
//! named by the cloud profile of the addressing, to each installed client that keeps a list of clouds: the Azure CLI and
//! Azure PowerShell. `unregister` removes them. Each command states every change before it makes
//! it, with the command that undoes it, and changes nothing else.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode, Stdio};

use azure_double_provider::cloud::{CloudProfile, DEFAULT_SUFFIX};
use azure_double_provider::{Host, usage_error};
use serde_json::{Map, Value, json};

use super::certificate::{NO_STATE_DIRECTORY, state_directory};
use super::change::state_change;
use super::start::default_port;
use crate::environment::{Environment, Variable};

/// The cloud the Azure CLI selects when nothing else was selected before `register`.
const AZURE_CLI_DEFAULT_CLOUD: &str = "AzureCloud";

/// The file in Azure Double's state directory that records, for each Azure CLI configuration
/// directory, the cloud that was selected before `register` selected Azure Double's, so
/// `unregister` selects it again.
const RECORD: &str = "cloud-registration.json";

const HELP: &str = "\
Usage: azure-double cloud register [--addressing localhost|named] [--name-suffix <suffix>]
                                   [--client azure-cli|azure-powershell]... [--output json]
       azure-double cloud unregister [--addressing localhost|named] [--name-suffix <suffix>]
                                     [--client azure-cli|azure-powershell]... [--output json]

Registers Azure Double as a cloud in the clients on this machine that keep a list of clouds, or
removes it. The cloud is named AzureDouble under the default, and named after the suffix under
Azure Double's own cloud. Before each change, the command states the change, what it affects,
and the command that undoes it. It changes nothing else.

Commands:
  register    Add the cloud to the Azure CLI and select it, and add it as an environment to
              Azure PowerShell, each when it's installed. Azure PowerShell selects an
              environment when you sign in: Connect-AzAccount -Environment <name>.
  unregister  Remove the cloud from each client that has it. When the Azure CLI has it
              selected, first select the cloud that was selected before register.

Options:
  --addressing <addressing>
           The addressing Azure Double runs with: localhost (the default), with each service
           at https://localhost:<port> on its default port, or named, with each service at
           https://<service>.<suffix>, Azure Double's own cloud.
  --name-suffix <suffix>
           With --addressing named, the DNS suffix of the names. It ends in .localhost.
           The default is azure-double.localhost.
  --client <client>
           Change only this client: azure-cli or azure-powershell. Repeat it for both. A client
           this option names must be installed. Without it, the command changes each installed
           client and skips the others.
  --output json
           Print one JSON document that lists each client's outcome instead of text.
  --help   Show this help.
";

const HELP_COMMAND: &str = "azure-double cloud --help";

/// The endpoints and identifiers a client needs to use Azure Double as a cloud.
pub(super) struct Registration {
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

/// How clients reach Azure Double.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Addressing {
    /// Each service at `https://localhost:<port>`, with the public cloud's identifiers.
    Localhost,
    /// Each service at `https://<service>.<suffix>`, Azure Double's own cloud, whose profile
    /// this is.
    Named(Box<CloudProfile>),
}

impl Addressing {
    fn name(&self) -> &'static str {
        match self {
            Self::Localhost => "localhost",
            Self::Named(_) => "named",
        }
    }

    /// The options that select this addressing on the command line, for the undo command.
    fn options(&self) -> String {
        match self {
            Self::Localhost => String::new(),
            Self::Named(cloud) => match cloud.suffix.as_deref() {
                Some(suffix) if suffix != DEFAULT_SUFFIX => {
                    format!(" --addressing named --name-suffix {suffix}")
                }
                _ => " --addressing named".to_owned(),
            },
        }
    }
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

    /// The registration for `addressing`. Each address is the profile's when it names one, and
    /// otherwise the listener's on `localhost` at its default port: the public profile names no
    /// address, so the default never sends a client to a public host.
    fn for_addressing(addressing: &Addressing) -> Self {
        let public = CloudProfile::public();
        let cloud = match addressing {
            Addressing::Localhost => &public,
            Addressing::Named(cloud) => cloud,
        };
        let origin = |address: Option<&str>, host| match address {
            Some(name) => format!("https://{name}/"),
            None => format!("https://localhost:{}/", default_port(host)),
        };
        Self::for_listeners(
            cloud,
            &origin(
                cloud.resource_manager_host.as_deref(),
                Host::ResourceManager,
            ),
            &origin(cloud.authority_host.as_deref(), Host::Authority),
            &origin(cloud.graph_host.as_deref(), Host::Graph),
            cloud.key_vault_dns_suffix.clone(),
        )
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
}

/// A parsed command line.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    command: Command,
    addressing: Addressing,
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

pub(super) fn run(
    args: impl Iterator<Item = OsString>,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let request = match parse(args) {
        Ok(Some(request)) => request,
        Ok(None) => {
            io::stdout().lock().write_all(HELP.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        Err(Usage(message, argument)) => return usage_error(message, &argument, HELP_COMMAND),
    };
    let Some(state) = state_directory(environment) else {
        writeln!(io::stderr().lock(), "{NO_STATE_DIRECTORY}")?;
        return Ok(ExitCode::FAILURE);
    };
    let session = Session {
        request: &request,
        registration: Registration::for_addressing(&request.addressing),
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
                    session.command_name()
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
            "cloud": session.registration.name,
            "clients": outcomes.into_iter().map(|outcome| Value::Object(outcome.entry)).collect::<Vec<_>>(),
        });
        document["addressing"] = json!(request.addressing.name());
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

/// Reads the arguments after `cloud`. `None` means the help.
fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Request>, Usage> {
    let mut command = None;
    let mut addressing = None;
    let mut suffix = None;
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
        } else if arg == "--addressing" && addressing.is_none() && command.is_some() {
            let given = value(&mut args)?;
            addressing = Some(match given.to_str() {
                Some("localhost") => false,
                Some("named") => true,
                _ => return Err(Usage("Unknown addressing", given)),
            });
        } else if arg == "--name-suffix" && suffix.is_none() && command.is_some() {
            suffix = Some(value(&mut args)?);
        } else if arg == "--client" && command.is_some() {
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
                _ => return Err(Usage("Unknown cloud command or option", arg)),
            });
        } else {
            return Err(Usage("Unexpected argument", arg));
        }
    }
    let Some(command) = command.filter(|_| !wants_help) else {
        return Ok(None);
    };
    let addressing = match (addressing, suffix) {
        (Some(true), suffix) => {
            let suffix = suffix.unwrap_or_else(|| OsString::from(DEFAULT_SUFFIX));
            match suffix
                .to_str()
                .and_then(|name| CloudProfile::azure_double(name).ok())
            {
                Some(cloud) => Addressing::Named(Box::new(cloud)),
                None => {
                    return Err(Usage(
                        "Expected lowercase DNS labels that end in .localhost for --name-suffix, \
                         not",
                        suffix,
                    ));
                }
            }
        }
        (_, Some(_)) => {
            return Err(Usage(
                "Missing --addressing named for",
                OsString::from("--name-suffix"),
            ));
        }
        _ => Addressing::Localhost,
    };
    Ok(Some(Request {
        command,
        addressing,
        clients,
        json,
    }))
}

/// One run of `register` or `unregister`.
struct Session<'a> {
    request: &'a Request,
    registration: Registration,
    state: PathBuf,
    record: PathBuf,
    /// `AZURE_CONFIG_DIR`, when it's set.
    configuration: Option<String>,
}

impl Session<'_> {
    fn command_name(&self) -> &'static str {
        match self.request.command {
            Command::Register => "register",
            Command::Unregister => "unregister",
        }
    }

    /// Makes the change in `client`. `None` means the client isn't installed.
    fn change(&self, client: Client) -> Result<Option<Outcome>, String> {
        match (self.request.command, client) {
            (Command::Register, Client::AzureCli) => self.register_azure_cli(),
            (Command::Unregister, Client::AzureCli) => self.unregister_azure_cli(),
            (Command::Register, Client::AzurePowerShell) => self.register_azure_powershell(),
            (Command::Unregister, Client::AzurePowerShell) => self.unregister_azure_powershell(),
        }
    }

    /// States a change, unless the output is JSON, which lists it in the client's entry.
    fn announce(&self, change: &str, affects: &str, undo: &str) -> Result<(), String> {
        if self.request.json {
            return Ok(());
        }
        state_change(change, affects, undo).map_err(|error| error.to_string())
    }

    /// The command that registers again what `unregister` removes.
    fn register_undo(&self, client: Client) -> String {
        format!("azure-double cloud register --client {}", client.name())
            + &self.request.addressing.options()
    }

    /// The command that removes what `register` adds.
    fn unregister_undo(&self, client: Client) -> String {
        format!("azure-double cloud unregister --client {}", client.name())
            + &self.request.addressing.options()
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

    fn register_azure_cli(&self) -> Result<Option<Outcome>, String> {
        let cloud = self.registration.name.as_str();
        let client = Client::AzureCli;
        let Some(clouds) = azure_cli_clouds()? else {
            return Ok(None);
        };
        let active = active_cloud(&clouds)
            .unwrap_or(AZURE_CLI_DEFAULT_CLOUD)
            .to_owned();
        let existing = clouds
            .iter()
            .find(|cloud| cloud["name"] == self.registration.name.as_str());
        let undo = self.unregister_undo(client);
        let affects = format!(
            "Azure CLI commands that use the configuration in {} send sign-ins and requests to \
             Azure Double until another cloud is selected.",
            self.azure_cli_configuration()
        );
        let registered = match existing {
            Some(listed) if !same_azure_cli_cloud(listed, &self.registration) => {
                return Err(format!(
                    "The Azure CLI already has a cloud named {cloud} with other endpoints, so \
                     azure-double cloud register changed nothing in it. Run 'azure-double cloud \
                     unregister --client azure-cli' to remove that cloud, then run register again."
                ));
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
                    .with("selected", true),
                ));
            }
            Some(_) => {
                let change =
                    format!("Select the cloud {cloud} in the Azure CLI in place of {active}.");
                self.announce(&change, &affects, &undo)?;
                false
            }
            None => {
                let change = format!(
                    "Register the cloud {cloud} in the Azure CLI, with Resource Manager at {}, \
                     and select it in place of {active}.",
                    self.registration.resource_manager
                );
                self.announce(&change, &affects, &undo)?;
                azure_cli(&self.registration.azure_cli_arguments())?;
                true
            }
        };
        self.update_record(|record| {
            record.azure_cli.insert(self.record_key(), active.clone());
        })?;
        azure_cli(&["cloud", "set", "--name", cloud])
            .map_err(|error| format!("{error}\nTo remove what register changed, run '{undo}'."))?;
        let line = if registered {
            format!("Registered the cloud {cloud} in the Azure CLI and selected it.")
        } else {
            format!("Selected the cloud {cloud} in the Azure CLI.")
        };
        Ok(Some(
            Outcome::new(
                client,
                if registered { "registered" } else { "selected" },
                line,
            )
            .with("selected", true)
            .with("previous", active)
            .with("undo", undo),
        ))
    }

    fn unregister_azure_cli(&self) -> Result<Option<Outcome>, String> {
        let cloud = self.registration.name.as_str();
        let client = Client::AzureCli;
        let Some(clouds) = azure_cli_clouds()? else {
            return Ok(None);
        };
        if !clouds.iter().any(|listed| listed["name"] == cloud) {
            return Ok(Some(Outcome::new(
                client,
                "unchanged",
                format!("The Azure CLI has no cloud named {cloud}. Nothing changed."),
            )));
        }
        let selected = active_cloud(&clouds) == Some(cloud);
        let restore = selected.then(|| {
            self.read_record()
                .ok()
                .and_then(|record| record.azure_cli.get(&self.record_key()).cloned())
                .filter(|previous| {
                    previous != cloud && clouds.iter().any(|cloud| cloud["name"] == **previous)
                })
                .unwrap_or_else(|| AZURE_CLI_DEFAULT_CLOUD.to_owned())
        });
        let change = match &restore {
            Some(previous) => format!(
                "Select the cloud {previous} in the Azure CLI, then remove the cloud {cloud} \
                 from it."
            ),
            None => format!("Remove the cloud {cloud} from the Azure CLI."),
        };
        let affects = format!(
            "Azure CLI commands that use the configuration in {} no longer reach Azure Double.",
            self.azure_cli_configuration()
        );
        let undo = self.register_undo(client);
        self.announce(&change, &affects, &undo)?;
        if let Some(previous) = &restore {
            azure_cli(&["cloud", "set", "--name", previous])?;
        }
        azure_cli(&["cloud", "unregister", "--name", cloud])?;
        self.update_record(|record| {
            record.azure_cli.remove(&self.record_key());
        })?;
        let line = match &restore {
            Some(previous) => format!(
                "Selected the cloud {previous} in the Azure CLI and removed the cloud {cloud}."
            ),
            None => format!("Removed the cloud {cloud} from the Azure CLI."),
        };
        let mut outcome = Outcome::new(client, "unregistered", line).with("undo", undo);
        if let Some(previous) = restore {
            outcome = outcome.with("restored", previous);
        }
        Ok(Some(outcome))
    }

    fn register_azure_powershell(&self) -> Result<Option<Outcome>, String> {
        let cloud = self.registration.name.as_str();
        let client = Client::AzurePowerShell;
        let Some(found) = azure_powershell_state(cloud)? else {
            return Ok(None);
        };
        let sign_in = format!("Connect-AzAccount -Environment {cloud}");
        if let Some(environment) = found.environment {
            if same_az_environment(&environment, &self.registration) {
                return Ok(Some(
                    Outcome::new(
                        client,
                        "unchanged",
                        format!(
                            "Azure PowerShell already has the environment {cloud}. Nothing \
                             changed. Sign in to use it: {sign_in}"
                        ),
                    )
                    .with("signIn", sign_in),
                ));
            }
            return Err(format!(
                "Azure PowerShell already has an environment named {cloud} with other endpoints, \
                 so azure-double cloud register changed nothing in it. Run 'azure-double cloud \
                 unregister --client azure-powershell' to remove that environment, then run \
                 register again."
            ));
        }
        let previous = found
            .context
            .filter(|context| context.environment != cloud)
            .map(|context| context.name);
        let undo = self.unregister_undo(client);
        let affects = match &previous {
            Some(previous) => format!(
                "Azure PowerShell lists the environment {cloud} for this user. A session uses it \
                 only when it signs in with -Environment {cloud}. Unregister selects the context \
                 {previous} again if a sign-in to {cloud} replaces it."
            ),
            None => format!(
                "Azure PowerShell lists the environment {cloud} for this user. A session uses it \
                 only when it signs in with -Environment {cloud}."
            ),
        };
        self.announce(
            &format!(
                "Add the environment {cloud} to Azure PowerShell, with Resource Manager at {}.",
                self.registration.resource_manager
            ),
            &affects,
            &undo,
        )?;
        self.update_record(|record| record.azure_powershell.clone_from(&previous))?;
        azure_powershell(&format!(
            "{} | Out-Null",
            self.registration.add_az_environment()
        ))?
        .ok_or_else(|| "Azure PowerShell stopped being available.".to_owned())?;
        let mut outcome = Outcome::new(
            client,
            "registered",
            format!(
                "Added the environment {cloud} to Azure PowerShell. Sign in to use it: {sign_in}"
            ),
        )
        .with("selected", false)
        .with("signIn", sign_in);
        if let Some(previous) = previous {
            outcome = outcome.with("previous", previous);
        }
        Ok(Some(outcome.with("undo", undo)))
    }

    fn unregister_azure_powershell(&self) -> Result<Option<Outcome>, String> {
        let cloud = self.registration.name.as_str();
        let client = Client::AzurePowerShell;
        let Some(found) = azure_powershell_state(cloud)? else {
            return Ok(None);
        };
        if found.environment.is_none() {
            return Ok(Some(Outcome::new(
                client,
                "unchanged",
                format!("Azure PowerShell has no environment named {cloud}. Nothing changed."),
            )));
        }
        let selected = found
            .context
            .as_ref()
            .is_some_and(|context| context.environment == cloud);
        let restore = if selected {
            self.read_record()?
                .azure_powershell
                .filter(|previous| found.contexts.contains(previous))
        } else {
            None
        };
        let quote = azure_double_tls::powershell_string;
        let change = match &restore {
            Some(previous) => format!(
                "Select the context {previous} in Azure PowerShell, then remove the environment \
                 {cloud} from it."
            ),
            None => format!("Remove the environment {cloud} from Azure PowerShell."),
        };
        let undo = self.register_undo(client);
        self.announce(
            &change,
            &format!("Azure PowerShell sessions can no longer sign in with -Environment {cloud}."),
            &undo,
        )?;
        let select = restore
            .as_ref()
            .map(|previous| format!("Select-AzContext -Name {} | Out-Null; ", quote(previous)))
            .unwrap_or_default();
        azure_powershell(&format!(
            "{select}Remove-AzEnvironment -Name {} | Out-Null",
            quote(cloud)
        ))?
        .ok_or_else(|| "Azure PowerShell stopped being available.".to_owned())?;
        self.update_record(|record| record.azure_powershell = None)?;
        let line = match &restore {
            Some(previous) => format!(
                "Selected the context {previous} in Azure PowerShell and removed the environment \
                 {cloud}."
            ),
            None => format!("Removed the environment {cloud} from Azure PowerShell."),
        };
        let mut outcome = Outcome::new(client, "unregistered", line).with("undo", undo);
        if let Some(previous) = restore {
            outcome = outcome.with("restored", previous);
        }
        Ok(Some(outcome))
    }

    fn read_record(&self) -> Result<Record, String> {
        match fs::read(&self.record) {
            Ok(bytes) => Record::from_json(&bytes).ok_or_else(|| {
                format!(
                    "{} isn't a record Azure Double wrote.",
                    self.record.display()
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(error) => Err(format!("Could not read {}: {error}", self.record.display())),
        }
    }

    /// Changes the record of the selections `register` replaced, and writes it, or removes it
    /// when it's empty.
    fn update_record(&self, change: impl FnOnce(&mut Record)) -> Result<(), String> {
        let mut record = self.read_record()?;
        change(&mut record);
        let failed =
            |error: io::Error| format!("Could not write {}: {error}", self.record.display());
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

/// The selections `register` replaced, which `unregister` selects again.
#[derive(Default)]
struct Record {
    /// For each Azure CLI configuration directory, the cloud selected before.
    azure_cli: BTreeMap<String, String>,
    /// The name of Azure PowerShell's default context before.
    azure_powershell: Option<String>,
}

impl Record {
    fn from_json(bytes: &[u8]) -> Option<Self> {
        let document: Value = serde_json::from_slice(bytes).ok()?;
        let azure_cli = match document.get("azureCli") {
            Some(clouds) => serde_json::from_value(clouds.clone()).ok()?,
            None => BTreeMap::new(),
        };
        let azure_powershell = match document.get("azurePowerShell") {
            Some(context) => Some(context.get("previousContext")?.as_str()?.to_owned()),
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
            document.insert("azureCli".to_owned(), json!(self.azure_cli));
        }
        if let Some(context) = &self.azure_powershell {
            document.insert(
                "azurePowerShell".to_owned(),
                json!({ "previousContext": context }),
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
const AZURE_CLI: &str = if cfg!(windows) { "az.cmd" } else { "az" };

/// Runs `program` with `args`. `None` means the program isn't installed.
fn run_program(program: &str, args: &[&str]) -> Result<Option<process::Output>, String> {
    match process::Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => Ok(Some(output)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("Could not run {program}: {error}")),
    }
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

/// Two endpoints are the same when they differ at most by a trailing `/`.
fn same_endpoint(listed: &Value, expected: &str) -> bool {
    listed
        .as_str()
        .is_some_and(|listed| listed.trim_end_matches('/') == expected.trim_end_matches('/'))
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

/// Runs `script` in PowerShell with Az.Accounts imported. The outer `None` means PowerShell or
/// Az.Accounts isn't installed. The lines are the ones the script prints after [`MARKER`].
fn azure_powershell(script: &str) -> Result<Option<Vec<String>>, String> {
    let script = format!(
        "$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; \
         if (-not (Get-Module -ListAvailable -Name Az.Accounts)) {{ '{MARKER}absent'; exit 0 }}; \
         Import-Module Az.Accounts -WarningAction SilentlyContinue | Out-Null; {script}; \
         '{MARKER}done'"
    );
    let args = [
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &script,
    ];
    let mut output = run_program("pwsh", &args)?;
    if output.is_none() && cfg!(windows) {
        output = run_program("powershell", &args)?;
    }
    let Some(output) = output else {
        return Ok(None);
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.trim_end().strip_prefix(MARKER).map(str::to_owned))
        .collect();
    if lines.first().is_some_and(|line| line == "absent") {
        return Ok(None);
    }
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

    use super::{Addressing, Client, Command, Registration, Request, Usage, parse};

    fn named(suffix: &str) -> CloudProfile {
        CloudProfile::azure_double(suffix).expect("a suffix under .localhost")
    }

    fn parsed(args: &[&str]) -> Result<Option<Request>, Usage> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn localhost_registration_matches_the_listeners_on_their_default_ports() {
        let registration = Registration::for_addressing(&Addressing::Localhost);
        assert_eq!(
            registration.azure_cli_arguments().join(" "),
            "cloud register --name AzureDouble --endpoint-resource-manager \
             https://localhost:7401/ --endpoint-active-directory https://localhost:7402 \
             --endpoint-active-directory-resource-id https://management.core.windows.net/ \
             --endpoint-microsoft-graph-resource-id https://localhost:7403/ \
             --skip-endpoint-discovery"
        );
    }

    #[test]
    fn named_registration_derives_every_name_from_the_suffix() {
        let registration =
            Registration::for_addressing(&Addressing::Named(Box::new(named("team.localhost"))));
        assert_eq!(
            registration.azure_cli_arguments().join(" "),
            "cloud register --name team.localhost --endpoint-resource-manager \
             https://management.team.localhost/ --endpoint-active-directory \
             https://login.team.localhost --endpoint-active-directory-resource-id \
             https://management.team.localhost/ --endpoint-microsoft-graph-resource-id \
             https://graph.team.localhost/ --suffix-keyvault-dns .vault.team.localhost \
             --skip-endpoint-discovery"
        );
        assert_eq!(
            registration.add_az_environment(),
            "Add-AzEnvironment -Name 'team.localhost' -ResourceManagerEndpoint \
             'https://management.team.localhost/' -ActiveDirectoryEndpoint \
             'https://login.team.localhost/' -ActiveDirectoryServiceEndpointResourceId \
             'https://management.team.localhost/' -MicrosoftGraphUrl \
             'https://graph.team.localhost/' -MicrosoftGraphEndpointResourceId \
             'https://graph.team.localhost/' -AzureKeyVaultDnsSuffix 'vault.team.localhost' \
             -AzureKeyVaultServiceEndpointResourceId 'https://vault.team.localhost'"
        );
    }

    #[test]
    fn register_reads_addressing_clients_and_output() {
        assert_eq!(
            parsed(&[
                "register",
                "--addressing",
                "named",
                "--client",
                "azure-powershell",
                "--output",
                "json"
            ]),
            Ok(Some(Request {
                command: Command::Register,
                addressing: Addressing::Named(Box::new(named("azure-double.localhost"))),
                clients: vec![Client::AzurePowerShell],
                json: true,
            }))
        );
        assert_eq!(
            parsed(&[
                "unregister",
                "--addressing",
                "named",
                "--name-suffix",
                "team.localhost"
            ]),
            Ok(Some(Request {
                command: Command::Unregister,
                addressing: Addressing::Named(Box::new(named("team.localhost"))),
                clients: Vec::new(),
                json: false,
            }))
        );
        assert_eq!(
            parsed(&["unregister"]),
            Ok(Some(Request {
                command: Command::Unregister,
                addressing: Addressing::Localhost,
                clients: Vec::new(),
                json: false,
            }))
        );
        assert_eq!(parsed(&[]), Ok(None));
        assert_eq!(parsed(&["register", "--help"]), Ok(None));
    }

    #[test]
    fn register_refuses_suffixes_outside_localhost_and_options_it_does_not_take() {
        for (args, message) in [
            (
                &[
                    "register",
                    "--addressing",
                    "named",
                    "--name-suffix",
                    "example.com",
                ][..],
                "Expected lowercase DNS labels that end in .localhost for --name-suffix, not",
            ),
            (
                &[
                    "register",
                    "--addressing",
                    "named",
                    "--name-suffix",
                    "localhost",
                ],
                "Expected lowercase DNS labels that end in .localhost for --name-suffix, not",
            ),
            (
                &["register", "--name-suffix", "team.localhost"],
                "Missing --addressing named for",
            ),
            (
                &["unregister", "--name-suffix", "team.localhost"],
                "Missing --addressing named for",
            ),
            (&["register", "--client", "terraform"], "Unknown client"),
            (
                &["register", "--client", "azure-cli", "--client", "azure-cli"],
                "Repeated client",
            ),
            (
                &["register", "--addressing", "public"],
                "Unknown addressing",
            ),
            (&["setup"], "Unknown cloud command or option"),
        ] {
            assert!(
                matches!(parsed(args), Err(Usage(found, _)) if found == message),
                "{args:?}"
            );
        }
    }
}
