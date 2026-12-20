//! `azure-double cloud settings`: the settings each client needs to use the running instance,
//! as text or as one JSON document. It reads every address from the instance's `/api/status`,
//! the same report `register` reads, and changes nothing: it prints the root trust command
//! rather than running it, and the client commands rather than running them.

use std::io::{self, Write};
use std::process::ExitCode;

use azure_double_keyvault::vault_host;
use azure_double_tls::CERTIFICATE_FILE_NAME;
use serde_json::{Map, Value, json};

use super::super::certificate::state_directory;
use super::super::client::azure_cli_environment;
use super::super::management::DEFAULT_PORTAL;
use super::{Registration, Request, cloud_profile, running_cloud};
use crate::environment::Environment;

/// The command that prints the root trust settings for one shell.
const ROOT_TRUST: [&str; 3] = ["azure-double", "certificate", "env"];

/// The line that applies [`ROOT_TRUST`] in this system's shell.
const ROOT_TRUST_SHELL: &str = if cfg!(windows) {
    "azure-double certificate env | Invoke-Expression"
} else {
    "eval \"$(azure-double certificate env)\""
};

/// The API version of the subscription read Azure PowerShell's settings print, the one Resource
/// Manager serves.
const SUBSCRIPTIONS_API_VERSION: &str = "2022-12-01";

const AZURE_CLI_NOTE: &str = "AZURE_CORE_INSTANCE_DISCOVERY=false lets the Azure CLI sign in \
     at Azure Double's authority. Turning instance discovery off also turns off authority \
     validation: the Azure CLI then uses the authority it's given without checking it. Keep the \
     setting in the test environment, outside the application's code; Azure/double#389 reviews \
     that decision. REQUESTS_CA_BUNDLE names the installation root, which the root trust \
     command publishes; it replaces the bundle the Azure CLI trusts, so in this environment the \
     Azure CLI trusts only Azure Double.";

const AZURE_POWERSHELL_NOTE: &str = "Az.Accounts 5.5.4 lists subscriptions at sign-in with API \
     versions 2021-01-01 and 2016-06-01, which Resource Manager doesn't serve, so sign in with \
     -SkipContextPopulation and read the subscription with Invoke-AzRestMethod at API version \
     2022-12-01. The switch goes away once Resource Manager serves GET /tenants and the \
     subscription list at those versions.";

const SDK_GAP: &str = "Gap: the Azure Identity credential reads the authority from \
     AZURE_AUTHORITY_HOST, and before it signs in at an authority it doesn't know, it asks \
     Microsoft's public cloud about it (instance discovery). With no network, that request \
     fails. The credential signs in only if the application's code turns instance discovery \
     off, which also turns off authority validation, and Azure Double doesn't ask for that \
     code. See docs/services/entra/README.md, Differences from Azure.";

/// One SDK's snippet: its key in the JSON, its heading, and its code.
struct Snippet {
    key: &'static str,
    heading: &'static str,
    code: String,
}

