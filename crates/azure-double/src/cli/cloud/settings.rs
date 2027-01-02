//! `azure-double cloud settings`: the settings each client needs to use the running instance,
//! as text or as one JSON document. It reads every address from the instance's `/api/status`,
//! the same report `register` reads, and changes nothing: it prints the root trust command
//! rather than running it, and the client commands rather than running them.

use std::io::{self, Write};
use std::process::ExitCode;

use azure_double_provider::{Host, Origins};
use azure_double_tls::{CERTIFICATE_FILE_NAME, powershell_string};
use serde_json::{Map, Value, json};

use super::super::certificate::{export_line, posix_word, powershell_line, state_directory};
use super::super::client::azure_cli_environment;
use super::super::management::DEFAULT_PORTAL;
use super::{Platform, Registration, Request, cloud_profile, register_command, running_cloud};
use crate::environment::Environment;

/// The command that prints the root trust settings for one shell.
const ROOT_TRUST: [&str; 3] = ["azure-double", "certificate", "env"];

/// The line that applies [`ROOT_TRUST`] in `platform`'s shell: PowerShell on Windows, and a POSIX
/// shell elsewhere.
const fn root_trust_shell(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => "azure-double certificate env | Invoke-Expression",
        Platform::Linux | Platform::MacOs => "eval \"$(azure-double certificate env)\"",
    }
}

const AZURE_CLI_NOTE: &str = "AZURE_CORE_INSTANCE_DISCOVERY=false lets the Azure CLI sign in \
     at Azure Double's authority. Turning instance discovery off also turns off authority \
     validation: the Azure CLI then uses the authority it's given without checking it. Keep the \
     setting in the test environment, outside the application's code; Azure/double#389 reviews \
     that decision. REQUESTS_CA_BUNDLE names the installation root, which the root trust \
     command publishes; it replaces the bundle the Azure CLI trusts, so in this environment the \
     Azure CLI trusts only Azure Double.";

const AZURE_POWERSHELL_NOTE: &str = "Az.Accounts 5.5.4 needs no other switch: Resource Manager \
     serves the tenant and subscription lists it reads at sign-in, so the sign-in fills the \
     context and Get-AzSubscription lists the subscriptions.";

/// The service-address line when Key Vault runs but its listener can't route a created vault's
/// name, so the provider refuses to create vaults.
const NO_CREATED_VAULTS: &str = "Vault host suffix: none. The Key Vault listener serves only the \
     configured vault under this layout, so creating a vault through Resource Manager isn't \
     available. Give Key Vault a port of its own, or the wildcard origin *.vault.<suffix>.";

const SDK_GAP: &str = "Gap: the Azure Identity credential can't validate Azure Double's \
     authority. It reads the authority from AZURE_AUTHORITY_HOST, and before it signs in at an \
     authority it doesn't know, it asks Microsoft's public cloud about it (instance discovery). \
     Microsoft's public cloud doesn't know Azure Double's authority, so the credential refuses \
     to sign in, and when that request fails, as with no network, it refuses too. See \
     docs/services/entra/README.md, Differences from Azure.";

/// The .NET snippet's gap. Azure.Identity 1.21.0 depends on MSAL.NET 4.83.1, as [its
/// dependencies] list. MSAL.NET refuses an authority that instance discovery answers is unknown,
/// and goes on without validating the authority when the request fails, as its
/// [`FetchNetworkMetadataOrFallbackAsync`] shows.
///
/// [its dependencies]: https://www.nuget.org/packages/Azure.Identity/1.21.0#dependencies-body-tab
/// [`FetchNetworkMetadataOrFallbackAsync`]: https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.83.1/src/client/Microsoft.Identity.Client/Instance/Discovery/InstanceDiscoveryManager.cs#L186-L215
const DOTNET_GAP: &str = "Gap: Azure.ResourceManager takes the Resource Manager address and \
     audience only in code, through ArmEnvironment, as above. The Azure Identity credential \
     can't validate Azure Double's authority. It reads the authority from AZURE_AUTHORITY_HOST, \
     and before it signs in at an authority it doesn't know, it asks Microsoft's public cloud \
     about it (instance discovery). Microsoft's public cloud answers that it doesn't know Azure \
     Double's authority, so the credential refuses to sign in. When that request fails instead, \
     as with no network, Azure.Identity 1.21.0 goes on without validating the authority, and \
     Azure Double doesn't support a sign-in made that way. See docs/services/entra/README.md, \
     Differences from Azure.";

