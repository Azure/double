//! Shows that `azure-double cloud register` adds Azure Double's cloud to the released Azure CLI
//! and Azure PowerShell, so that each signs in and reads a subscription through it, and that
//! `azure-double cloud unregister` leaves each client's list of clouds, and its selection, as
//! it was before. Register reads the endpoints from the running instance, so the test runs it on
//! ports other than the defaults, and register refuses, changing nothing, when no instance runs.
//! Each command also changes nothing when its record can't be read or written, register refuses
//! a second cloud, and unregister leaves what register didn't add. When a client fails, the error
//! gives the client's message, and the undo it prints, or a second unregister, puts each client
//! back as it was.
//! It also shows that the settings `azure-double cloud settings --output json` prints are all
//! each released client needs to sign in and read the subscription. Under
//! `--addressing named` with every default, the Azure CLI signs in and lists the tenant's users
//! through Microsoft Graph, both in the cloud the printed settings register and in the cloud its
//! endpoint discovery registers, and no request it makes and no token it holds names a host or
//! audience outside Azure Double's own cloud.
//!
//! The test needs the Azure CLI's `az`, and PowerShell's `pwsh` with the `Az.Accounts` module,
//! on `PATH`, builds only with the `engine` feature, and fails when either is missing. Each
//! client keeps its configuration in the test's own directory, and each trusts the installation
//! root through a setting in the test's environment, so no trust store and no configuration
//! outside that directory changes. Every listener is on the loopback interface, so the clients
//! need no network. The named test listens on the default ports 7401 to 7404, which must be
//! free, and needs `management`, `login` and `graph` under `azure-double.localhost` to resolve
//! to 127.0.0.1, which a line in `/etc/hosts` gives. Tests listen on fixed ports, so run them
//! one at a time:
//! `cargo test --locked -p azure-double --features engine --test cloud_register -- --test-threads=1`.

#![cfg(target_os = "linux")]

#[expect(dead_code, reason = "this test uses only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[path = "../../../xtask/tests/support/executable.rs"]
mod executable;
#[path = "support/instance.rs"]
#[expect(dead_code, reason = "this test needs only the process and its portal")]
mod instance;
#[expect(dead_code, reason = "these tests use only part of the shell helper")]
#[path = "support/shell.rs"]
mod shell;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use child::Child;
use instance::Instance;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const ARM_SP: &str = "88888888-8888-4888-8888-888888888888";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECRET: &str = "cloud-register-client-secret";

/// The options that put each listener on `localhost`, as under the default addressing, but on a
/// free port, so that only the running instance can tell register where it is, and tests that
/// run at the same time don't use the same ports.
const ORIGINS: [&str; 6] = [
    "--resource-manager-origin",
    "https://localhost:0",
    "--authority-origin",
    "https://localhost:0",
    "--graph-origin",
    "https://localhost:0",
];

/// A portal address nothing listens at.
const NO_PORTAL: &str = "http://127.0.0.1:1/";

/// The settings that keep the clients from sending telemetry or checking for a newer version,
/// which Azure Double gives every client it starts.
const OPT_OUTS: [(&str, &str); 5] = [
    ("AZURE_CORE_COLLECT_TELEMETRY", "false"),
    ("AZURE_CORE_CHECK_VERSION", "false"),
    ("POWERSHELL_TELEMETRY_OPTOUT", "1"),
    ("POWERSHELL_UPDATECHECK", "Off"),
    ("AZUREPS_CHECK_FOR_UPGRADE", "false"),
];

/// Bounds each `azure-double` command the test runs. Register and unregister each start the
/// clients several times, and PowerShell takes seconds to start.
const COMMAND_LIMIT: Duration = Duration::from_secs(180);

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

    fn variables(&self) -> [(&'static str, &OsStr); 4] {
        [
            ("HOME", self.home.as_os_str()),
            ("AZURE_CONFIG_DIR", self.azure_cli.as_os_str()),
            ("XDG_STATE_HOME", self.state.as_os_str()),
            ("AZURE_CORE_NO_COLOR", OsStr::new("true")),
        ]
    }

    /// Runs `program` with `args`, these homes, and `extra` variables. A client the test runs
    /// itself gets the opt-outs; Azure Double runs without them, so the clients it starts have
    /// them only when it sets them. Azure Double runs through the shared process helper, which
    /// bounds the wait for it to exit.
    fn run(&self, program: &str, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_remove("AZURE_DOUBLE_SEED")
            .envs(self.variables());
        if program == BIN {
            for (name, _) in OPT_OUTS {
                command.env_remove(name);
            }
            command.envs(extra.iter().copied());
            let (status, stdout, stderr) = Child::spawn(&mut command).exit_within(COMMAND_LIMIT);
            return Output {
                status,
                stdout: stdout.into_bytes(),
                stderr: stderr.into_bytes(),
            };
        }
        command
            .envs(OPT_OUTS)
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
        environment_names(&self.pwsh(LIST_ENVIRONMENTS, &[]))
    }
}

/// Prints each environment name after `environment=`, so that [`environment_names`] can tell the
/// names from the warnings that PowerShell writes to standard output too.
const LIST_ENVIRONMENTS: &str =
    "Get-AzEnvironment | Sort-Object Name | ForEach-Object { \"environment=$($_.Name)\" }";

/// The names in what [`LIST_ENVIRONMENTS`] printed, separated by commas.
fn environment_names(output: &str) -> String {
    let names: Vec<&str> = output
        .lines()
        .filter_map(|line| line.trim_end().strip_prefix("environment="))
        .collect();
    assert!(!names.is_empty(), "no environment in\n{output}");
    names.join(",")
}

