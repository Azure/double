//! Shows that `azure-double cloud settings` prints the client settings of the running instance:
//! the addresses it serves, the identities clients ask for, and each client's own way to use
//! them, as text or as one JSON document. It reads them from the running instance and changes
//! nothing, and it names `azure-double start` when no instance answers. It also shows when
//! `azure-double cloud register` and `unregister` refuse before they look for a client.

use std::fs;
use std::path::PathBuf;
use std::process::Output;
use std::time::Duration;

use serde_json::Value;

use crate::support::canned_server::{answering, answering_json};
use crate::support::child::Child;
use crate::support::instance::Instance;
use crate::support::unseeded;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

/// The identities the settings may name although they are the public cloud's: the audience of
/// Resource Manager tokens, which clients ask for under the default, and the scope a client
/// asks for to get one. Every other address in the settings is one Azure Double listens at.
const PUBLIC_IDENTITIES: [&str; 2] = [
    "https://management.core.windows.net/",
    "https://management.core.windows.net/.default",
];

/// The names of public cloud hosts, any of which in the settings would send a client off the
/// machine.
const PUBLIC_HOSTS: [&str; 8] = [
    "microsoftonline.com",
    "azure.com",
    "azure.net",
    "windows.net",
    "microsoft.com",
    "azure-api.net",
    "azurecr.io",
    "visualstudio.com",
];

/// The switches that turn off a client's security check. No setting the command prints uses one.
const SECURITY_SWITCHES: [&str; 6] = [
    "DisableInstanceDiscovery",
    "disable_instance_discovery",
    "disableInstanceDiscovery",
    "DisableChallengeResourceVerification",
    "disable_challenge_resource_verification",
    "disableChallengeResourceVerification",
];

/// The test's own directory named `name`, empty.
fn directory(name: &str) -> PathBuf {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if directory.exists() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    fs::create_dir_all(&directory).expect("the directory is created");
    directory
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Runs `azure-double` with `args` and `state` as its state directory. The path has no client on
/// it, and each client's configuration would be in `state`, so no command can change the clients
/// on this machine.
fn azure_double(args: &[&str], state: &PathBuf) -> Output {
    let mut command = unseeded::command(BIN);
    command
        .args(args)
        .env("XDG_STATE_HOME", state)
        .env("PATH", state)
        .env("HOME", state)
        .env("AZURE_CONFIG_DIR", state);
    let (status, stdout, stderr) = Child::spawn(&mut command).exit_within(Duration::from_secs(60));
    Output {
        status,
        stdout: stdout.into_bytes(),
        stderr: stderr.into_bytes(),
    }
}

/// The settings for the instance, as text, or as JSON with `json`.
fn printed(instance: &Instance, state: &PathBuf, json: bool) -> Output {
    let mut args = vec!["cloud", "settings", "--portal", instance.endpoint("portal")];
    if json {
        args.extend(["--output", "json"]);
    }
    let output = azure_double(&args, state);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    output
}

fn settings_json(instance: &Instance, state: &PathBuf) -> Value {
    let output = printed(instance, state, true);
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}:\n{}", text(&output.stdout)))
}

/// Every string in `value`, keys included.
fn strings(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(entries) => {
            for (key, item) in entries {
                found.push(key.clone());
                strings(item, found);
            }
        }
        _ => {}
    }
}

/// The host of each `http://` or `https://` address in `text`.
fn hosts(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("://") {
        let scheme_start = rest[..start]
            .rfind(|character: char| !character.is_ascii_alphabetic())
            .map_or(0, |index| index + 1);
        let scheme = &rest[scheme_start..start];
        let after = &rest[start + 3..];
        if scheme == "http" || scheme == "https" {
            let authority: String = after
                .chars()
                .take_while(|character| {
                    character.is_ascii_alphanumeric()
                        || matches!(character, '.' | '-' | '*' | '[' | ']' | ':')
                })
                .collect();
            let host = match authority.find(']') {
                Some(end) if authority.starts_with('[') => &authority[..=end],
                _ => authority.split(':').next().unwrap_or_default(),
            };
            found.push(host.to_owned());
        }
        rest = after;
    }
    found
}