/// The Python snippet's note. Python Requests 2.34.2, which the client and its credential send
/// their requests with, takes the bundle `REQUESTS_CA_BUNDLE` names in place of its own, as its
/// [`merge_environment_settings`] shows. Otherwise it trusts the bundle it ships with, as its
/// [`cert_verify`] shows, and reads neither variable the root trust line sets.
///
/// [`merge_environment_settings`]: https://github.com/psf/requests/blob/v2.34.2/src/requests/sessions.py#L853-L860
/// [`cert_verify`]: https://github.com/psf/requests/blob/v2.34.2/src/requests/adapters.py#L321-L342
const PYTHON_NOTE: &str = "REQUESTS_CA_BUNDLE names the installation root, which the root trust \
     command publishes. Python Requests, which the Azure SDK for Python sends its requests with, \
     reads neither variable the root trust line sets, and REQUESTS_CA_BUNDLE replaces the bundle \
     it trusts, so in this environment the client trusts only Azure Double.";

/// The Python snippet's note when there is no state directory from which to locate the root
/// certificate, so no `REQUESTS_CA_BUNDLE` assignment can be printed.
const PYTHON_NOTE_NO_STATE_DIRECTORY: &str = "No REQUESTS_CA_BUNDLE assignment is printed because \
     Azure Double has no installation state directory from which to locate its root certificate. \
     Set XDG_STATE_HOME to an absolute path, or set HOME on Linux and macOS or LOCALAPPDATA on \
     Windows, then run `azure-double cloud settings` again. Without this setting, Python Requests \
     uses its default CA bundle and does not automatically trust Azure Double's installation root.";

/// One SDK's snippet: its key in the JSON, its heading, the variables it needs beyond the
/// environment for every client, its code, a note on those variables, and the gap its credential
/// has.
struct Snippet {
    key: &'static str,
    heading: &'static str,
    environment: Vec<(&'static str, String)>,
    code: String,
    note: Option<&'static str>,
    gap: &'static str,
}

/// Runs `cloud settings`.
pub(super) fn run(
    request: &Request,
    environment: &Environment,
    platform: Platform,
) -> io::Result<ExitCode> {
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
        vault_host_suffix: vault_host_suffix(&status),
        root_bundle,
        platform,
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

/// The name each vault created through Resource Manager is a label under in the instance whose
/// status is `status`, as the provider's [`Origins::vault_host_suffix`] derives it from the
/// running hosts' origins and the cloud, or `None` when the Key Vault listener can't route those
/// names, so the provider creates no vault. It's separate from the status's
/// `cloud.keyVaultDnsSuffix`, the suffix `cloud register` passes, which is where the configured
/// vault is.
fn vault_host_suffix(status: &Value) -> Option<String> {
    let cloud = cloud_profile(status)?;
    let origins = status["endpoints"]
        .as_object()?
        .iter()
        .filter_map(|(name, origin)| Some((Host::from_name(name)?, origin.as_str()?.to_owned())))
        .collect();
    Origins::new(origins).with_cloud(cloud).vault_host_suffix()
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
    /// listener's port when it isn't the scheme's default, or `None` when the provider creates no
    /// vault.
    vault_host_suffix: Option<String>,
    /// The file `certificate env` publishes the root certificate in, when Azure Double has a
    /// state directory.
    root_bundle: Option<String>,
    /// The system whose shell the text's lines are for.
    platform: Platform,
}

impl Settings<'_> {
    fn environment(&self) -> Vec<(&'static str, String)> {
        vec![("AZURE_AUTHORITY_HOST", self.registration.authority.clone())]
    }

    fn azure_cli_environment(&self) -> Vec<(&'static str, String)> {
        azure_cli_environment(self.root_bundle.clone())
    }

    /// `REQUESTS_CA_BUNDLE` naming the installation root, when Azure Double has a state
    /// directory, so the Python SDK trusts it.
    fn python_environment(&self) -> Vec<(&'static str, String)> {
        self.root_bundle
            .clone()
            .map(|bundle| ("REQUESTS_CA_BUNDLE", bundle))
            .into_iter()
            .collect()
    }

    /// The Python note must match whether this command can print the root certificate's path.
    fn python_note(&self) -> &'static str {
        if self.root_bundle.is_some() {
            PYTHON_NOTE
        } else {
            PYTHON_NOTE_NO_STATE_DIRECTORY
        }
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
        let name = powershell_string(&self.registration.name);
        vec![
            self.registration.add_az_environment(),
            format!("Connect-AzAccount -Environment {name}"),
            "Get-AzSubscription".to_owned(),
        ]
    }

