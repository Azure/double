//! Shows that `azure-double cloud register` adds Azure Double's cloud to the released Azure CLI
//! and Azure PowerShell, so that each signs in and reads a subscription through it, and that
//! `azure-double cloud unregister` leaves each client's list of clouds, and its selection, as
//! it was before. Register reads the endpoints from the running instance, so the test runs it on
//! ports other than the defaults, and register refuses, changing nothing, when no instance runs.
//!
//! The test needs the Azure CLI's `az`, and PowerShell's `pwsh` with the `Az.Accounts` module,
//! on `PATH`, builds only with the `engine` feature, and fails when either is missing. Each
//! client keeps its configuration in the test's own directory, and each trusts the installation
//! root through a setting in the test's environment, so no trust store and no configuration
//! outside that directory changes. Every listener is on `localhost`, so the clients need no
//! network. Run it with
//! `cargo test --locked -p azure-double --features engine --test cloud_register`.

#![cfg(target_os = "linux")]

#[path = "support/instance.rs"]
#[expect(dead_code, reason = "this test needs only the process and its portal")]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use instance::Instance;
use serde_json::json;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const ARM_SP: &str = "88888888-8888-4888-8888-888888888888";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECRET: &str = "cloud-register-client-secret";

/// Resource Manager's origin: on `localhost`, as under the default addressing, but not on its
/// default port, so that only the running instance can tell register where it is.
const RESOURCE_MANAGER: &str = "https://localhost:17401";
const AUTHORITY: &str = "https://localhost:17402";

const ORIGINS: [(&str, &str); 3] = [
    ("--resource-manager-origin", RESOURCE_MANAGER),
    ("--authority-origin", AUTHORITY),
    ("--graph-origin", "https://localhost:17403"),
];

/// A portal address nothing listens at.
const NO_PORTAL: &str = "http://127.0.0.1:1/";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The directories the clients and Azure Double keep their configuration in.
struct Homes {
    home: PathBuf,
    azure_cli: PathBuf,
    state: PathBuf,
}

impl Homes {
    fn new(directory: &Path) -> Self {
        if directory.exists() {
            fs::remove_dir_all(directory).expect("the old test directory is removable");
        }
        let homes = Self {
            home: directory.join("home"),
            azure_cli: directory.join("azure-cli"),
            state: directory.join("state"),
        };
        for path in [&homes.home, &homes.azure_cli, &homes.state] {
            fs::create_dir_all(path).expect("the directory is created");
        }
        fs::set_permissions(&homes.state, fs::Permissions::from_mode(0o700)).expect("mode 0700");
        homes
    }

    fn variables(&self) -> [(&'static str, &OsStr); 7] {
        [
            ("HOME", self.home.as_os_str()),
            ("AZURE_CONFIG_DIR", self.azure_cli.as_os_str()),
            ("XDG_STATE_HOME", self.state.as_os_str()),
            ("AZURE_CORE_COLLECT_TELEMETRY", OsStr::new("false")),
            ("AZURE_CORE_NO_COLOR", OsStr::new("true")),
            ("POWERSHELL_TELEMETRY_OPTOUT", OsStr::new("1")),
            ("POWERSHELL_UPDATECHECK", OsStr::new("Off")),
        ]
    }

    /// Runs `program` with `args`, these homes, and `extra` variables.
    fn run(&self, program: &str, args: &[&str], extra: &[(&str, &str)]) -> Output {
        Command::new(program)
            .args(args)
            .env_remove("AZURE_DOUBLE_SEED")
            .envs(self.variables())
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("could not start {program}: {error}"))
    }