/// Whether `host` is one a client reaches only on this machine.
fn local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "[::1]"
}

/// Fails the test when `text` names a public host, other than in a public identity.
fn assert_no_public_host(text: &str) {
    let mut remaining = text.to_owned();
    // The longer identity first, so that removing the shorter one doesn't leave its suffix.
    for identity in PUBLIC_IDENTITIES.iter().rev() {
        remaining = remaining.replace(identity, "<identity>");
    }
    for host in hosts(&remaining) {
        assert!(local(&host), "{host} isn't on this machine:\n{text}");
    }
    for public in PUBLIC_HOSTS {
        assert!(
            !remaining.contains(public),
            "{public} is a public host:\n{text}"
        );
    }
}

fn assert_no_security_switch(text: &str) {
    for switch in SECURITY_SWITCHES {
        assert!(
            !text.contains(switch),
            "{switch} turns off a check:\n{text}"
        );
    }
}

#[test]
fn settings_change_nothing_and_name_start_when_no_instance_answers() {
    let state = directory("cloud-settings-no-instance");
    let output = azure_double(
        &["cloud", "settings", "--portal", "http://127.0.0.1:1/"],
        &state,
    );
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    assert!(
        text(&output.stderr).contains("azure-double start"),
        "{}",
        text(&output.stderr)
    );
    assert_eq!(
        fs::read_dir(&state)
            .expect("the directory is listed")
            .count(),
        0,
        "settings writes nothing"
    );
}

/// Runs `register` and `settings` with `portal`, which serves no cloud, and checks that each fails
/// with a message that holds `why`, says the command did nothing, and names
/// `azure-double start`.
fn assert_no_cloud(portal: &str, state: &PathBuf, why: &str) {
    for (command, unchanged) in [
        ("register", "so azure-double cloud register changed nothing"),
        ("settings", "so azure-double cloud settings printed nothing"),
    ] {
        let refused = azure_double(&["cloud", command, "--portal", portal], state);
        let error = text(&refused.stderr);
        assert_eq!(refused.status.code(), Some(1), "{command}: {error}");
        assert_eq!(text(&refused.stdout), "", "{command}");
        for expected in [why, unchanged, "'azure-double start'"] {
            assert!(error.contains(expected), "{command}, {expected}: {error}");
        }
    }
}

#[test]
fn a_server_that_is_not_azure_double_gives_no_cloud() {
    let state = directory("cloud-settings-other-server");
    assert_no_cloud(
        &answering("").url(),
        &state,
        "accepted the connection but didn't answer as Azure Double does",
    );
    for (answer, status) in [
        (
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            404,
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
            200,
        ),
    ] {
        assert_no_cloud(
            &answering(answer).url(),
            &state,
            &format!("didn't answer as Azure Double's portal does (status {status})"),
        );
    }
    // A report without a cloud.
    assert_no_cloud(
        &answering_json("{}").url(),
        &state,
        "doesn't run Resource Manager, the authority, and Microsoft Graph, so it serves no cloud",
    );
}

#[test]
fn register_and_unregister_need_a_directory_for_the_record() {
    let empty = directory("cloud-settings-no-state");
    let home = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    };
    let expected =
        format!("Neither XDG_STATE_HOME nor {home} is an absolute path, so set one of them.");
    for command in ["register", "unregister"] {
        let (status, output, error) = Child::spawn(
            unseeded::command(BIN)
                .args(["cloud", command])
                .env("PATH", &empty)
                .env("AZURE_CONFIG_DIR", &empty)
                .env_remove("XDG_STATE_HOME")
                .env_remove("HOME")
                .env_remove("LOCALAPPDATA"),
        )
        .exit_within(Duration::from_secs(60));
        assert_eq!(status.code(), Some(1), "{command}: {error}");
        assert_eq!(output, "", "{command}");
        assert!(
            error.contains(&expected),
            "{command} names the variables to set: {error}"
        );
    }
}