    /// Each SDK's snippet, with the option names its released management library reads:
    /// `ArmEnvironment(Uri, string)` and `ArmClientOptions.Environment` in Azure.ResourceManager
    /// 1.14.0; `base_url` and `credential_scopes` in azure-mgmt-resource-subscriptions 1.0.0;
    /// and `endpoint` and `credentialScopes` in @azure/arm-resources-subscriptions 2.1.1.
    fn snippets(&self) -> [Snippet; 3] {
        let resource_manager = &self.registration.resource_manager;
        let audience = &self.registration.audience;
        let scope = format!("{}/.default", audience.trim_end_matches('/'));
        [
            Snippet {
                key: "dotnet",
                heading: ".NET (Azure.ResourceManager)",
                environment: Vec::new(),
                code: format!(
                    "var environment = new ArmEnvironment(new Uri(\"{resource_manager}\"), \
                     \"{audience}\");\n\
                     var client = new ArmClient(new DefaultAzureCredential(), default, \
                     new ArmClientOptions {{ Environment = environment }});"
                ),
                note: None,
                gap: DOTNET_GAP,
            },
            Snippet {
                key: "python",
                heading: "Python (azure-mgmt-resource-subscriptions)",
                environment: self.python_environment(),
                code: format!(
                    "client = SubscriptionClient(\n    DefaultAzureCredential(),\n    \
                     base_url=\"{resource_manager}\",\n    \
                     credential_scopes=[\"{scope}\"],\n)"
                ),
                note: Some(self.python_note()),
                gap: SDK_GAP,
            },
            Snippet {
                key: "javascript",
                heading: "JavaScript (@azure/arm-resources-subscriptions)",
                environment: Vec::new(),
                code: format!(
                    "const client = new SubscriptionClient(new DefaultAzureCredential(), {{\n  \
                     endpoint: \"{resource_manager}\",\n  \
                     credentialScopes: [\"{scope}\"],\n}});"
                ),
                note: None,
                gap: SDK_GAP,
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
            let mut entry = json!({
                "environment": variables(snippet.environment),
                "snippet": snippet.code,
                "gap": snippet.gap,
            });
            if let Some(note) = snippet.note {
                entry["note"] = note.into();
            }
            clients.insert(snippet.key.to_owned(), entry);
        }
        json!({
            "portal": self.portal,
            "addressing": self.addressing,
            "cloud": self.cloud,
            "endpoints": self.endpoints,
            "vaultHostSuffix": self.vault_host_suffix,
            "environment": variables(self.environment()),
            "rootTrust": { "command": ROOT_TRUST, "shell": root_trust_shell(self.platform) },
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
        section(
            "Root trust, for one shell:",
            &[root_trust_shell(self.platform).to_owned()],
        );
        section(
            "Environment, for every client:",
            &assignments(self.platform, self.environment()),
        );
        let mut services: Vec<String> = self
            .endpoints
            .iter()
            .map(|(service, origin)| format!("{service}: {}", origin.as_str().unwrap_or_default()))
            .collect();
        match &self.vault_host_suffix {
            Some(suffix) => services.push(format!("Vault host suffix: {suffix}")),
            None if self.endpoints.contains_key(Host::KeyVault.name()) => {
                services.push(NO_CREATED_VAULTS.to_owned());
            }
            None => {}
        }
        section("Service addresses:", &services);
        let mut azure_cli = assignments(self.platform, self.azure_cli_environment());
        azure_cli.extend(
            self.azure_cli_commands()
                .iter()
                .map(|command| shell_command(self.platform, command)),
        );
        azure_cli.push(
            "Or register and select the cloud in one command that records its undo:".to_owned(),
        );
        azure_cli.push(register_command(self.platform, self.portal, None));
        azure_cli.push(AZURE_CLI_NOTE.to_owned());
        section("Azure CLI:", &azure_cli);
        let mut azure_powershell = self.azure_powershell_commands();
        azure_powershell.push(AZURE_POWERSHELL_NOTE.to_owned());
        section("Azure PowerShell:", &azure_powershell);
        for snippet in self.snippets() {
            let mut lines = assignments(self.platform, snippet.environment);
            lines.push(snippet.code);
            lines.extend(snippet.note.map(str::to_owned));
            lines.push(snippet.gap.to_owned());
            section(&format!("{}:", snippet.heading), &lines);
        }
        text
    }
}

/// A line that sets each variable in `platform`'s shell, for the shell and every program it
/// starts: `$env:NAME = 'value'` in PowerShell on Windows, and `export NAME='value'` elsewhere.
fn assignments(platform: Platform, variables: Vec<(&str, String)>) -> Vec<String> {
    variables
        .into_iter()
        .map(|(name, value)| {
            let line = match platform {
                Platform::Windows => powershell_line(name, &value),
                Platform::Linux | Platform::MacOs => {
                    String::from_utf8_lossy(&export_line(name, value.as_bytes())).into_owned()
                }
            };
            line.trim_end_matches('\n').to_owned()
        })
        .collect()
}

/// `command` as `platform`'s shell runs it, with each argument that holds a character the shell
/// reads specially in single quotes: PowerShell's on Windows, and a POSIX shell's elsewhere.
pub(super) fn shell_command(platform: Platform, command: &[String]) -> String {
    command
        .iter()
        .map(|argument| match platform {
            Platform::Windows
                if !argument.is_empty()
                    && argument.chars().all(|character| {
                        character.is_ascii_alphanumeric() || "-_./:=".contains(character)
                    }) =>
            {
                argument.clone()
            }
            Platform::Windows => powershell_string(argument),
            Platform::Linux | Platform::MacOs => posix_word(argument),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_python_note_explains_when_no_state_directory_is_available() {
        let registration = Registration {
            name: "AzureDouble".to_owned(),
            resource_manager: "https://localhost:7401/".to_owned(),
            authority: "https://localhost:7402".to_owned(),
            audience: "https://management.core.windows.net/".to_owned(),
            graph: "https://localhost:7403/".to_owned(),
            key_vault_suffix: None,
        };
        let settings = Settings {
            portal: "http://127.0.0.1:7400/",
            addressing: "localhost",
            cloud: Value::Null,
            endpoints: Map::new(),
            registration: &registration,
            vault_host_suffix: None,
            root_bundle: None,
            platform: Platform::Linux,
        };

        let json = settings.to_json();
        let python = &json["clients"]["python"];
        assert!(
            python["environment"]
                .as_object()
                .expect("the Python environment is an object")
                .is_empty()
        );
        let note = python["note"]
            .as_str()
            .expect("the Python note is printed");
        for detail in [
            "no installation state directory",
            "REQUESTS_CA_BUNDLE",
            "XDG_STATE_HOME",
            "HOME",
            "LOCALAPPDATA",
            "run `azure-double cloud settings` again",
            "default CA bundle",
        ] {
            assert!(note.contains(detail), "the Python note omits {detail:?}: {note}");
        }

        let text = settings.to_text();
        assert!(text.contains(note), "the text output includes the same note");
        assert!(
            !text.contains("export REQUESTS_CA_BUNDLE="),
            "the text output doesn't print an unset Python trust variable: {text}"
        );
    }

    #[test]
    fn an_argument_a_shell_reads_specially_is_quoted() {
        let command = [
            "az",
            "--name",
            "it's",
            "a b",
            "https://localhost:7401/",
            "a,b",
        ]
        .map(str::to_owned);
        assert_eq!(
            shell_command(Platform::Linux, &command),
            "az --name 'it'\\''s' 'a b' https://localhost:7401/ a,b"
        );
        assert_eq!(
            shell_command(Platform::Windows, &command),
            "az --name 'it''s' 'a b' https://localhost:7401/ 'a,b'",
            "PowerShell doubles a quote and quotes its array operator"
        );
    }

    #[test]
    fn the_windows_text_is_all_powershell() {
        let registration = Registration {
            name: "AzureDouble".to_owned(),
            resource_manager: "https://localhost:7401/".to_owned(),
            authority: "https://localhost:7402".to_owned(),
            audience: "https://management.core.windows.net/".to_owned(),
            graph: "https://localhost:7403/".to_owned(),
            key_vault_suffix: None,
        };
        let settings = |platform| Settings {
            portal: "http://127.0.0.1:7400/",
            addressing: "localhost",
            cloud: Value::Null,
            endpoints: Map::new(),
            registration: &registration,
            vault_host_suffix: None,
            root_bundle: Some(r"C:\state\azure-double\root.pem".to_owned()),
            platform,
        };
        let windows = settings(Platform::Windows).to_text();
        for line in [
            "  azure-double certificate env | Invoke-Expression\n",
            "  $env:AZURE_AUTHORITY_HOST = 'https://localhost:7402'\n",
            "  $env:AZURE_CORE_INSTANCE_DISCOVERY = 'false'\n",
            "  $env:REQUESTS_CA_BUNDLE = 'C:\\state\\azure-double\\root.pem'\n",
            "  az cloud set --name AzureDouble\n",
            "  Connect-AzAccount -Environment 'AzureDouble'\n",
        ] {
            assert!(windows.contains(line), "{line:?} in {windows}");
        }
        for posix in [
            "eval ",
            "export ",
            "\n  AZURE_AUTHORITY_HOST=",
            "\n  AZURE_CORE_INSTANCE_DISCOVERY=false\n",
            "\n  REQUESTS_CA_BUNDLE=",
        ] {
            assert!(!windows.contains(posix), "{posix:?} in {windows}");
        }
        let linux = settings(Platform::Linux).to_text();
        for line in [
            "  export AZURE_AUTHORITY_HOST='https://localhost:7402'\n",
            "  export AZURE_CORE_INSTANCE_DISCOVERY='false'\n",
            "  export REQUESTS_CA_BUNDLE='C:\\state\\azure-double\\root.pem'\n",
        ] {
            assert!(linux.contains(line), "{line:?} in {linux}");
        }
        let python = "Python (azure-mgmt-resource-subscriptions):\n";
        for (text, line) in [
            (
                &windows,
                "  $env:REQUESTS_CA_BUNDLE = 'C:\\state\\azure-double\\root.pem'\n",
            ),
            (
                &linux,
                "  export REQUESTS_CA_BUNDLE='C:\\state\\azure-double\\root.pem'\n",
            ),
        ] {
            assert!(
                text.contains(&format!("{python}{line}")),
                "the Python section sets REQUESTS_CA_BUNDLE first: {text}"
            );
        }
        assert!(
            linux.contains("  eval \"$(azure-double certificate env)\"\n"),
            "{linux}"
        );
        assert!(!windows.contains("SkipContextPopulation"), "{windows}");
    }
}