/// Starts Azure Double on the origins in [`ORIGINS`], with a tenant whose client signs in
/// with a secret and sees one subscription.
fn start(homes: &Homes) -> Instance {
    let instance = Instance::start_with(
        BIN,
        &ORIGINS,
        &[("XDG_STATE_HOME", homes.state.as_os_str())],
    );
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
    shell::evaluated(environment, &[name]).remove(0)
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

/// Signs each client in through the registered cloud and reads the subscription through it, from
/// the Resource Manager endpoint `resource_manager`.
fn read_through_the_registered_cloud(
    homes: &Homes,
    resource_manager: &str,
    root: &str,
    directories: &str,
) {
    // The Azure CLI signs in at the registered authority, then reads the subscription from the
    // registered Resource Manager with a token for the registered audience. Two documented
    // settings in the test's environment, not in any client's code, let it: its bundle setting
    // trusts the installation root, and its instance discovery setting keeps MSAL from asking
    // the public cloud about an authority it has never heard of.
    let trust = [
        ("REQUESTS_CA_BUNDLE", root),
        // WARNING: Don't keep this setting in production code. It turns off authority
        // validation, so the client doesn't confirm that its sign-in server is a genuine
        // Microsoft one. It's off here only because the client can't validate Azure
        // Double's authority:
        // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        // and https://github.com/Azure/double/issues/986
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
            &format!("{resource_manager}subscriptions/{SUBSCRIPTION}?api-version=2022-12-01"),
            "--query",
            "subscriptionId",
            "--output",
            "tsv",
        ],
        &trust,
    );
    assert_eq!(read.trim(), SUBSCRIPTION);

    // Azure PowerShell signs in with the registered environment, which populates its context from
    // the registered Resource Manager's subscription list, lists the tenant, and reads the same
    // subscription, trusting the installation root through the settings `certificate env`
    // prints. No warning says Azure Double doesn't emulate a call, and the tenant list doesn't
    // warn.
    // A service principal sign-in always warns that its secret is kept in keystore.cache.
    let read = homes.pwsh(
        &format!(
            "$credential = [pscredential]::new('{CLIENT}', (ConvertTo-SecureString '{SECRET}' \
             -AsPlainText -Force)); Connect-AzAccount -Environment AzureDouble -ServicePrincipal \
             -Credential $credential -Tenant '{TENANT}' -WarningVariable signedIn | Out-Null; \
             $tenant = Get-AzTenant -WarningVariable warned; \
             $response = Invoke-AzRestMethod -Method GET -Path \
             '/subscriptions/{SUBSCRIPTION}?api-version=2022-12-01'; \
             @($signedIn) + @($warned) | ForEach-Object {{ \"warning: $_\" }}; \
             $keystore = @($signedIn | Where-Object {{ \"$_\" -like '*keystore.cache*' }}).Count; \
             $unemulated = @(@($signedIn) + @($warned) | Where-Object {{ \"$_\" -like \
             '*doesn''t emulate*' }}).Count; \
             \"$((Get-AzContext).Environment.Name) $((Get-AzContext).Subscription.Id) \
             $($tenant.Id) $($tenant.Name) $($signedIn.Count) $keystore $unemulated \
             $($warned.Count) $($response.StatusCode) \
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
        [
            "AzureDouble",
            SUBSCRIPTION,
            TENANT,
            "Contoso",
            "1",
            "1",
            "0",
            "0",
            "200",
            SUBSCRIPTION
        ],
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
    let resource_manager = instance.endpoint("resourceManager");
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
        [
            resource_manager,
            instance.endpoint("authority").trim_end_matches('/')
        ],
        "{registered}"
    );

    read_through_the_registered_cloud(&homes, resource_manager, &root, &directories);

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

/// Runs `azure-double` with `args` and checks that it fails and that its message holds each of
/// `expected`.
fn assert_refused(homes: &Homes, args: &[&str], expected: &[&str]) {
    assert_failed(&homes.run(BIN, args, &[]), args, expected);
}

/// The same as [`assert_refused`], with `path` as the `PATH` that `azure-double` finds the
/// clients on.
fn assert_refused_on(homes: &Homes, path: &str, args: &[&str], expected: &[&str]) {
    assert_failed(&homes.run(BIN, args, &[("PATH", path)]), args, expected);
}

/// Checks that `refused`, a run with `args`, failed and that its message holds each of
/// `expected`.
fn assert_failed(refused: &Output, args: &[&str], expected: &[&str]) {
    let message = text(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{args:?}: {message}");
    for part in expected {
        assert!(message.contains(part), "{args:?}, {part:?}: {message}");
    }
}

/// Runs `azure-double cloud unregister` and checks that it prints each of `expected`, and
/// announces no change.
fn assert_unregister_changes_nothing(homes: &Homes, expected: &[&str]) {
    let printed = homes.azure_double(&["cloud", "unregister"]);
    for line in expected {
        assert!(
            printed.lines().any(|found| found == *line),
            "{line}: {printed}"
        );
    }
    assert!(!printed.contains("Change:"), "{printed}");
}

#[test]
fn register_refuses_a_second_cloud_until_the_first_is_unregistered() {
    let homes = Homes::new(&directory("cloud-register-second-cloud"));
    let first = homes.start();
    homes.azure_double(&register(first.endpoint("portal")));
    let clouds_registered = homes.azure_cli_clouds();
    let environments_registered = homes.azure_powershell_environments();
    let record = fs::read(homes.record()).expect("register writes its record");

    let second = Instance::start_with(
        BIN,
        &[
            "--addressing",
            "named",
            "--name-suffix",
            "team.localhost",
            "--resource-manager-origin",
            "https://management.team.localhost:0",
            "--authority-origin",
            "https://login.team.localhost:0",
            "--graph-origin",
            "https://graph.team.localhost:0",
        ],
        &[("XDG_STATE_HOME", homes.state.as_os_str())],
    );
    assert_refused(
        &homes,
        &register(second.endpoint("portal")),
        &[
            "has the cloud AzureDouble from an earlier azure-double cloud register, so register \
             changed nothing in it. Run 'azure-double cloud unregister --client azure-cli' first.",
            "Azure PowerShell has the environment AzureDouble from an earlier azure-double cloud \
             register, so register changed nothing in it. Run 'azure-double cloud unregister \
             --client azure-powershell' first.",
        ],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_registered);
    assert_eq!(
        homes.azure_powershell_environments(),
        environments_registered
    );
    assert_eq!(
        fs::read(homes.record()).expect("the record stays"),
        record,
        "the record still describes the first cloud"
    );

    homes.azure_double(&["cloud", "unregister"]);
    homes.azure_double(&register(second.endpoint("portal")));
    let clouds = homes.azure_cli_clouds();
    assert!(clouds.contains("team.localhost\tTrue"), "{clouds}");
    let environments = homes.azure_powershell_environments();
    assert!(
        environments.split(',').any(|name| name == "team.localhost"),
        "{environments}"
    );
}

#[test]
fn unregister_changes_nothing_when_register_added_nothing_or_the_cloud_is_gone() {
    let homes = Homes::new(&directory("cloud-register-nothing-to-remove"));
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    let configuration = homes.azure_cli.display();
    assert_unregister_changes_nothing(
        &homes,
        &[
            &format!(
                "azure-double cloud register added no cloud to the Azure CLI configuration in \
                 {configuration}. Nothing changed."
            ),
            "azure-double cloud register added no environment to Azure PowerShell. Nothing \
             changed.",
        ],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert_eq!(homes.azure_powershell_environments(), environments_before);

    // The person removes what register added with each client's own commands.
    let instance = homes.start();
    homes.azure_double(&register(instance.endpoint("portal")));
    homes.checked("az", &["cloud", "set", "--name", "AzureCloud"], &[]);
    homes.checked("az", &["cloud", "unregister", "--name", "AzureDouble"], &[]);
    homes.pwsh("Remove-AzEnvironment -Name AzureDouble | Out-Null", &[]);
    assert_unregister_changes_nothing(
        &homes,
        &[
            "The Azure CLI has no cloud named AzureDouble. Nothing changed.",
            "Azure PowerShell has no environment named AzureDouble. Nothing changed.",
        ],
    );
    assert!(
        !homes.record().exists(),
        "unregister forgets a cloud that's gone"
    );
}

#[test]
fn unregister_leaves_an_existing_cloud_that_is_no_longer_selected() {
    let homes = Homes::new(&directory("cloud-register-selected-another"));
    let instance = homes.start();
    let mut args = register(instance.endpoint("portal"));
    args.extend(["--client", "azure-cli"]);
    // Without its record, register finds the cloud as one the person added.
    homes.azure_double(&args);
    fs::remove_file(homes.record()).expect("the record is removable");
    homes.checked("az", &["cloud", "set", "--name", "AzureCloud"], &[]);
    let selected = homes.azure_double(&args);
    assert!(
        selected.contains("Selected the cloud AzureDouble in the Azure CLI."),
        "{selected}"
    );

    homes.checked("az", &["cloud", "set", "--name", "AzureChinaCloud"], &[]);
    let clouds_before = homes.azure_cli_clouds();
    assert_unregister_changes_nothing(
        &homes,
        &[
            "The Azure CLI no longer selects the cloud AzureDouble, and register didn't add it, \
             so it stays. Nothing changed.",
        ],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert!(!homes.record().exists(), "unregister forgets the cloud");
}

#[test]
fn a_record_that_cannot_be_read_or_written_stops_each_command_before_it_changes_anything() {
    let homes = Homes::new(&directory("cloud-register-unusable-record"));
    let instance = homes.start();
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    let args = register(instance.endpoint("portal"));
    // A directory at a file's path stops a read or a write even for root, whom a file's mode
    // doesn't stop.
    let temporary = homes.record().with_extension("json.tmp");
    fs::create_dir_all(homes.record()).expect("the directory is created");
    assert_refused(
        &homes,
        &args,
        &[
            "Could not read",
            "so azure-double cloud register changed nothing.",
        ],
    );
    fs::remove_dir(homes.record()).expect("the directory is removable");
    fs::create_dir(&temporary).expect("the directory is created");
    assert_refused(
        &homes,
        &args,
        &[
            "Could not write",
            "so azure-double cloud register changed nothing in the Azure CLI.",
            "so azure-double cloud register changed nothing in Azure PowerShell.",
        ],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert_eq!(homes.azure_powershell_environments(), environments_before);

    fs::remove_dir(&temporary).expect("the directory is removable");
    homes.azure_double(&args);
    let clouds_registered = homes.azure_cli_clouds();
    let environments_registered = homes.azure_powershell_environments();
    fs::create_dir(&temporary).expect("the directory is created");
    assert_refused(
        &homes,
        &["cloud", "unregister"],
        &[
            "Could not write",
            "so azure-double cloud unregister changed nothing in the Azure CLI.",
            "so azure-double cloud unregister changed nothing in Azure PowerShell.",
        ],
    );

    fs::remove_file(homes.record()).expect("the record is removable");
    fs::create_dir(homes.record()).expect("the directory is created");
    assert_refused(
        &homes,
        &["cloud", "unregister"],
        &[
            "Could not read",
            "so azure-double cloud unregister changed nothing.",
        ],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_registered);
    assert_eq!(
        homes.azure_powershell_environments(),
        environments_registered
    );
}

/// Writes a stand-in for `program` in `directory`, which runs the shell script `first`, then the
/// program itself unless `first` exits. `first` can run the program as `"$real"`.
fn stand_in(directory: &Path, program: &str, first: &str) {
    let real = Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .expect("sh runs");
    let real = text(&real.stdout);
    let real = real.trim();
    assert!(!real.is_empty(), "{program} is on PATH");
    executable::write_executable(
        &directory.join(program),
        &format!("#!/bin/sh\nreal='{real}'\n{first}\nexec \"$real\" \"$@\"\n"),
    );
}

/// The test's `PATH` with `directory` first.
fn path_with(directory: &Path) -> String {
    let path = Command::new("sh")
        .args(["-c", "printf %s \"$PATH\""])
        .output()
        .expect("sh runs");
    format!("{}:{}", directory.display(), text(&path.stdout))
}

/// A script for [`stand_in`] that runs `action` when the program's arguments hold `command`. The
/// program itself runs afterward unless `action` exits.
fn when(command: &str, action: &str) -> String {
    format!("case \"$*\" in *'{command}'*) {action} ;; esac")
}

/// What a stand-in does in place of a command that fails.
const FAIL: &str = "echo 'the stand-in failed' >&2; exit 3";

#[test]
fn every_client_register_and_unregister_run_gets_the_telemetry_opt_outs() {
    let homes = Homes::new(&directory("cloud-register-opt-outs"));
    let stand_ins = directory("cloud-register-opt-outs").join("bin");
    fs::create_dir_all(&stand_ins).expect("the stand-in directory is created");
    let log = directory("cloud-register-opt-outs").join("runs.log");
    for program in ["az", "pwsh"] {
        stand_in(
            &stand_ins,
            program,
            &format!(
                "{{ printf 'program={program}\\n'; printf 'arg=%s\\n' \"$@\"; env; \
                 printf -- '---\\n'; }} >> '{}'",
                log.display()
            ),
        );
    }
    let path = path_with(&stand_ins);
    let instance = homes.start();

    for args in [
        register(instance.endpoint("portal")),
        vec!["cloud", "unregister"],
    ] {
        let output = homes.run(BIN, &args, &[("PATH", &path)]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }

    let runs = fs::read_to_string(&log).expect("the stand-ins ran");
    let runs: Vec<&str> = runs
        .split("\n---\n")
        .filter(|run| !run.is_empty())
        .collect();
    for program in ["az", "pwsh"] {
        assert!(
            runs.iter()
                .any(|run| run.starts_with(&format!("program={program}\n"))),
            "Azure Double ran {program}"
        );
    }
    for run in &runs {
        let lines: Vec<&str> = run.lines().collect();
        for (name, value) in OPT_OUTS {
            let setting = format!("{name}={value}");
            assert!(
                lines.contains(&setting.as_str()),
                "{setting} in the environment of\n{}",
                lines[..lines.len().min(4)].join("\n")
            );
        }
        if run.starts_with("program=pwsh\n") {
            assert!(
                run.contains("Update-AzConfig -EnableDataCollection $false -Scope Process"),
                "Azure PowerShell's data collection is off for the process:\n{run}"
            );
        }
    }
}

#[test]
fn the_undo_a_failed_register_prints_leaves_each_client_as_it_was() {
    let homes = Homes::new(&directory("cloud-register-client-fails"));
    let stand_ins = homes.home.join("bin");
    fs::create_dir(&stand_ins).expect("the stand-in directory is created");
    let path = path_with(&stand_ins);
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    let instance = homes.start();
    let add_then_fail = format!("\"$real\" \"$@\" >/dev/null 2>&1; {FAIL}");

    for (command, clouds_left, add, environment_added) in [
        ("cloud register", clouds_before.clone(), FAIL, false),
        // Each client has the cloud, though the Azure CLI doesn't have it selected.
        (
            "cloud set",
            format!("{}\nAzureDouble\tFalse\n", clouds_before.trim_end()),
            add_then_fail.as_str(),
            true,
        ),
    ] {
        stand_in(&stand_ins, "az", &when(command, FAIL));
        stand_in(&stand_ins, "pwsh", &when("Add-AzEnvironment", add));
        assert_refused_on(
            &homes,
            &path,
            &register(instance.endpoint("portal")),
            &[
                &format!("az {command} --name AzureDouble"),
                "failed (exit status: 3):\nthe stand-in failed\nTo remove what register changed, \
                 run 'azure-double cloud unregister --client azure-cli'.",
                "Azure PowerShell failed (exit status: 3):\nthe stand-in failed\nTo remove what \
                 register changed, run 'azure-double cloud unregister --client \
                 azure-powershell'.",
            ],
        );
        assert_eq!(homes.azure_cli_clouds(), clouds_left, "{command}");
        let environments_left = homes.azure_powershell_environments();
        assert_eq!(
            environments_left
                .split(',')
                .any(|name| name == "AzureDouble"),
            environment_added,
            "{command}: {environments_left}"
        );

        for client in ["azure-cli", "azure-powershell"] {
            homes.azure_double(&["cloud", "unregister", "--client", client]);
        }
        assert_eq!(homes.azure_cli_clouds(), clouds_before, "{command}");
        assert_eq!(
            homes.azure_powershell_environments(),
            environments_before,
            "{command}"
        );
        assert!(!homes.record().exists(), "{command}");
    }
}

#[test]
fn unregister_finishes_when_it_runs_again_after_a_client_fails() {
    let homes = Homes::new(&directory("cloud-unregister-client-fails"));
    let stand_ins = homes.home.join("bin");
    fs::create_dir(&stand_ins).expect("the stand-in directory is created");
    let path = path_with(&stand_ins);
    // Not the cloud unregister selects when it knows no earlier one.
    homes.checked("az", &["cloud", "set", "--name", "AzureChinaCloud"], &[]);
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    let instance = homes.start();
    stand_in(&stand_ins, "pwsh", &when("Remove-AzEnvironment", FAIL));

    for (command, failed, cloud_left) in [
        (
            "cloud set",
            "az cloud set --name AzureChinaCloud",
            "AzureDouble\tTrue",
        ),
        (
            "cloud unregister",
            "az cloud unregister --name AzureDouble",
            "AzureDouble\tFalse",
        ),
    ] {
        homes.azure_double(&register(instance.endpoint("portal")));
        let environments_registered = homes.azure_powershell_environments();
        stand_in(&stand_ins, "az", &when(command, FAIL));
        assert_refused_on(
            &homes,
            &path,
            &["cloud", "unregister"],
            &[
                &format!("{failed} failed (exit status: 3):\nthe stand-in failed"),
                "Azure PowerShell failed (exit status: 3):\nthe stand-in failed",
            ],
        );
        assert!(homes.azure_cli_clouds().contains(cloud_left), "{command}");
        assert_eq!(
            homes.azure_powershell_environments(),
            environments_registered,
            "{command}"
        );

        homes.azure_double(&["cloud", "unregister"]);
        assert_eq!(homes.azure_cli_clouds(), clouds_before, "{command}");
        assert_eq!(
            homes.azure_powershell_environments(),
            environments_before,
            "{command}"
        );
        assert!(!homes.record().exists(), "{command}");
    }
}

#[test]
fn azure_cli_clouds_that_cannot_be_read_stop_each_command_before_it_changes_the_azure_cli() {
    let homes = Homes::new(&directory("cloud-register-unreadable-client"));
    let stand_ins = homes.home.join("bin");
    fs::create_dir(&stand_ins).expect("the stand-in directory is created");
    let instance = homes.start();
    let mut args = register(instance.endpoint("portal"));
    args.extend(["--client", "azure-cli"]);

    let clouds_before = homes.azure_cli_clouds();
    assert_unreadable_clouds(&homes, &stand_ins, &args);
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert!(!homes.record().exists(), "register records nothing");

    homes.azure_double(&args);
    let clouds_registered = homes.azure_cli_clouds();
    let record = fs::read(homes.record()).expect("register writes the record");
    assert_unreadable_clouds(
        &homes,
        &stand_ins,
        &["cloud", "unregister", "--client", "azure-cli"],
    );
    assert_eq!(homes.azure_cli_clouds(), clouds_registered);
    assert_eq!(
        fs::read(homes.record()).expect("unregister keeps the record"),
        record
    );
}

/// Runs `azure-double` with `args` when `az cloud list` prints no list, when it fails, and when
/// `az` can't run, and checks that each run fails and says why. `stand_ins` holds the `az` that
/// each run finds.
fn assert_unreadable_clouds(homes: &Homes, stand_ins: &Path, args: &[&str]) {
    for (action, expected) in [
        (
            "echo '{}'; exit 0",
            "az cloud list printed something other than a list:\n{}",
        ),
        (
            FAIL,
            "az cloud list --output json failed (exit status: 3):\nthe stand-in failed",
        ),
    ] {
        stand_in(stand_ins, "az", &when("cloud list", action));
        assert_refused_on(homes, &path_with(stand_ins), args, &[expected]);
    }
    // With only this directory on the path, the one `az` is a file that can't run.
    let az = stand_ins.join("az");
    fs::set_permissions(&az, fs::Permissions::from_mode(0o600)).expect("mode 0600");
    let path = stand_ins.display().to_string();
    assert_refused_on(homes, &path, args, &["Could not run az: "]);
    fs::remove_file(&az).expect("the stand-in is removable");
}

#[test]
fn a_powershell_warning_is_not_read_as_an_environment_name() {
    let homes = Homes::new(&directory("cloud-register-warning"));
    let warned = homes.pwsh(
        &format!("Write-Warning 'A newer version is available.'; {LIST_ENVIRONMENTS}"),
        &[],
    );
    assert!(
        warned.contains("A newer version is available."),
        "PowerShell writes the warning to standard output:\n{warned}"
    );
    assert_eq!(
        environment_names(&warned),
        homes.azure_powershell_environments()
    );
}

#[test]
fn unregister_leaves_a_cloud_and_an_environment_that_were_there_before_register() {
    let homes = Homes::new(&directory("cloud-register-existing"));
    let instance = homes.start();
    let status = instance.call("GET", "/api/status", None, None).json();
    let endpoint = |key: &str| {
        status["cloud"][key]
            .as_str()
            .unwrap_or_else(|| panic!("{key} in {status}"))
            .to_owned()
    };
    let (resource_manager, authority, audience, graph) = (
        endpoint("resourceManager"),
        endpoint("authority"),
        endpoint("resourceManagerAudience"),
        endpoint("graph"),
    );
    // The person registered the same cloud by hand, and uses the public cloud.
    homes.checked(
        "az",
        &[
            "cloud",
            "register",
            "--name",
            "AzureDouble",
            "--endpoint-resource-manager",
            &resource_manager,
            "--endpoint-active-directory",
            &authority,
            "--endpoint-active-directory-resource-id",
            &audience,
            "--endpoint-microsoft-graph-resource-id",
            &graph,
            "--skip-endpoint-discovery",
        ],
        &[],
    );
    homes.checked("az", &["cloud", "set", "--name", "AzureCloud"], &[]);
    homes.pwsh(
        &format!(
            "Add-AzEnvironment -Name AzureDouble -ResourceManagerEndpoint '{resource_manager}' \
             -ActiveDirectoryEndpoint '{authority}/' -ActiveDirectoryServiceEndpointResourceId \
             '{audience}' -MicrosoftGraphUrl '{graph}' -MicrosoftGraphEndpointResourceId \
             '{graph}' | Out-Null"
        ),
        &[],
    );
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();
    assert!(
        clouds_before.contains("AzureDouble\tFalse") && clouds_before.contains("AzureCloud\tTrue"),
        "{clouds_before}"
    );
    assert!(
        environments_before.contains("AzureDouble"),
        "{environments_before}"
    );

    let registered = homes.azure_double(&register(instance.endpoint("portal")));
    let clouds = homes.azure_cli_clouds();
    assert!(
        clouds.contains("AzureDouble\tTrue"),
        "{registered}\n{clouds}"
    );

    let unregistered = homes.azure_double(&["cloud", "unregister"]);
    assert_eq!(
        homes.azure_cli_clouds(),
        clouds_before,
        "the hand-registered cloud stays, and AzureCloud is selected again:\n{unregistered}"
    );
    assert_eq!(
        homes.azure_powershell_environments(),
        environments_before,
        "{unregistered}"
    );
}

/// The commands a message names in single quotes, in order.
fn quoted_commands(message: &str) -> Vec<String> {
    message
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[test]
fn register_names_the_client_commands_that_remove_a_cloud_it_did_not_add() {
    let homes = Homes::new(&directory("cloud-register-other-endpoints"));
    let instance = homes.start();
    // The person registered a cloud with the same name but other endpoints, by hand, and
    // selected it in the Azure CLI, which refuses to unregister the selected cloud.
    homes.checked(
        "az",
        &[
            "cloud",
            "register",
            "--name",
            "AzureDouble",
            "--endpoint-resource-manager",
            "https://localhost:1/",
            "--endpoint-active-directory",
            "https://localhost:2",
            "--endpoint-active-directory-resource-id",
            "https://localhost:1/",
            "--skip-endpoint-discovery",
        ],
        &[],
    );
    homes.checked("az", &["cloud", "set", "--name", "AzureDouble"], &[]);
    homes.pwsh(
        "Add-AzEnvironment -Name AzureDouble -ResourceManagerEndpoint 'https://localhost:1/' \
         -ActiveDirectoryEndpoint 'https://localhost:2/' \
         -ActiveDirectoryServiceEndpointResourceId 'https://localhost:1/' | Out-Null",
        &[],
    );
    let clouds_before = homes.azure_cli_clouds();
    let environments_before = homes.azure_powershell_environments();

    let refused = homes.run(BIN, &register(instance.endpoint("portal")), &[]);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stdout));
    // The exact refusal, one line for each client. A loader that warns about the C library
    // can add a line of its own to standard error, so the test looks for the refusal in it.
    let refusal = "The Azure CLI already has a cloud named AzureDouble with other endpoints, and has \
         it selected, so azure-double cloud register changed nothing in it. To remove that cloud, \
         run 'az cloud set --name AzureCloud', then 'az cloud unregister --name AzureDouble', \
         then run register again.\n\
         Azure PowerShell already has an environment named AzureDouble with other endpoints, so \
         azure-double cloud register changed nothing in it. To remove that environment, run \
         'Remove-AzEnvironment -Name AzureDouble', then run register again.\n";
    let message = text(&refused.stderr);
    assert!(message.contains(refusal), "{message}");
    assert_eq!(homes.azure_cli_clouds(), clouds_before);
    assert_eq!(homes.azure_powershell_environments(), environments_before);
    assert!(
        !homes.record().exists(),
        "a refused register records nothing"
    );

    // The commands, run as printed, clear the way for register.
    for command in quoted_commands(refusal) {
        if command.starts_with("az ") {
            homes.checked("sh", &["-c", &command], &[]);
        } else {
            homes.pwsh(&command, &[]);
        }
    }
    let registered = homes.azure_double(&register(instance.endpoint("portal")));
    let clouds = homes.azure_cli_clouds();
    assert!(
        clouds.contains("AzureDouble\tTrue"),
        "{registered}\n{clouds}"
    );
    assert!(
        homes
            .azure_powershell_environments()
            .split(',')
            .any(|name| name == "AzureDouble"),
        "{registered}"
    );
}

/// The entries `--output json` lists, one for each client.
fn client_entries(document: &str) -> Vec<Value> {
    let document: Value =
        serde_json::from_str(document).unwrap_or_else(|error| panic!("{error}: {document}"));
    let clients = document["clients"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of clients: {document}"))
        .clone();
    assert_eq!(clients.len(), 2, "{document}");
    clients
}

#[test]
fn json_output_gives_each_change_what_it_affects_and_its_undo() {
    let homes = Homes::new(&directory("cloud-register-json"));
    let instance = homes.start();
    let portal = instance.endpoint("portal");
    let mut args = register(portal);
    args.extend(["--output", "json"]);
    for entry in client_entries(&homes.azure_double(&args)) {
        let client = entry["client"].as_str().unwrap_or_default();
        assert_eq!(entry["outcome"], "registered", "{entry}");
        assert!(
            entry["change"]
                .as_str()
                .is_some_and(|change| change.contains("AzureDouble")),
            "{entry}"
        );
        assert!(
            entry["affects"]
                .as_str()
                .is_some_and(|affects| !affects.is_empty()),
            "{entry}"
        );
        assert_eq!(
            entry["undo"],
            format!("azure-double cloud unregister --client {client}"),
            "{entry}"
        );
    }

    let unregistered = homes.azure_double(&["cloud", "unregister", "--output", "json"]);
    for entry in client_entries(&unregistered) {
        let client = entry["client"].as_str().unwrap_or_default();
        assert_eq!(entry["outcome"], "unregistered", "{entry}");
        assert!(
            entry["change"]
                .as_str()
                .is_some_and(|change| change.to_lowercase().contains("remove")),
            "{entry}"
        );
        assert!(
            entry["affects"]
                .as_str()
                .is_some_and(|affects| !affects.is_empty()),
            "{entry}"
        );
        assert_eq!(
            entry["undo"],
            format!("azure-double cloud register --client {client} --portal {portal}"),
            "{entry}"
        );
    }
}

#[test]
fn a_wildcard_key_vault_origin_registers_its_dns_suffix_in_both_clients() {
    let homes = Homes::new(&directory("cloud-register-key-vault"));
    let instance = Instance::start_with(
        BIN,
        &[
            "--key-vault-origin",
            "https://*.vault.azure-double.localhost:0",
        ],
        &[("XDG_STATE_HOME", homes.state.as_os_str())],
    );
    let status = instance.call("GET", "/api/status", None, None).json();
    let suffix = status["cloud"]["keyVaultDnsSuffix"]
        .as_str()
        .unwrap_or_else(|| panic!("a Key Vault DNS suffix: {status}"))
        .to_owned();
    assert!(
        suffix.starts_with("vault.azure-double.localhost:"),
        "{suffix}"
    );
    homes.azure_double(&register(instance.endpoint("portal")));

    let registered = homes.checked(
        "az",
        &[
            "cloud",
            "show",
            "--name",
            "AzureDouble",
            "--query",
            "suffixes.keyvaultDns",
            "--output",
            "tsv",
        ],
        &[],
    );
    assert_eq!(registered.trim(), format!(".{suffix}"));
    let environment = homes.pwsh(
        "$environment = Get-AzEnvironment -Name AzureDouble; \
         \"$($environment.AzureKeyVaultDnsSuffix) \
         $($environment.AzureKeyVaultServiceEndpointResourceId)\"",
        &[],
    );
    assert_eq!(
        environment
            .lines()
            .last()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>(),
        [suffix.clone(), format!("https://{suffix}")],
        "{environment}"
    );
    homes.azure_double(&["cloud", "unregister"]);
}

/// The text of `value`, a string in the settings `cloud settings` prints.
fn setting(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("a string, not {value}"))
}

/// The names and values of a settings object such as `environment`.
fn setting_variables(value: &Value) -> Vec<(String, String)> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("an object, not {value}"))
        .iter()
        .map(|(name, value)| (name.clone(), setting(value).to_owned()))
        .collect()
}

/// Runs the Azure CLI commands the settings print, with the environment they give, checks that
/// the Azure CLI then uses the cloud they register, and returns that environment.
fn register_with_the_printed_azure_cli_settings(
    homes: &Homes,
    settings: &Value,
) -> Vec<(String, String)> {
    let mut variables = setting_variables(&settings["environment"]);
    variables.extend(setting_variables(
        &settings["clients"]["azureCli"]["environment"],
    ));
    for command in settings["clients"]["azureCli"]["commands"]
        .as_array()
        .expect("commands")
    {
        let arguments: Vec<&str> = command
            .as_array()
            .expect("an argument array")
            .iter()
            .map(setting)
            .collect();
        assert_eq!(arguments[0], "az");
        homes.checked("az", &arguments[1..], &borrowed(&variables));
    }
    let name = setting(&settings["cloud"]["name"]);
    assert!(
        homes.azure_cli_clouds().contains(&format!("{name}\tTrue")),
        "the Azure CLI uses the cloud the settings register"
    );
    variables
}

/// The names and values of `variables`, borrowed as [`Homes::run`] takes them.
fn borrowed(variables: &[(String, String)]) -> Vec<(&str, &str)> {
    variables
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

/// Runs the Azure CLI with the settings' environment and commands as the settings give them,
/// then signs in and reads the subscription.
fn the_printed_azure_cli_settings_read_the_subscription(
    homes: &Homes,
    instance: &Instance,
    settings: &Value,
) {
    let variables = register_with_the_printed_azure_cli_settings(homes, settings);
    let variables = borrowed(&variables);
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
        &variables,
    );
    assert_eq!(signed_in.trim(), SUBSCRIPTION);
    let resource_manager = setting(&settings["cloud"]["resourceManager"]);
    assert_eq!(resource_manager, instance.endpoint("resourceManager"));
    let read = homes.checked(
        "az",
        &[
            "rest",
            "--method",
            "get",
            "--url",
            &format!("{resource_manager}subscriptions/{SUBSCRIPTION}?api-version=2022-12-01"),
            "--query",
            "subscriptionId",
            "--output",
            "tsv",
        ],
        &variables,
    );
    assert_eq!(read.trim(), SUBSCRIPTION);
}

#[test]
fn the_printed_settings_alone_configure_each_client_to_read_the_subscription() {
    let homes = Homes::new(&directory("cloud-settings-clients"));
    let instance = start(&homes);
    let settings: Value = serde_json::from_str(&homes.azure_double(&[
        "cloud",
        "settings",
        "--portal",
        instance.endpoint("portal"),
        "--output",
        "json",
    ]))
    .expect("the settings are JSON");

    // Root trust for one shell: the command the settings name, run as they give it.
    let trust: Vec<&str> = settings["rootTrust"]["command"]
        .as_array()
        .expect("an argument array")
        .iter()
        .map(setting)
        .collect();
    assert_eq!(trust[0], "azure-double");
    let exports = homes.azure_double(&trust[1..]);
    let directories = exported(&exports, "SSL_CERT_DIR");

    the_printed_azure_cli_settings_read_the_subscription(&homes, &instance, &settings);

    // Azure PowerShell: the environment it adds, the settings' sign-in line with the test's own
    // service principal and no other switch, and the subscription list the settings print.
    let commands: Vec<&str> = settings["clients"]["azurePowerShell"]["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(setting)
        .collect();
    let read = homes.pwsh(
        &format!(
            "{add} | Out-Null; $credential = [pscredential]::new('{CLIENT}', \
             (ConvertTo-SecureString '{SECRET}' -AsPlainText -Force)); {connect} \
             -ServicePrincipal -Credential $credential -Tenant '{TENANT}' | Out-Null; \
             \"subscriptions: $(({list}).Id -join ',')\"",
            add = commands[0],
            connect = commands[1],
            list = commands[2],
        ),
        &[("SSL_CERT_DIR", directories.as_str())],
    );
    assert_eq!(
        read.lines().last().unwrap_or_default(),
        format!("subscriptions: {SUBSCRIPTION}"),
        "{read}"
    );
}

/// The suffix `--addressing named` serves every name under when `--name-suffix` names no other.
const NAMED_SUFFIX: &str = "azure-double.localhost";
/// Microsoft Graph's application ID.
const GRAPH_APP: &str = "00000003-0000-0000-c000-000000000000";
const GRAPH_SP: &str = "55555555-5555-4555-8555-555555555555";
/// Microsoft Graph's `User.Read.All` application role.
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
const USER: &str = "44444444-4444-4444-8444-444444444444";
const MEMBER: &str = "member@contoso.example";

/// Starts Azure Double under `--addressing named` with every default but the portal's port: the
/// suffix, the sign-in authority and the ports of Resource Manager, the authority, Microsoft Graph
/// and Key Vault. Returns the process, which stops when dropped, and the portal.
fn start_named(homes: &Homes) -> (Child, String) {
    let mut child = Child::spawn(
        unseeded::command(BIN)
            .args(["start", "--addressing", "named"])
            .args(["--portal-port", "0", "--output", "json"])
            .env("XDG_STATE_HOME", &homes.state),
    );
    let ready = child.ready();
    let portal = setting(&ready["endpoints"]["portal"]).to_owned();
    (child, portal)
}

/// Imports, through `portal`, a tenant whose client signs in with a secret, sees one
/// subscription, and holds Microsoft Graph's `User.Read.All` role to list the tenant's one user.
/// Resource Manager's and Microsoft Graph's service principals are named for the resources
/// `cloud`, the settings' cloud, publishes, with and without the final `/`.
fn import_the_named_tenant(homes: &Homes, portal: &str, cloud: &Value) {
    let audience = setting(&cloud["resourceManagerAudience"]);
    let graph = setting(&cloud["graph"]);
    let tenant = json!({
        "organization": {"id": TENANT, "displayName": "Contoso",
            "verifiedDomains": [{"name": "contoso.example"}]},
        "users": [{"id": USER, "accountEnabled": true, "userType": "Member",
            "displayName": "Synthetic Member", "userPrincipalName": MEMBER}],
        "applications": [{"id": CLIENT, "appId": CLIENT,
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": SECRET, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": CLIENT_SP, "appId": CLIENT},
            {"id": ARM_SP, "appId": ARM_APP, "servicePrincipalNames":
                [ARM_APP, audience, audience.trim_end_matches('/')]},
            {"id": GRAPH_SP, "appId": GRAPH_APP, "servicePrincipalNames":
                [GRAPH_APP, graph, graph.trim_end_matches('/')],
                "appRoles": [{"id": USER_READ_ALL, "value": "User.Read.All", "isEnabled": true,
                    "allowedMemberTypes": ["Application"]}]}],
        "appRoleAssignments": [{"id": "graph-reader", "principalId": CLIENT_SP,
            "resourceId": GRAPH_SP, "appRoleId": USER_READ_ALL}],
        "subscriptions": [{"subscriptionId": SUBSCRIPTION, "displayName": "First"}]
    });
    homes.azure_double(&[
        "tenant",
        "import",
        "--document",
        &tenant.to_string(),
        "--portal",
        portal,
    ]);
}

/// The host and port `url` names, such as `login.azure-double.localhost:7402`, or `url` itself
/// when it names no scheme.
fn authority_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// Whether the host of `authority`, a host with or without a port, is a name under
/// [`NAMED_SUFFIX`].
fn under_the_suffix(authority: &str) -> bool {
    let host = authority.split(':').next().unwrap_or_default();
    host.strip_suffix(NAMED_SUFFIX)
        .is_some_and(|label| label.ends_with('.'))
}

/// Fails the test, naming the gap, unless each of `hosts`, written `name:port`, resolves to
/// 127.0.0.1, where `--addressing named` listens, and to no address off the loopback interface.
fn assert_resolves_to_loopback(hosts: &BTreeSet<String>) {
    for host in hosts {
        let addresses: Vec<SocketAddr> = host
            .to_socket_addrs()
            .map(Iterator::collect)
            .unwrap_or_default();
        assert!(
            addresses
                .iter()
                .any(|address| address.ip() == Ipv4Addr::LOCALHOST)
                && addresses.iter().all(|address| address.ip().is_loopback()),
            "{host} resolves to {addresses:?}: this test needs each name `azure-double status` \
             checks under --addressing named to resolve to 127.0.0.1"
        );
    }
}

/// The value each option of the printed `az cloud register` command gives, by option, with an
/// empty value for a switch.
fn printed_registration(settings: &Value) -> BTreeMap<String, String> {
    let register: Vec<&str> = settings["clients"]["azureCli"]["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .map(|command| {
            command
                .as_array()
                .expect("an argument array")
                .iter()
                .map(setting)
                .collect::<Vec<_>>()
        })
        .find(|arguments| arguments.get(1..3) == Some(&["cloud", "register"][..]))
        .expect("a register command");
    let mut options = BTreeMap::new();
    let mut arguments = register[3..].iter().peekable();
    while let Some(option) = arguments.next() {
        let value = arguments.next_if(|value| !value.starts_with("--"));
        options.insert(
            (*option).to_owned(),
            value.copied().unwrap_or_default().to_owned(),
        );
    }
    options
}

/// Runs the Azure CLI with `--debug` and returns its standard output and its debug log, failing
/// the test when it fails.
fn debugged(homes: &Homes, args: &[&str], variables: &[(&str, &str)]) -> (String, String) {
    let mut args = args.to_vec();
    args.push("--debug");
    let output = homes.run("az", &args, variables);
    let log = text(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "az {args:?}:\n{}{log}",
        text(&output.stdout)
    );
    (text(&output.stdout), log)
}

/// The `name:port` of each connection a debug log shows the Azure CLI opening, as urllib3 logs
/// it: `Starting new HTTPS connection (1): login.azure-double.localhost:7402`.
fn connections(log: &str) -> BTreeSet<String> {
    log.lines()
        .filter_map(|line| {
            let (_, rest) = line.split_once("Starting new HTTP")?;
            let (_, address) = rest.split_once("): ")?;
            Some(address.split_whitespace().next()?.to_owned())
        })
        .collect()
}

/// The claims of each access token in the Azure CLI's token cache, which is a plain file on
/// Linux, with the authority host the cache keeps it under.
fn cached_access_tokens(homes: &Homes) -> Vec<(String, Value)> {
    let path = homes.azure_cli.join("msal_token_cache.json");
    let cache =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let cache: Value = serde_json::from_str(&cache).expect("the token cache is JSON");
    cache["AccessToken"]
        .as_object()
        .unwrap_or_else(|| panic!("access tokens: {cache}"))
        .values()
        .map(|entry| {
            let token = setting(&entry["secret"]);
            let payload = token.split('.').nth(1).expect("a JSON Web Token");
            let claims = URL_SAFE_NO_PAD.decode(payload).expect("base64url claims");
            let claims: Value = serde_json::from_slice(&claims).expect("JSON claims");
            (setting(&entry["environment"]).to_owned(), claims)
        })
        .collect()
}

/// Checks that every token the Azure CLI holds is for one of `audiences` and names no host
/// outside [`NAMED_SUFFIX`], in its issuer or any other claim, and that the cache keeps each
/// under an authority host inside it.
fn assert_tokens_name_only_the_suffix(homes: &Homes, audiences: &BTreeSet<&str>) {
    let tokens = cached_access_tokens(homes);
    let held: BTreeSet<&str> = tokens
        .iter()
        .map(|(_, claims)| setting(&claims["aud"]))
        .collect();
    assert_eq!(
        &held, audiences,
        "the audiences of the tokens the Azure CLI holds"
    );
    for (environment, claims) in &tokens {
        assert!(under_the_suffix(environment), "{environment}");
        assert!(claims["iss"].is_string(), "{claims}");
        for (claim, value) in claims.as_object().expect("a claims object") {
            if let Some(url) = value.as_str().filter(|value| value.contains("://")) {
                assert!(under_the_suffix(authority_of(url)), "{claim}: {url}");
            }
        }
    }
}

/// The cloud named `name` as `az cloud show` prints it.
fn azure_cli_cloud(homes: &Homes, name: &str) -> Value {
    let shown = homes.checked(
        "az",
        &["cloud", "show", "--name", name, "--output", "json"],
        &[],
    );
    serde_json::from_str(&shown).expect("the cloud is JSON")
}

/// Checks that every endpoint and suffix `cloud`, as `az cloud show` prints it, sets is a URL or
/// name under [`NAMED_SUFFIX`].
fn assert_cloud_names_only_the_suffix(cloud: &Value) {
    for group in ["endpoints", "suffixes"] {
        let fields = cloud[group]
            .as_object()
            .unwrap_or_else(|| panic!("{group}: {cloud}"));
        for (field, value) in fields {
            if let Some(value) = value.as_str() {
                let authority = authority_of(value.trim_start_matches('.'));
                assert!(under_the_suffix(authority), "{group}.{field}: {value}");
            }
        }
    }
}

/// Registers the cloud again, in a configuration of its own, through the Azure CLI's endpoint
/// discovery from Resource Manager's origin alone, checks that it reaches only Resource Manager
/// and registers each endpoint and suffix the printed command gives, and returns that
/// configuration with the cloud selected. Discovery keeps Resource Manager's endpoint as the
/// command line gives it: an origin without the final `/`, which the request path that discovery
/// appends to it would otherwise double. The metadata gives the authority as its origin with the
/// final `/`, and the printed command gives it without; the Azure CLI drops that `/` before it
/// signs in
/// ([`_get_authority_url`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L416-L433)),
/// so the authorities are compared without it.
fn discovery_registers_what_the_settings_print(
    homes: &Homes,
    settings: &Value,
    variables: &[(&str, &str)],
) -> Homes {
    let name = setting(&settings["cloud"]["name"]);
    let resource_manager = setting(&settings["cloud"]["resourceManager"]).trim_end_matches('/');
    let discovering = Homes::new(&directory("cloud-register-named-discovery"));
    let (_, log) = debugged(
        &discovering,
        &[
            "cloud",
            "register",
            "--name",
            name,
            "--endpoint-resource-manager",
            resource_manager,
        ],
        variables,
    );
    assert_eq!(
        connections(&log),
        BTreeSet::from([authority_of(resource_manager).to_owned()]),
        "discovery reaches Resource Manager alone"
    );
    let discovered = azure_cli_cloud(&discovering, name);
    let printed = azure_cli_cloud(homes, name);
    assert_cloud_names_only_the_suffix(&discovered);
    assert_cloud_names_only_the_suffix(&printed);
    for (group, field) in [
        ("endpoints", "activeDirectoryResourceId"),
        ("endpoints", "microsoftGraphResourceId"),
        ("suffixes", "keyvaultDns"),
    ] {
        assert!(
            printed[group][field].is_string(),
            "{group}.{field}: {printed}"
        );
        assert_eq!(
            discovered[group][field], printed[group][field],
            "{group}.{field}"
        );
    }
    assert_eq!(
        setting(&discovered["endpoints"]["activeDirectory"]).trim_end_matches('/'),
        setting(&printed["endpoints"]["activeDirectory"]).trim_end_matches('/'),
        "endpoints.activeDirectory"
    );
    assert_eq!(
        setting(&discovered["endpoints"]["resourceManager"]),
        setting(&printed["endpoints"]["resourceManager"]).trim_end_matches('/'),
    );
    discovering.checked("az", &["cloud", "set", "--name", name], variables);
    discovering
}

/// Signs the Azure CLI in as the tenant's client and lists the tenant's users through Microsoft
/// Graph, checking what each prints, and returns the `name:port` of each connection it opened.
fn sign_in_and_list_the_users(homes: &Homes, variables: &[(&str, &str)]) -> BTreeSet<String> {
    let (signed_in, signing_in) = debugged(
        homes,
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
        variables,
    );
    assert_eq!(signed_in.trim(), SUBSCRIPTION);
    let (users, listing) = debugged(
        homes,
        &[
            "ad",
            "user",
            "list",
            "--query",
            "[].userPrincipalName",
            "--output",
            "tsv",
        ],
        variables,
    );
    assert_eq!(users.trim(), MEMBER);
    let mut reached = connections(&signing_in);
    reached.extend(connections(&listing));
    reached
}

#[test]
fn under_the_named_addressing_the_azure_cli_meets_no_public_host_or_audience() {
    let homes = Homes::new(&directory("cloud-register-named"));
    let (_server, portal) = start_named(&homes);
    let settings: Value = serde_json::from_str(
        &homes.azure_double(&["cloud", "settings", "--portal", &portal, "--output", "json"]),
    )
    .expect("the settings are JSON");
    let cloud = &settings["cloud"];
    assert_eq!(cloud["name"], NAMED_SUFFIX);
    let hosts = BTreeSet::from(
        ["resourceManager", "authority", "graph"]
            .map(|key| authority_of(setting(&cloud[key])).to_owned()),
    );
    assert_resolves_to_loopback(&hosts);
    import_the_named_tenant(&homes, &portal, cloud);

    // The settings alone: root trust for one shell, then the printed `az` commands.
    let trust: Vec<&str> = settings["rootTrust"]["command"]
        .as_array()
        .expect("an argument array")
        .iter()
        .map(setting)
        .collect();
    homes.azure_double(&trust[1..]);
    let variables = register_with_the_printed_azure_cli_settings(&homes, &settings);
    let variables = borrowed(&variables);
    let printed = printed_registration(&settings);
    for (option, value) in &printed {
        if value.contains("://") {
            assert!(under_the_suffix(authority_of(value)), "{option} {value}");
        }
    }
    assert_eq!(
        printed["--suffix-keyvault-dns"],
        format!(".vault.{NAMED_SUFFIX}:7404")
    );

    let reached = sign_in_and_list_the_users(&homes, &variables);
    assert_eq!(reached, hosts, "the hosts the Azure CLI connects to");
    let audiences = BTreeSet::from([
        setting(&cloud["resourceManagerAudience"]),
        setting(&cloud["graph"]),
    ]);
    assert_tokens_name_only_the_suffix(&homes, &audiences);

    let discovering = discovery_registers_what_the_settings_print(&homes, &settings, &variables);
    let reached = sign_in_and_list_the_users(&discovering, &variables);
    assert_eq!(
        reached, hosts,
        "the hosts the Azure CLI connects to in the discovered cloud"
    );
    assert_tokens_name_only_the_suffix(&discovering, &audiences);
}