#[test]
fn settings_refuse_an_option_they_do_not_take() {
    let state = directory("cloud-settings-usage");
    let output = azure_double(&["cloud", "settings", "--client", "azure-cli"], &state);
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stderr));
    assert!(
        text(&output.stderr).contains("--client"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn json_settings_name_only_the_running_instance_and_public_identities() {
    let state = directory("cloud-settings-json");
    let instance = Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", state.as_os_str())]);
    let status = instance.call("GET", "/api/status", None, None).json();
    let settings = settings_json(&instance, &state);

    assert_eq!(settings["portal"], instance.endpoint("portal"));
    assert_eq!(settings["addressing"], "localhost");
    assert_eq!(settings["cloud"], status["cloud"]);
    assert_eq!(settings["endpoints"], status["endpoints"]);
    let cloud = &status["cloud"];
    let name = cloud["name"].as_str().expect("a cloud name");
    let resource_manager = cloud["resourceManager"].as_str().expect("an endpoint");
    let authority = cloud["authority"].as_str().expect("an authority");
    assert_eq!(cloud["resourceManagerAudience"], PUBLIC_IDENTITIES[0]);
    assert_eq!(settings["environment"]["AZURE_AUTHORITY_HOST"], authority);

    assert_eq!(
        settings["rootTrust"]["command"],
        serde_json::json!(["azure-double", "certificate", "env"])
    );
    let shell = if cfg!(windows) {
        "azure-double certificate env | Invoke-Expression"
    } else {
        "eval \"$(azure-double certificate env)\""
    };
    assert_eq!(settings["rootTrust"]["shell"], shell);

    assert_azure_cli(&settings, name, resource_manager, authority);
    assert_azure_powershell(&settings, name, resource_manager);
    assert_sdks(&settings, resource_manager);
    assert_command_shapes(&settings);

    let mut found = Vec::new();
    strings(&settings, &mut found);
    for text in &found {
        assert_no_public_host(text);
        assert_no_security_switch(text);
    }
    assert!(
        !state
            .join("azure-double")
            .join("cloud-registration.json")
            .exists(),
        "settings registers nothing"
    );
}

/// The Azure CLI entry sets the instance-discovery switch with main's note and registers and
/// selects the cloud with argument arrays.
fn assert_azure_cli(settings: &Value, name: &str, resource_manager: &str, authority: &str) {
    let azure_cli = &settings["clients"]["azureCli"];
    assert_eq!(
        azure_cli["environment"]["AZURE_CORE_INSTANCE_DISCOVERY"],
        "false"
    );
    let note = azure_cli["note"].as_str().expect("a note");
    assert!(note.contains("turns off authority validation"), "{note}");
    assert!(note.contains("Azure/double#389"), "{note}");
    let commands = azure_cli["commands"].as_array().expect("commands");
    let register: Vec<&str> = commands[0]
        .as_array()
        .expect("an argument array")
        .iter()
        .map(|argument| argument.as_str().expect("a string"))
        .collect();
    assert_eq!(register[..5], ["az", "cloud", "register", "--name", name]);
    for (option, value) in [
        ("--endpoint-resource-manager", resource_manager),
        ("--endpoint-active-directory", authority),
        (
            "--endpoint-active-directory-resource-id",
            PUBLIC_IDENTITIES[0],
        ),
    ] {
        let at = register
            .iter()
            .position(|argument| *argument == option)
            .unwrap_or_else(|| panic!("{option} in {register:?}"));
        assert_eq!(register[at + 1], value);
    }
    assert_eq!(
        commands[1],
        serde_json::json!(["az", "cloud", "set", "--name", name])
    );
}

/// The Azure PowerShell entry adds the environment, signs in with no other switch, since Resource
/// Manager serves the tenant and subscription lists the sign-in reads, and lists subscriptions.
fn assert_azure_powershell(settings: &Value, name: &str, resource_manager: &str) {
    let powershell: Vec<&str> = settings["clients"]["azurePowerShell"]["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(|command| command.as_str().expect("a command"))
        .collect();
    assert!(
        powershell[0].starts_with(&format!("Add-AzEnvironment -Name '{name}' ")),
        "{powershell:?}"
    );
    assert!(powershell[0].contains(&format!("'{resource_manager}'")));
    assert_eq!(
        powershell[1..],
        [
            format!("Connect-AzAccount -Environment '{name}'").as_str(),
            "Get-AzSubscription"
        ]
    );
    let note = settings["clients"]["azurePowerShell"]["note"]
        .as_str()
        .expect("a note");
    assert!(note.contains("needs no other switch"), "{note}");
    for stale in [
        "SkipContextPopulation",
        "Invoke-AzRestMethod",
        "doesn't serve",
    ] {
        assert!(
            !settings.to_string().contains(stale),
            "{stale} in {settings}"
        );
    }
}

/// Each command has the shape `azure-double cloud --help` states: the root trust command and each
/// Azure CLI command an argument array of strings, and each Azure PowerShell command one
/// PowerShell line.
fn assert_command_shapes(settings: &Value) {
    let help = azure_double(&["cloud", "--help"], &directory("cloud-settings-help"));
    let help = text(&help.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        help.contains(
            "the root trust command and the Azure CLI commands as argument arrays, and the \
             Azure PowerShell commands as PowerShell lines"
        ),
        "{help}"
    );
    let argument_array = |command: &Value| {
        command
            .as_array()
            .is_some_and(|words| !words.is_empty() && words.iter().all(Value::is_string))
    };
    assert!(
        argument_array(&settings["rootTrust"]["command"]),
        "{settings}"
    );
    let azure_cli = settings["clients"]["azureCli"]["commands"]
        .as_array()
        .expect("Azure CLI commands");
    assert_ne!(azure_cli.len(), 0, "{settings}");
    assert!(azure_cli.iter().all(argument_array), "{settings}");
    let powershell = settings["clients"]["azurePowerShell"]["commands"]
        .as_array()
        .expect("Azure PowerShell commands");
    assert_ne!(powershell.len(), 0, "{settings}");
    assert!(powershell.iter().all(Value::is_string), "{settings}");
}

/// Each SDK snippet names the instance and the public audience, and its gap says that the
/// credential can't validate Azure Double's authority and refuses to sign in. The .NET gap also
/// says that a sign-in without that validation, when the request fails, isn't supported.
fn assert_sdks(settings: &Value, resource_manager: &str) {
    let scope = "https://management.core.windows.net/.default";
    for sdk in ["dotnet", "python", "javascript"] {
        let entry = &settings["clients"][sdk];
        let snippet = entry["snippet"].as_str().expect("a snippet");
        assert!(snippet.contains(resource_manager), "{sdk}: {snippet}");
        assert!(
            snippet.contains(PUBLIC_IDENTITIES[0]) || snippet.contains(scope),
            "{sdk}: {snippet}"
        );
        let gap = entry["gap"].as_str().expect("a gap");
        for said in [
            "can't validate Azure Double's authority",
            "instance discovery",
            "refuses to sign in",
        ] {
            assert!(gap.contains(said), "{sdk}: {gap}");
        }
    }
    let dotnet = settings["clients"]["dotnet"]["gap"]
        .as_str()
        .expect("a gap");
    assert!(
        dotnet.contains(
            "goes on without validating the authority, and Azure Double doesn't support a \
             sign-in made that way"
        ),
        "{dotnet}"
    );
}

#[test]
fn text_settings_print_the_shell_line_and_each_client() {
    let state = directory("cloud-settings-text");
    let instance = Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", state.as_os_str())]);
    let json = settings_json(&instance, &state);
    let output = text(&printed(&instance, &state, false).stdout);
    let authority = json["cloud"]["authority"].as_str().expect("an authority");
    let shell = json["rootTrust"]["shell"].as_str().expect("a shell line");
    let register = json["clients"]["azureCli"]["commands"][0]
        .as_array()
        .expect("an argument array")
        .iter()
        .map(|argument| argument.as_str().expect("a string"))
        .collect::<Vec<_>>()
        .join(" ");
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let set = |name: &str, value: &str| {
        if cfg!(windows) {
            format!("$env:{name} = '{value}'")
        } else {
            format!("export {name}='{value}'")
        }
    };
    for expected in [
        shell.to_owned(),
        set("AZURE_AUTHORITY_HOST", authority),
        set("AZURE_CORE_INSTANCE_DISCOVERY", "false"),
        register,
        "az cloud set --name AzureDouble".to_owned(),
        format!(
            "azure-double cloud register --portal {}",
            instance.endpoint("portal")
        ),
    ] {
        assert!(
            lines.contains(&expected.as_str()),
            "expected the line {expected:?}:\n{output}"
        );
    }
    for powershell in json["clients"]["azurePowerShell"]["commands"]
        .as_array()
        .expect("commands")
    {
        let command = powershell.as_str().expect("a command");
        assert!(lines.contains(&command), "expected {command:?}:\n{output}");
    }
    for heading in [
        "Root trust",
        "Environment",
        "Azure CLI",
        "Azure PowerShell",
        ".NET",
        "Python",
        "JavaScript",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(heading)),
            "expected a section {heading:?}:\n{output}"
        );
    }
    assert!(
        output.contains("turns off authority validation"),
        "{output}"
    );
    assert_each_gap_under_its_snippet(&output, &json);
    assert_no_security_switch(&output);
}

/// In the text, each SDK's section holds its snippet and ends with its gap, the one the JSON
/// gives. Every gap says that the credential can't validate Azure Double's authority and refuses
/// to sign in, and only the .NET gap says that Azure Double doesn't support the sign-in
/// Azure.Identity makes without that validation.
fn assert_each_gap_under_its_snippet(output: &str, settings: &Value) {
    let dotnet_only = "Azure Double doesn't support a sign-in made that way";
    for (key, heading) in [
        ("dotnet", ".NET (Azure.ResourceManager):"),
        ("python", "Python (azure-mgmt-resource-subscriptions):"),
        (
            "javascript",
            "JavaScript (@azure/arm-resources-subscriptions):",
        ),
    ] {
        let lines = section(output, heading);
        let Some((gap, before)) = lines.split_last() else {
            panic!("expected a section {heading:?}:\n{output}");
        };
        assert!(
            gap.starts_with("Gap: "),
            "{key}: the gap ends its section:\n{output}"
        );
        assert!(
            !before.iter().any(|line| line.starts_with("Gap: ")),
            "{key}: one gap in its section:\n{output}"
        );
        assert_eq!(
            gap.contains(dotnet_only),
            key == "dotnet",
            "{key}: the .NET warning is under .NET alone: {gap}"
        );
        for said in [
            "can't validate Azure Double's authority",
            "instance discovery",
            "refuses to sign in",
        ] {
            assert!(gap.contains(said), "{key}: {gap}");
        }
        assert_eq!(*gap, settings["clients"][key]["gap"], "{key}");
        let snippet: Vec<&str> = settings["clients"][key]["snippet"]
            .as_str()
            .expect("a snippet")
            .lines()
            .collect();
        assert!(
            before
                .windows(snippet.len())
                .any(|window| window == snippet.as_slice()),
            "{key}: the snippet comes before its gap:\n{output}"
        );
    }
    assert_eq!(
        output.matches(dotnet_only).count(),
        1,
        "the .NET warning is printed once:\n{output}"
    );
}

#[test]
fn a_wildcard_key_vault_origin_gives_its_dns_suffix_to_each_client() {
    let state = directory("cloud-settings-key-vault");
    let instance = Instance::start_with(
        BIN,
        &[
            "--key-vault-origin",
            "https://*.vault.azure-double.localhost:0",
        ],
        &[("XDG_STATE_HOME", state.as_os_str())],
    );
    let settings = settings_json(&instance, &state);
    let suffix = settings["cloud"]["keyVaultDnsSuffix"]
        .as_str()
        .unwrap_or_else(|| panic!("a Key Vault DNS suffix: {settings}"));
    assert!(
        suffix.starts_with("vault.azure-double.localhost:"),
        "{suffix}"
    );
    assert_eq!(
        settings["vaultHostSuffix"], suffix,
        "the wildcard origin's suffix is also where its vaults are: {settings}"
    );
    let register = &settings["clients"]["azureCli"]["commands"][0];
    let arguments = register.as_array().expect("an argument array");
    let at = arguments
        .iter()
        .position(|argument| argument == "--suffix-keyvault-dns")
        .unwrap_or_else(|| panic!("--suffix-keyvault-dns in {register}"));
    assert_eq!(arguments[at + 1], format!(".{suffix}"));
    let add = settings["clients"]["azurePowerShell"]["commands"][0]
        .as_str()
        .expect("a command");
    assert!(
        add.contains(&format!("-AzureKeyVaultDnsSuffix '{suffix}'")),
        "{add}"
    );
    let output = text(&printed(&instance, &state, false).stdout);
    assert!(
        output.contains(&format!("Vault host suffix: {suffix}")),
        "{output}"
    );
}

#[test]
fn the_default_gives_the_key_vault_dns_suffix_its_vaults_are_served_under() {
    let state = directory("cloud-settings-default-vaults");
    let instance = Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", state.as_os_str())]);
    let settings = settings_json(&instance, &state);
    assert_eq!(settings["addressing"], "localhost", "{settings}");
    let origin = instance.endpoint("keyVault");
    let (_, port) = origin
        .trim_end_matches('/')
        .rsplit_once(':')
        .unwrap_or_else(|| panic!("a Key Vault port in {origin}"));
    let suffix = format!("vault.azure-double.localhost:{port}");
    assert_eq!(settings["vaultHostSuffix"], suffix.as_str(), "{settings}");
    assert_eq!(
        settings["cloud"].get("keyVaultDnsSuffix"),
        None,
        "register passes a suffix only for a wildcard origin: {settings}"
    );
    assert_eq!(
        settings.get("keyVaultDnsSuffix"),
        None,
        "one name per rule: {settings}"
    );
    let output = text(&printed(&instance, &state, false).stdout);
    assert!(
        output.contains(&format!("Vault host suffix: {suffix}")),
        "{output}"
    );
}

#[test]
fn storage_and_app_configuration_are_listed_at_their_localhost_addresses_without_a_client() {
    let state = directory("cloud-settings-listeners");
    let instance = Instance::start_with(
        BIN,
        &[
            "--addressing",
            "named",
            "--portal-port",
            "0",
            "--resource-manager-origin",
            "https://management.azure-double.localhost:0",
            "--authority-origin",
            "https://login.azure-double.localhost:0",
            "--graph-origin",
            "https://graph.azure-double.localhost:0",
            "--key-vault-origin",
            "https://*.vault.azure-double.localhost:0",
            "--blob-port",
            "0",
            "--queue-port",
            "0",
            "--app-configuration-port",
            "0",
        ],
        &[("XDG_STATE_HOME", state.as_os_str())],
    );
    let settings = settings_json(&instance, &state);
    assert_eq!(settings["addressing"], "named", "{settings}");
    let output = text(&printed(&instance, &state, false).stdout);
    for service in ["blob", "queue", "appConfiguration"] {
        let origin = instance.endpoint(service);
        assert!(
            origin
                .split_once("://")
                .is_some_and(|(_, rest)| rest.starts_with("localhost:")),
            "{service} keeps a localhost address under Azure Double's own cloud: {origin}"
        );
        assert_eq!(settings["endpoints"][service], origin, "{settings}");
        assert!(
            output.contains(&format!("{service}: {origin}")),
            "the text lists {service} among the service addresses: {output}"
        );
    }
    let clients: Vec<&str> = settings["clients"]
        .as_object()
        .expect("the clients")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        clients,
        [
            "azureCli",
            "azurePowerShell",
            "dotnet",
            "javascript",
            "python"
        ],
        "Blob Storage, Queue Storage, and App Configuration answer 501, so no client snippet names them: \
         {settings}"
    );
}

