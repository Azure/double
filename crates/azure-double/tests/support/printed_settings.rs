//! What the tests that run a released SDK's client from `azure-double cloud settings --output
//! json` share: an instance on free ports under the default addressing, whose tenant has one
//! application with a secret and one subscription it can see; the settings the command prints
//! for it; and a POSIX shell that runs the client after the printed root trust line, with
//! the printed environment, the client's own printed environment, and the application's own
//! service principal in its environment. Each client test needs a machine with no network
//! interface but loopback, so that its credential's request to Microsoft's public cloud about the
//! authority fails.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

use super::instance::Instance;

pub const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_SP: &str = "77777777-7777-4777-8777-777777777777";
const ARM_SP: &str = "88888888-8888-4888-8888-888888888888";
/// Azure Resource Manager's application ID.
const ARM_APP: &str = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const SUBSCRIPTION: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const SECRET: &str = "cloud-settings-client-secret";

/// Where an Azure Identity credential asks about an authority it doesn't know.
pub const DISCOVERY_HOST: &str = "login.microsoftonline.com";

/// Variables a developer's shell may set that would choose another credential or authority, or
/// change which certificates the client trusts or whether it checks them.
const CREDENTIAL_VARIABLES: [&str; 15] = [
    "AZURE_CLIENT_CERTIFICATE_PATH",
    "AZURE_CLIENT_CERTIFICATE_PASSWORD",
    "AZURE_USERNAME",
    "AZURE_PASSWORD",
    "AZURE_FEDERATED_TOKEN_FILE",
    "AZURE_TOKEN_CREDENTIALS",
    "AZURE_REGIONAL_AUTHORITY_NAME",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
    "NODE_USE_SYSTEM_CA",
    "NODE_OPTIONS",
    "NODE_TLS_REJECT_UNAUTHORIZED",
];

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Fails unless the machine's only network interface is loopback.
pub fn assert_no_network() {
    let interfaces: Vec<String> = fs::read_dir("/sys/class/net")
        .expect("the network interfaces are listed")
        .map(|entry| {
            entry
                .expect("a network interface")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| name != "lo")
        .collect();
    assert_eq!(
        interfaces,
        Vec::<String>::new(),
        "run this test with no network, such as in a container started with --network none: \
         with a network, Microsoft's public cloud answers that it doesn't know the authority"
    );
}

/// A fresh state directory, mode 0700, and client directory under the test target's directory
/// `name`.
pub fn directories(name: &str) -> (PathBuf, PathBuf) {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if directory.exists() {
        fs::remove_dir_all(&directory).expect("the old test directory is removable");
    }
    let state = directory.join("state");
    let client = directory.join("client");
    fs::create_dir_all(&state).expect("the state directory is created");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).expect("mode 0700");
    fs::create_dir_all(&client).expect("the client directory is created");
    (state, client)
}

/// Starts `bin` on free ports under the default addressing, with a tenant whose application has a
/// secret and one subscription it can see.
pub fn start(bin: &'static str, state: &Path) -> Instance {
    let instance = Instance::start_with(
        bin,
        &[
            "--resource-manager-origin",
            "https://localhost:0",
            "--authority-origin",
            "https://localhost:0",
            "--graph-origin",
            "https://localhost:0",
        ],
        &[("XDG_STATE_HOME", state.as_os_str())],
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

/// The settings `cloud settings --output json` prints for the instance whose portal is at
/// `portal`.
pub fn settings(bin: &str, portal: &str, state: &Path) -> Value {
    let output = Command::new(bin)
        .args(["cloud", "settings", "--portal", portal, "--output", "json"])
        .env("XDG_STATE_HOME", state)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double runs");
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", text(&output.stdout)))
}

/// Runs `commands` in `sh` in `client`, after the printed root trust line, with `bin`'s directory
/// on `PATH`. The environment holds the printed variables, the variables the entry for `sdk`
/// prints, and the application's own service principal.
pub fn run(
    bin: &str,
    client: &Path,
    state: &Path,
    settings: &Value,
    sdk: &str,
    commands: &str,
) -> Output {
    let shell = settings["rootTrust"]["shell"]
        .as_str()
        .expect("the root trust line");
    let bin_directory = Path::new(bin).parent().expect("the executable's directory");
    let script = format!("PATH=\"$BIN_DIRECTORY:$PATH\"\n{shell}\n{commands}\n");
    let mut command = Command::new("sh");
    command
        .args(["-c", &script])
        .current_dir(client)
        .env("BIN_DIRECTORY", bin_directory)
        .env("XDG_STATE_HOME", state)
        .env("AZURE_TENANT_ID", TENANT)
        .env("AZURE_CLIENT_ID", CLIENT)
        .env("AZURE_CLIENT_SECRET", SECRET)
        .stdin(Stdio::null());
    for name in CREDENTIAL_VARIABLES {
        command.env_remove(name);
    }
    let printed = settings["environment"]
        .as_object()
        .expect("the printed environment");
    let own = settings["clients"][sdk]["environment"].as_object();
    for (name, value) in printed.iter().chain(own.into_iter().flatten()) {
        command.env(name, value.as_str().expect("a variable's value"));
    }
    command
        .output()
        .unwrap_or_else(|error| panic!("could not start sh: {error}"))
}

/// The lines of a client's standard output that name a subscription or the hosts it reached.
pub fn printed_lines(stdout: &str) -> Vec<&str> {
    stdout
        .lines()
        .filter(|line| line.starts_with("subscription: ") || line.starts_with("hosts: "))
        .collect()
}