    /// Runs `program` and returns its standard output, failing the test when it fails.
    fn checked(&self, program: &str, args: &[&str], extra: &[(&str, &str)]) -> String {
        let output = self.run(program, args, extra);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{program} {args:?}:\n{}{}",
            text(&output.stdout),
            text(&output.stderr)
        );
        text(&output.stdout)
    }

    fn azure_double(&self, args: &[&str]) -> String {
        self.checked(BIN, args, &[])
    }

    fn record(&self) -> PathBuf {
        self.state
            .join("azure-double")
            .join("cloud-registration.json")
    }

    /// Puts a file that isn't a record where register keeps its record.
    fn write_malformed_record(&self) {
        let directory = self.state.join("azure-double");
        fs::create_dir_all(&directory).expect("the state directory is created");
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).expect("mode 0700");
        fs::write(self.record(), "not a record").expect("the file is written");
    }

    /// Starts Azure Double on free ports, with these homes' state.
    fn start(&self) -> Instance {
        Instance::start_with(BIN, &[], &[("XDG_STATE_HOME", self.state.as_os_str())])
    }

    /// The clouds the Azure CLI lists, with the active one marked.
    fn azure_cli_clouds(&self) -> String {
        self.checked(
            "az",
            &[
                "cloud",
                "list",
                "--query",
                "[].[name, isActive]",
                "--output",
                "tsv",
            ],
            &[],
        )
    }

    /// Runs `script` in PowerShell with `Az.Accounts` imported.
    fn pwsh(&self, script: &str, extra: &[(&str, &str)]) -> String {
        self.checked(
            "pwsh",
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!("$ErrorActionPreference = 'Stop'; Import-Module Az.Accounts; {script}"),
            ],
            extra,
        )
    }

    /// The name of Azure PowerShell's default context.
    fn azure_powershell_context(&self) -> String {
        self.pwsh("\"context=$((Get-AzContext).Name)\"", &[])
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned()
    }

    /// The environments Azure PowerShell lists, by name.
    fn azure_powershell_environments(&self) -> String {
        self.pwsh(
            "(Get-AzEnvironment | Sort-Object Name | ForEach-Object Name) -join ','",
            &[],
        )
    }
}

/// Starts Azure Double on the default addressing's origins, with a tenant whose client signs in
/// with a secret and sees one subscription.
fn start(homes: &Homes) -> Instance {
    let mut extra = Vec::new();
    for (option, origin) in ORIGINS {
        extra.extend([option, origin]);
    }
    let instance =
        Instance::start_with(BIN, &extra, &[("XDG_STATE_HOME", homes.state.as_os_str())]);
    let tenant = json!({
        "organization": {"id": TENANT, "displayName": "Contoso",
            "verifiedDomains": [{"name": "contoso.example"}]},
        "applications": [{"id": CLIENT, "appId": CLIENT,
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": CLIENT_SP, "appId": CLIENT},
            {"id": ARM_SP, "appId": ARM_APP, "servicePrincipalNames": [ARM_APP,
                "https://management.azure.com/", "https://management.azure.com",
                "https://management.core.windows.net/", "https://management.core.windows.net"]}],
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First"}]
    });
    let imported = instance.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({"document": tenant}).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    instance
}

/// The arguments that register the cloud of the instance whose portal is at `portal`.
fn register(portal: &str) -> Vec<&str> {
    vec!["cloud", "register", "--portal", portal]
}

/// The test's own directory named `name`.
fn directory(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name)
}

/// The value `certificate env` exports as `name`.
fn exported(environment: &str, name: &str) -> String {
    let prefix = format!("export {name}=");
    let value = environment
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()));
    let Some(value) = value else {
        panic!("an {name} line:\n{environment}");
    };
    value.trim_matches('\'').to_owned()
}

/// Selects a cloud other than each client's default, so that unregister has to select it again
/// rather than fall back to the default. Azure PowerShell selects a cloud through its default
/// context, which this sign-in with a token makes without a request.
fn select_other_clouds(homes: &Homes) {
    homes.checked("az", &["cloud", "set", "--name", "AzureChinaCloud"], &[]);
    homes.pwsh(
        &format!(
            "Connect-AzAccount -Environment AzureChinaCloud -AccessToken 'unused' -AccountId \
             'previous@contoso.example' -Tenant '{TENANT}' -Subscription '{SUBSCRIPTION}' \
             -ContextName 'previous' -SkipContextPopulation -SkipValidation | Out-Null"
        ),
        &[],
    );
}