/// The indented lines of the text section headed `heading`, without their indentation.
fn section<'a>(text: &'a str, heading: &str) -> Vec<&'a str> {
    text.lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .map(|line| &line[2..])
        .collect()
}

/// The printed Environment lines and the variable lines of the Azure CLI and Python sections, run
/// as given in a POSIX shell, set each variable for every program the shell starts, to exactly
/// the value the JSON gives, even when the state directory's path holds a space and a single
/// quote.
#[cfg(unix)]
#[test]
fn the_printed_variables_reach_a_program_the_shell_starts_exactly() {
    let state = directory("cloud settings it's");
    let instance = Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", state.as_os_str())]);
    let json = settings_json(&instance, &state);
    let output = text(&printed(&instance, &state, false).stdout);
    let mut expected: Vec<(String, String)> = Vec::new();
    for variables in [
        &json["environment"],
        &json["clients"]["azureCli"]["environment"],
        &json["clients"]["python"]["environment"],
    ] {
        for (name, value) in variables.as_object().expect("variables") {
            expected.push((name.clone(), value.as_str().expect("a value").to_owned()));
        }
    }
    assert!(
        expected
            .iter()
            .any(|(name, value)| name == "REQUESTS_CA_BUNDLE" && value.contains(" it's")),
        "the bundle is in the state directory: {json}"
    );
    let mut script: Vec<&str> = section(&output, "Environment, for every client:");
    for (client, heading) in [
        ("azureCli", "Azure CLI:"),
        ("python", "Python (azure-mgmt-resource-subscriptions):"),
    ] {
        let variables = json["clients"][client]["environment"]
            .as_object()
            .expect("variables")
            .len();
        script.extend(&section(&output, heading)[..variables]);
    }
    script.push("exec env");
    let mut shell = std::process::Command::new("sh");
    shell.arg("-c").arg(script.join("\n"));
    for (name, _) in &expected {
        shell.env_remove(name);
    }
    let run = shell.output().expect("sh runs");
    assert_eq!(
        run.status.code(),
        Some(0),
        "{}{}",
        text(&run.stdout),
        text(&run.stderr)
    );
    let seen = text(&run.stdout);
    for (name, value) in &expected {
        let line = format!("{name}={value}");
        assert!(
            seen.lines().any(|seen| seen == line),
            "a program the shell starts sees {line:?}, from the lines {script:?}:\n{seen}"
        );
    }
}