/// Runs `cloud settings`.
pub(super) fn run(request: &Request, environment: &Environment) -> io::Result<ExitCode> {
    let portal = request.portal.as_deref().unwrap_or(DEFAULT_PORTAL);
    let (status, registration) = match running_cloud(
        portal,
        "so azure-double cloud settings printed nothing",
        "use",
    ) {
        Ok(running) => running,
        Err(message) => {
            writeln!(io::stderr().lock(), "{message}")?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let root_bundle = state_directory(environment).map(|state| {
        state
            .join(CERTIFICATE_FILE_NAME)
            .to_string_lossy()
            .into_owned()
    });
    let settings = Settings {
        portal,
        addressing: status["addressing"].as_str().unwrap_or("localhost"),
        cloud: status["cloud"].clone(),
        endpoints: status["endpoints"].as_object().cloned().unwrap_or_default(),
        registration: &registration,
        key_vault_dns_suffix: key_vault_dns_suffix(&status),
        root_bundle,
    };
    let mut stdout = io::stdout().lock();
    if request.json {
        serde_json::to_writer_pretty(&mut stdout, &settings.to_json())?;
        writeln!(stdout)?;
    } else {
        stdout.write_all(settings.to_text().as_bytes())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// The Key Vault DNS suffix of the instance whose status is `status`: the parent of the host the
/// Key Vault provider serves each vault at, from its own [`vault_host`], with the Key Vault
/// listener's port.
fn key_vault_dns_suffix(status: &Value) -> Option<String> {
    let cloud = cloud_profile(status)?;
    let origin = status["endpoints"]["keyVault"].as_str()?;
    let host = vault_host(&cloud, "");
    let parent = host.strip_prefix('.').unwrap_or(&host);
    let authority = origin
        .split_once("://")
        .map_or(origin, |(_, rest)| rest)
        .split('/')
        .next()?;
    Some(match authority.rsplit_once(':') {
        Some((_, port)) if port.parse::<u16>().is_ok() => format!("{parent}:{port}"),
        _ => parent.to_owned(),
    })
}

/// What the running instance serves, and where the installation root's certificate is.
struct Settings<'a> {
    portal: &'a str,
    addressing: &'a str,
    /// The `cloud` field of `/api/status`, which `registration` reads.
    cloud: Value,
    endpoints: Map<String, Value>,
    registration: &'a Registration,
    /// The name every vault created through Resource Manager is a label under, with the Key Vault
    /// listener's port.
    key_vault_dns_suffix: Option<String>,
    /// The file `certificate env` publishes the root certificate in, when Azure Double has a
    /// state directory.
    root_bundle: Option<String>,
}

impl Settings<'_> {
    fn environment(&self) -> Vec<(&'static str, String)> {
        vec![("AZURE_AUTHORITY_HOST", self.registration.authority.clone())]
    }

    fn azure_cli_environment(&self) -> Vec<(&'static str, String)> {
        azure_cli_environment(self.root_bundle.clone())
    }

    fn azure_cli_commands(&self) -> Vec<Vec<String>> {
        let mut register = vec!["az".to_owned()];
        register.extend(self.registration.azure_cli_arguments());
        let select = ["az", "cloud", "set", "--name", &self.registration.name]
            .map(str::to_owned)
            .into();
        vec![register, select]
    }

    fn azure_powershell_commands(&self) -> Vec<String> {
        let name = azure_double_tls::powershell_string(&self.registration.name);
        vec![
            self.registration.add_az_environment(),
            format!("Connect-AzAccount -Environment {name} -SkipContextPopulation"),
            format!(
                "Invoke-AzRestMethod -Method GET -Path \
                 '/subscriptions?api-version={SUBSCRIPTIONS_API_VERSION}'"
            ),
        ]
    }

    fn snippets(&self) -> [Snippet; 5] {
        let resource_manager = &self.registration.resource_manager;
        let audience = &self.registration.audience;
        let authority = &self.registration.authority;
        let graph = &self.registration.graph;
        let scope = format!("{}/.default", audience.trim_end_matches('/'));
        [
            Snippet {
                key: "dotnet",
                heading: ".NET (Azure.ResourceManager)",
                code: format!(
                    "var environment = new ArmEnvironment(new Uri(\"{resource_manager}\"), \
                     \"{audience}\");\n\
                     var client = new ArmClient(new DefaultAzureCredential(), default, \
                     new ArmClientOptions {{ Environment = environment }});"
                ),
            },
            Snippet {
                key: "python",
                heading: "Python (azure-mgmt-resource)",
                code: format!(
                    "client = SubscriptionClient(\n    DefaultAzureCredential(),\n    \
                     base_url=\"{resource_manager}\",\n    \
                     credential_scopes=[\"{scope}\"],\n)"
                ),
            },
            Snippet {
                key: "javascript",
                heading: "JavaScript (@azure/arm-resources-subscriptions)",
                code: format!(
                    "const client = new SubscriptionClient(new DefaultAzureCredential(), {{\n  \
                     endpoint: \"{resource_manager}\",\n  \
                     credentialScopes: [\"{scope}\"],\n}});"
                ),
            },
            Snippet {
                key: "java",
                heading: "Java (azure-resourcemanager)",
                code: format!(
                    "AzureEnvironment environment = new AzureEnvironment(Map.of(\n    \
                     \"resourceManagerEndpointUrl\", \"{resource_manager}\",\n    \
                     \"activeDirectoryEndpointUrl\", \"{authority}/\",\n    \
                     \"activeDirectoryResourceId\", \"{audience}\",\n    \
                     \"microsoftGraphEndpointUrl\", \"{graph}\"));\n\
                     AzureProfile profile = new AzureProfile(environment);"
                ),
            },
            Snippet {
                key: "go",
                heading: "Go (azcore)",
                code: format!(
                    "configuration := cloud.Configuration{{\n\t\
                     ActiveDirectoryAuthorityHost: \"{authority}/\",\n\t\
                     Services: map[cloud.ServiceName]cloud.ServiceConfiguration{{\n\t\t\
                     cloud.ResourceManager: {{Endpoint: \"{resource_manager}\", \
                     Audience: \"{audience}\"}},\n\t}},\n}}\n\
                     options := &arm.ClientOptions{{ClientOptions: \
                     azcore.ClientOptions{{Cloud: configuration}}}}"
                ),
            },
        ]
    }

    fn to_json(&self) -> Value {
        let variables = |variables: Vec<(&str, String)>| -> Value {
            variables
                .into_iter()
                .map(|(name, value)| (name.to_owned(), Value::from(value)))
                .collect::<Map<_, _>>()
                .into()
        };
        let mut clients = Map::new();
        clients.insert(
            "azureCli".to_owned(),
            json!({
                "environment": variables(self.azure_cli_environment()),
                "commands": self.azure_cli_commands(),
                "note": AZURE_CLI_NOTE,
            }),
        );
        clients.insert(
            "azurePowerShell".to_owned(),
            json!({
                "commands": self.azure_powershell_commands(),
                "note": AZURE_POWERSHELL_NOTE,
            }),
        );
        for snippet in self.snippets() {
            clients.insert(
                snippet.key.to_owned(),
                json!({ "snippet": snippet.code, "gap": SDK_GAP }),
            );
        }
        json!({
            "portal": self.portal,
            "addressing": self.addressing,
            "cloud": self.cloud,
            "endpoints": self.endpoints,
            "keyVaultDnsSuffix": self.key_vault_dns_suffix,
            "environment": variables(self.environment()),
            "rootTrust": { "command": ROOT_TRUST, "shell": ROOT_TRUST_SHELL },
            "clients": clients,
        })
    }

    fn to_text(&self) -> String {
        let mut text = format!(
            "Client settings for the Azure Double at {}, with {} addressing. This command \
             changes nothing; run each setting where you need it.\n",
            self.portal, self.addressing
        );
        let mut section = |heading: &str, lines: &[String]| {
            text.push('\n');
            text.push_str(heading);
            text.push('\n');
            for line in lines {
                for part in line.lines() {
                    text.push_str("  ");
                    text.push_str(part);
                    text.push('\n');
                }
            }
        };
        section("Root trust, for one shell:", &[ROOT_TRUST_SHELL.to_owned()]);
        section(
            "Environment, for every client:",
            &assignments(self.environment()),
        );
        let mut services: Vec<String> = self
            .endpoints
            .iter()
            .map(|(service, origin)| format!("{service}: {}", origin.as_str().unwrap_or_default()))
            .collect();
        if let Some(suffix) = &self.key_vault_dns_suffix {
            services.push(format!("Key Vault DNS suffix: {suffix}"));
        }
        section("Service addresses:", &services);
        let mut azure_cli = assignments(self.azure_cli_environment());
        azure_cli.extend(
            self.azure_cli_commands()
                .iter()
                .map(|command| shell_command(command)),
        );
        azure_cli.push(
            "Or register and select the cloud in one command that records its undo:".to_owned(),
        );
        azure_cli.push("azure-double cloud register".to_owned());
        azure_cli.push(AZURE_CLI_NOTE.to_owned());
        section("Azure CLI:", &azure_cli);
        let mut azure_powershell = self.azure_powershell_commands();
        azure_powershell.push(AZURE_POWERSHELL_NOTE.to_owned());
        section("Azure PowerShell:", &azure_powershell);
        for snippet in self.snippets() {
            section(
                &format!("{}:", snippet.heading),
                &[snippet.code, SDK_GAP.to_owned()],
            );
        }
        text
    }
}

/// `NAME=value` lines.
fn assignments(variables: Vec<(&str, String)>) -> Vec<String> {
    variables
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect()
}

/// `command` as a POSIX shell runs it, with each argument that holds a character the shell
/// reads specially in single quotes.
fn shell_command(command: &[String]) -> String {
    command
        .iter()
        .map(|argument| {
            if !argument.is_empty()
                && argument.chars().all(|character| {
                    character.is_ascii_alphanumeric() || "-_./:=,+@%".contains(character)
                })
            {
                argument.clone()
            } else {
                format!("'{}'", argument.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_a_shell_reads_specially_is_quoted() {
        let command = ["az", "--name", "it's", "a b", "https://localhost:7401/"].map(str::to_owned);
        assert_eq!(
            shell_command(&command),
            "az --name 'it'\\''s' 'a b' https://localhost:7401/"
        );
    }
}