/// Signs each client in through the registered cloud and reads the subscription through it.
fn read_through_the_registered_cloud(homes: &Homes, root: &str, directories: &str) {
    // The Azure CLI signs in at the registered authority, then reads the subscription from the
    // registered Resource Manager with a token for the registered audience. Two documented
    // settings in the test's environment, not in any client's code, let it: its bundle setting
    // trusts the installation root, and its instance discovery setting keeps MSAL from asking
    // the public cloud about an authority it has never heard of.
    let trust = [
        ("REQUESTS_CA_BUNDLE", root),
        ("AZURE_CORE_INSTANCE_DISCOVERY", "false"),
    ];
    let signed_in = homes.checked(
        "az",
        &[
            "login",
            "--service-principal",
            "--username",
            CLIENT,
            "--password",
            SECRET,
            "--tenant",
            TENANT,
            "--query",
            "[].id",
            "--output",
            "tsv",
        ],
        &trust,
    );
    assert_eq!(signed_in.trim(), SUBSCRIPTION);
    let account = homes.checked(
        "az",
        &[
            "account",
            "show",
            "--query",
            "environmentName",
            "--output",
            "tsv",
        ],
        &[],
    );
    assert_eq!(account.trim(), "AzureDouble");
    let read = homes.checked(
        "az",
        &[
            "rest",
            "--method",
            "get",
            "--url",
            &format!("{RESOURCE_MANAGER}/subscriptions/{SUBSCRIPTION}?api-version=2022-12-01"),
            "--query",
            "subscriptionId",
            "--output",
            "tsv",
        ],
        &trust,
    );
    assert_eq!(read.trim(), SUBSCRIPTION);

    // Azure PowerShell signs in with the registered environment and reads the same subscription
    // through it, trusting the installation root through the settings `certificate env` prints.
    // Its sign-in skips listing subscriptions: Azure PowerShell lists them at an API version
    // Resource Manager doesn't serve yet.
    let read = homes.pwsh(
        &format!(
            "$credential = [pscredential]::new('{CLIENT}', (ConvertTo-SecureString '{SECRET}' \
             -AsPlainText -Force)); Connect-AzAccount -Environment AzureDouble -ServicePrincipal \
             -Credential $credential -Tenant '{TENANT}' -SkipContextPopulation | Out-Null; \
             $response = Invoke-AzRestMethod -Method GET -Path \
             '/subscriptions/{SUBSCRIPTION}?api-version=2022-12-01'; \
             \"$((Get-AzContext).Environment.Name) $($response.StatusCode) \
             $(($response.Content | ConvertFrom-Json).subscriptionId)\""
        ),
        &[("SSL_CERT_DIR", directories)],
    );
    assert_eq!(
        read.lines()
            .last()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>(),
        ["AzureDouble", "200", SUBSCRIPTION],
        "{read}"
    );
}

#[test]
fn registered_clients_sign_in_through_the_cloud_and_unregister_restores_them() {
    let homes = Homes::new(&directory("cloud-register"));
    select_other_clouds(&homes);
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    assert!(
        clouds_before.contains("AzureChinaCloud\tTrue"),
        "{clouds_before}"
    );
    assert_eq!(homes.azure_powershell_context(), "context=previous");
    assert!(
        !environments_before.contains("AzureDouble"),
        "{environments_before}"
    );

    let instance = start(&homes);
    let environment = homes.azure_double(&["certificate", "env"]);
    let root = exported(&environment, "NODE_EXTRA_CA_CERTS");
    let directories = exported(&environment, "SSL_CERT_DIR");

    let registered = homes.azure_double(&register(instance.endpoint("portal")));
    // Under the default, every address is one Azure Double listens at: none is the public
    // cloud's.
    for public in [
        "login.microsoftonline.com",
        "management.azure.com",
        "graph.microsoft.com",
        "vault.azure.net",
    ] {
        assert!(!registered.contains(public), "{public}:\n{registered}");
    }
    for line in [
        "Change: Register the cloud AzureDouble in the Azure CLI",
        "Undo: azure-double cloud unregister --client azure-cli",
        "Change: Add the environment AzureDouble to Azure PowerShell",
        "Undo: azure-double cloud unregister --client azure-powershell",
    ] {
        assert!(
            registered.lines().any(|printed| printed.starts_with(line)),
            "expected a line starting {line:?}:\n{registered}"
        );
    }
    assert!(
        homes.azure_cli_clouds().contains("AzureDouble\tTrue"),
        "the Azure CLI uses the registered cloud"
    );
    // The registered endpoints are the ones the instance serves, ports included.
    let endpoints = homes.checked(
        "az",
        &[
            "cloud",
            "show",
            "--name",
            "AzureDouble",
            "--query",
            "[endpoints.resourceManager, endpoints.activeDirectory]",
            "--output",
            "tsv",
        ],
        &[],
    );
    assert_eq!(
        endpoints.split_whitespace().collect::<Vec<_>>(),
        [format!("{RESOURCE_MANAGER}/").as_str(), AUTHORITY],
        "{registered}"
    );

    read_through_the_registered_cloud(&homes, &root, &directories);

    let unregistered = homes.azure_double(&["cloud", "unregister"]);
    for line in [
        "Change: Select the cloud AzureChinaCloud in the Azure CLI, then remove the cloud \
         AzureDouble",
        "Change: Select the context previous in Azure PowerShell, then remove the environment \
         AzureDouble",
    ] {
        assert!(
            unregistered
                .lines()
                .any(|printed| printed.starts_with(line)),
            "expected a line starting {line:?}:\n{unregistered}"
        );
    }
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert_eq!(homes.azure_powershell_environments(), environments_before);
    assert_eq!(homes.azure_powershell_context(), "context=previous");
    assert!(
        !homes.record().exists(),
        "unregister removes the record of what register changed"
    );
}