/// The printed one-command shortcut, run as given in a POSIX shell, registers the cloud of the
/// instance whose settings were read, even on a portal that isn't the default.
#[cfg(unix)]
#[test]
fn the_printed_register_shortcut_registers_the_instance_the_settings_came_from() {
    let root = directory("cloud-settings-shortcut");
    let state = root.join("state");
    let bin = root.join("bin");
    for directory in [&state, &bin, &root.join("home"), &root.join("azure")] {
        fs::create_dir_all(directory).expect("a directory");
    }
    std::os::unix::fs::symlink(BIN, bin.join("azure-double")).expect("a link to azure-double");
    let instance = Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", state.as_os_str())]);
    let portal = instance.endpoint("portal");
    assert_ne!(
        instance.port("portal"),
        7400,
        "the portal isn't the default"
    );
    let cloud = instance.call("GET", "/api/status", None, None).json()["cloud"]["name"].clone();
    let output = text(&printed(&instance, &state, false).stdout);
    let azure_cli = section(&output, "Azure CLI:");
    let shortcut = azure_cli
        .iter()
        .skip_while(|line| !line.starts_with("Or register and select the cloud"))
        .nth(1)
        .unwrap_or_else(|| panic!("a shortcut after the lead-in:\n{output}"));
    // Only azure-double is on the path, so no installed client changes, and register reads the
    // instance before it skips each one.
    let run = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("{shortcut} --output json"))
        .env("PATH", &bin)
        .env("XDG_STATE_HOME", &state)
        .env("HOME", root.join("home"))
        .env("AZURE_CONFIG_DIR", root.join("azure"))
        .env_remove("AZURE_DOUBLE_SEED")
        .env_remove("AZURE_DOUBLE_SERVICES")
        .output()
        .expect("sh runs");
    assert_eq!(
        run.status.code(),
        Some(0),
        "{shortcut}: {}{}",
        text(&run.stdout),
        text(&run.stderr)
    );
    let registered: Value = serde_json::from_slice(&run.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", text(&run.stdout)));
    assert_eq!(registered["portal"], portal, "{registered}");
    assert_eq!(registered["cloud"], cloud, "{registered}");
}