#[test]
fn register_changes_nothing_when_no_instance_answers() {
    let homes = Homes::new(&directory("cloud-register-no-instance"));
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();

    // With no instance running, register has no endpoints to register: it changes nothing and
    // names the command that starts one.
    let refused = homes.run(BIN, &register(NO_PORTAL), &[]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("'azure-double start'"),
        "{}",
        text(&refused.stderr)
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert_eq!(homes.azure_powershell_environments(), environments_before);
    assert!(
        !homes.record().exists(),
        "a refused register records nothing"
    );
}

#[test]
fn a_malformed_record_stops_register_before_it_changes_anything() {
    let homes = Homes::new(&directory("cloud-register-malformed-register"));
    homes.checked("az", &["cloud", "set", "--name", "AzureChinaCloud"], &[]);
    let clouds_before = homes.azure_cli_clouds();
    homes.write_malformed_record();
    let instance = homes.start();

    let mut args = register(instance.endpoint("portal"));
    args.extend(["--client", "azure-cli"]);
    let refused = homes.run(BIN, &args, &[]);
    assert_ne!(refused.status.code(), Some(0), "{}", text(&refused.stdout));
    assert!(
        text(&refused.stderr).contains("isn't a record Azure Double wrote"),
        "{}",
        text(&refused.stderr)
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
}

#[test]
fn a_malformed_record_stops_unregister_before_it_changes_anything() {
    let homes = Homes::new(&directory("cloud-register-malformed-unregister"));
    homes.checked("az", &["cloud", "set", "--name", "AzureChinaCloud"], &[]);
    let instance = homes.start();
    let mut args = register(instance.endpoint("portal"));
    args.extend(["--client", "azure-cli"]);
    homes.azure_double(&args);
    let clouds_registered = homes.azure_cli_clouds();
    assert!(
        clouds_registered.contains("AzureDouble\tTrue"),
        "{clouds_registered}"
    );
    homes.write_malformed_record();

    let refused = homes.run(BIN, &["cloud", "unregister", "--client", "azure-cli"], &[]);
    assert_ne!(refused.status.code(), Some(0), "{}", text(&refused.stdout));
    assert!(
        text(&refused.stderr).contains("isn't a record Azure Double wrote"),
        "{}",
        text(&refused.stderr)
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_registered);
}

#[test]
fn the_undo_unregister_prints_registers_the_cloud_again() {
    let homes = Homes::new(&directory("cloud-register-undo-as-printed"));
    let instance = homes.start();
    let mut args = register(instance.endpoint("portal"));
    args.extend(["--client", "azure-cli"]);
    homes.azure_double(&args);
    let unregistered = homes.azure_double(&["cloud", "unregister", "--client", "azure-cli"]);
    assert!(
        !homes.azure_cli_clouds().contains("AzureDouble"),
        "{unregistered}"
    );

    // The undo works as printed, on the instance that served the cloud.
    let undo = unregistered
        .lines()
        .find_map(|line| line.strip_prefix("Undo: azure-double "))
        .unwrap_or_else(|| panic!("unregister prints its undo: {unregistered}"));
    let undo: Vec<&str> = undo.split_whitespace().collect();
    let registered = homes.run(BIN, &undo, &[]);
    assert_eq!(
        registered.status.code(),
        Some(0),
        "{}",
        text(&registered.stderr)
    );
    let clouds = homes.azure_cli_clouds();
    assert!(clouds.contains("AzureDouble\tTrue"), "{clouds}");
}
