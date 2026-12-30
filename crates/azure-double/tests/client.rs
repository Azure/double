//! Exercises private-profile setup and real Azure CLI requests through the public command.

use crate::support::child;
use crate::support::instance;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use child::Child;
use instance::Instance;

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

struct Scenario(PathBuf);

impl Scenario {
    fn new(test: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("client-{}-{test}", std::process::id()));
        let mut child = Child::spawn(Command::new(BIN).args(["init", "--directory"]).arg(&path));
        let (status, _, error) = child.exit_within(Duration::from_secs(10));
        assert!(status.success(), "{error}");
        Self(path)
    }

    fn command(&self, portal: &str, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command
            .args(["client", "run", "azure-cli", "--directory"])
            .arg(&self.0)
            .args(["--portal", portal, "--accept-local-authority"])
            .args(args);
        command
    }

    fn run(&self, portal: &str, args: &[&str]) -> (std::process::ExitStatus, String, String) {
        Child::spawn(&mut self.command(portal, args)).exit_within(Duration::from_secs(10))
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("only this test's scenario is removed");
    }
}

fn start(scenario: &Scenario, state: &Path, origins: &[String; 3]) -> Instance {
    Instance::start_with(
        BIN,
        &[
            "--seed",
            scenario
                .0
                .join("tenant.json")
                .to_str()
                .expect("the test path is UTF-8"),
            "--resource-manager-origin",
            &origins[0],
            "--authority-origin",
            &origins[1],
            "--graph-origin",
            &origins[2],
        ],
        &[("XDG_STATE_HOME", state.as_os_str())],
    )
}

/// Runs a scenario that is refused before any client starts. No client is on its `PATH`.
fn refused(
    scenario: &Scenario,
    instance: &Instance,
    state: &Path,
    options: &[&str],
) -> (std::process::ExitStatus, String, String) {
    let args = [options, &["--", "account", "list"]].concat();
    Child::spawn(
        scenario
            .command(instance.endpoint("portal"), &args)
            .env("XDG_STATE_HOME", state)
            .env("PATH", scenario.0.join("no-clients")),
    )
    .exit_within(Duration::from_secs(10))
}

/// Runs `azure-double client` with `args`, which it answers without a scenario.
fn client(args: &[&str]) -> (std::process::ExitStatus, String, String) {
    Child::spawn(Command::new(BIN).arg("client").args(args)).exit_within(Duration::from_secs(10))
}

#[test]
fn requires_explicit_authority_acknowledgment_and_client_arguments() {
    let required = "Required --accept-local-authority and '-- <az arguments>' \"\"";
    for (args, problem) in [
        (&["run", "azure-cli", "--", "account", "list"][..], required),
        (&["run", "azure-cli", "--accept-local-authority"], required),
        (&["run", "unknown"], "Expected 'run azure-cli' \"run\""),
        (
            &["run", "azure-cli", "--directory"],
            "Missing option value \"--directory\"",
        ),
        (
            &["run", "azure-cli", "--portal", "--accept-local-authority"],
            "Missing option value \"--portal\"",
        ),
        (
            &["run", "azure-cli", "--unexpected"],
            "Unknown or repeated option \"--unexpected\"",
        ),
        (
            &[
                "run",
                "azure-cli",
                "--accept-local-authority",
                "--accept-local-authority",
            ],
            "Unknown or repeated option \"--accept-local-authority\"",
        ),
        (
            &["run", "azure-cli", "--help", "account"],
            "Unexpected argument \"account\"",
        ),
    ] {
        let (status, output, error) = client(args);
        assert_eq!(status.code(), Some(2), "{error}");
        assert_eq!(output, "", "{args:?}");
        assert_eq!(
            error,
            format!("{problem}. Run 'azure-double client --help' for usage.\n")
        );
    }
}

#[test]
fn help_describes_the_checks_it_turns_off_before_or_after_the_client_is_named() {
    let (status, help, error) = client(&["--help"]);
    assert!(status.success(), "{error}");
    assert!(help.contains("authority validation") && help.contains("Certificate verification"));
    for args in [
        &["run", "azure-cli", "--help"][..],
        &["run", "azure-cli", "--accept-local-authority", "--help"],
    ] {
        let (status, output, error) = client(args);
        assert!(status.success(), "{args:?}: {error}");
        assert_eq!((output, error), (help.clone(), String::new()), "{args:?}");
    }
}

/// On Unix an argument can hold bytes that aren't UTF-8, which no portal URL does.
#[cfg(unix)]
#[test]
fn a_portal_that_isnt_text_is_a_usage_error() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let (status, output, error) = Child::spawn(
        Command::new(BIN)
            .args(["client", "run", "azure-cli", "--accept-local-authority"])
            .arg("--portal")
            .arg(OsStr::from_bytes(b"http://127.0.0.1:7400/\xFF"))
            .args(["--", "account", "list"]),
    )
    .exit_within(Duration::from_secs(10));
    assert_eq!(status.code(), Some(2), "{error}");
    assert_eq!(output, "");
    assert_eq!(
        error,
        "Portal must be text \"--portal\". Run 'azure-double client --help' for usage.\n"
    );
}

#[test]
fn missing_scenario_reports_supported_initialization_without_creating_it() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("client-{}-missing", std::process::id()));
    assert!(!path.exists());
    let (status, output, error) = Child::spawn(
        Command::new(BIN)
            .args(["client", "run", "azure-cli", "--directory"])
            .arg(&path)
            .args(["--accept-local-authority", "--", "account", "list"]),
    )
    .exit_within(Duration::from_secs(10));
    assert_eq!(status.code(), Some(1), "{error}");
    assert_eq!(output, "");
    assert!(
        error.contains("azure-double init --directory <directory>"),
        "{error}"
    );
    assert!(!error.contains("--scenario"), "{error}");
    assert!(!path.exists());
}

#[test]
fn refuses_invalid_or_ambiguous_seed_without_echoing_its_secret() {
    let scenario = Scenario::new("invalid-seed");
    let seed = scenario.0.join("tenant.json");
    let original: Value = serde_json::from_slice(&fs::read(&seed).unwrap()).unwrap();
    fs::write(&seed, br#"{"private":"do-not-echo-this-secret""#).unwrap();
    let (status, output, error) = scenario.run("http://127.0.0.1:9/", &["--", "account", "list"]);
    assert!(!status.success() && output.is_empty(), "{error}");
    assert!(
        error.contains("tenant.json") && !error.contains("do-not-echo-this-secret"),
        "{error}"
    );
    let mut multiple = original.clone();
    let mut app = multiple["applications"][0].clone();
    app["id"] = "44444444-4444-4444-8444-444444444444".into();
    app["appId"] = "99999999-1111-4111-8111-999999999999".into();
    multiple["applications"].as_array_mut().unwrap().push(app);
    fs::write(&seed, serde_json::to_vec(&multiple).unwrap()).unwrap();
    let (status, _, error) = scenario.run("http://127.0.0.1:9/", &["--", "account", "list"]);
    assert!(
        !status.success() && error.contains("exactly one application"),
        "{error}"
    );
    fs::write(&seed, serde_json::to_vec(&original).unwrap()).unwrap();
    let (status, _, error) = scenario.run("http://127.0.0.1:9/", &["--", "account", "list"]);
    assert!(
        !status.success() && error.contains("No Azure Double instance"),
        "{error}"
    );
    assert!(!scenario.0.join("azure-cli").exists());
    let (status, _, error) =
        scenario.run("http://127.0.0.1:9/\n\u{1b}", &["--", "account", "list"]);
    assert!(
        !status.success() && !error.contains('\u{1b}') && error.contains("\\u{1b}"),
        "{error:?}"
    );
}

#[test]
fn refuses_a_plain_http_cloud_before_creating_a_profile() {
    let scenario = Scenario::new("http");
    let instance = Instance::start(BIN, &[]);
    let (status, output, error) =
        scenario.run(instance.endpoint("portal"), &["--", "account", "list"]);
    assert!(!status.success() && output.is_empty(), "{error}");
    assert!(error.contains("local HTTPS origins"), "{error}");
    assert!(!scenario.0.join("azure-cli").exists());
}

#[test]
fn refuses_a_seed_it_cannot_sign_in_with_without_echoing_its_secret() {
    const SECRET: &str = "do-not-echo-this-secret";
    let scenario = Scenario::new("unusable-seed");
    let seed = scenario.0.join("tenant.json");
    let original: Value = serde_json::from_slice(&fs::read(&seed).unwrap()).unwrap();
    let credential = &original["applications"][0]["passwordCredentials"][0];
    let with = |field: &str, value: Value| {
        let mut credential = credential.clone();
        credential["secretText"] = SECRET.into();
        credential[field] = value;
        credential
    };
    let secret = with("secretText", SECRET.into());
    let second = with("keyId", "99999999-2222-4222-8222-999999999999".into());
    let one_credential = "The application must contain exactly one password credential.";
    let usable_text =
        "The password credential needs nonempty secretText without control characters.";
    for (credentials, problem) in [
        (
            vec![with("keyId", "not-a-guid".into())],
            "Invalid tenant.json; run 'azure-double directory check' for details.",
        ),
        (vec![], one_credential),
        (vec![secret, second], one_credential),
        (
            vec![with("secretText", format!("{SECRET}\n").into())],
            usable_text,
        ),
    ] {
        let mut document = original.clone();
        document["applications"][0]["passwordCredentials"] = credentials.into();
        fs::write(&seed, serde_json::to_vec(&document).unwrap()).unwrap();
        let (status, output, error) =
            scenario.run("http://127.0.0.1:9/", &["--", "account", "list"]);
        assert_eq!(status.code(), Some(1), "{problem}: {error}");
        assert_eq!(output, "", "{problem}");
        assert_eq!(error.trim_end(), problem);
    }
    assert!(!scenario.0.join("azure-cli").exists());
}

#[test]
fn refuses_an_unusable_root_certificate_before_creating_a_profile() {
    let scenario = Scenario::new("certificate");
    let state = scenario.0.join("state");
    let instance = start(
        &scenario,
        &state,
        &[
            "https://localhost:0",
            "https://127.0.0.1:0",
            "https://127.0.0.1:0",
        ]
        .map(str::to_owned),
    );
    let missing = scenario.0.join("missing.pem");
    let key = scenario.0.join("key.pem");
    fs::write(&key, b"-----BEGIN PRIVATE KEY-----\n").unwrap();
    let text = scenario.0.join("text.pem");
    fs::write(&text, b"not a certificate").unwrap();
    for (file, problem) in [
        (&missing, "The public root certificate can't be read."),
        (
            &key,
            "Invalid public root certificate: it holds a private key",
        ),
        (
            &text,
            "Invalid public root certificate: it isn't exactly one PEM or DER certificate",
        ),
    ] {
        let file = file.to_str().expect("the test path is UTF-8");
        let (status, output, error) =
            refused(&scenario, &instance, &state, &["--certificate", file]);
        assert_eq!(status.code(), Some(1), "{file}: {error}");
        assert_eq!(output, "", "{file}");
        assert_eq!(error.trim_end(), problem, "{file}");
    }
    let (status, output, error) = refused(&scenario, &instance, &scenario.0.join("no-root"), &[]);
    assert_eq!(status.code(), Some(1), "{error}");
    assert_eq!(output, "");
    assert_eq!(
        error.trim_end(),
        "No existing installation root. Start Azure Double with HTTPS origins, or pass \
         --certificate with its exported public root."
    );
    assert!(!scenario.0.join("azure-cli").exists());
}

#[cfg(feature = "engine")]
mod engine {
    use tokio_rustls::rustls::pki_types::CertificateDer;
    use tokio_rustls::rustls::pki_types::pem::PemObject as _;

    use super::*;
    use crate::support::ports::free_port_outside_the_ephemeral_range;

    /// Lanes 0 and 1 belong to the seed tests, so each origin here takes its own lane after them.
    fn origin(lane: u16) -> String {
        format!(
            "https://localhost:{}",
            free_port_outside_the_ephemeral_range(lane)
        )
    }

    fn run(
        scenario: &Scenario,
        instance: &Instance,
        state: &Path,
        args: &[&str],
    ) -> (std::process::ExitStatus, String, String) {
        Child::spawn(
            scenario
                .command(instance.endpoint("portal"), args)
                .env("XDG_STATE_HOME", state)
                .env("AZURE_CONFIG_DIR", scenario.0.join("real-profile"))
                .env("AZURE_EXTENSION_DIR", scenario.0.join("real-extensions"))
                .env("REQUESTS_CA_BUNDLE", scenario.0.join("wrong-ca.pem"))
                .env("AZURE_CLI_DISABLE_CONNECTION_VERIFICATION", "1"),
        )
        .exit_within(Duration::from_secs(120))
    }

    fn exported(state: &Path) -> String {
        let (status, output, error) = Child::spawn(
            Command::new(BIN)
                .args(["certificate", "export"])
                .env("XDG_STATE_HOME", state),
        )
        .exit_within(Duration::from_secs(10));
        assert!(status.success(), "{error}");
        output
    }

    fn accounts(scenario: &Scenario, instance: &Instance, state: &Path, extra: &[&str]) {
        let args = [extra, &["--", "account", "list", "--output", "json"]].concat();
        let (status, output, error) = run(scenario, instance, state, &args);
        assert!(status.success(), "{error}");
        let accounts: Value = serde_json::from_str(&output).expect("the client returned JSON");
        assert_eq!(
            accounts.as_array().expect("an account list").len(),
            1,
            "{accounts}"
        );
        assert_eq!(accounts[0]["name"], "Contoso Test");
        assert_eq!(accounts[0]["id"], "aaaaaaaa-0000-4000-8000-000000000001");
        assert!(
            error.contains("authority validation") && !error.contains("not-a-real-secret"),
            "{error}"
        );
    }

    #[test]
    fn released_client_is_isolated_verified_repeatable_and_survives_root_replacement() {
        let scenario = Scenario::new("real-client");
        fs::create_dir(scenario.0.join("real-profile")).unwrap();
        fs::write(
            scenario.0.join("real-profile/config"),
            b"keep the real profile",
        )
        .unwrap();
        let state = scenario.0.join("state");
        let origins = [2, 3, 4].map(origin);
        let instance = start(&scenario, &state, &origins);
        accounts(&scenario, &instance, &state, &[]);
        accounts(&scenario, &instance, &state, &[]);
        let public = scenario.0.join("public-root.der");
        let der = CertificateDer::from_pem_slice(exported(&state).as_bytes()).unwrap();
        fs::write(&public, der.as_ref()).unwrap();
        accounts(
            &scenario,
            &instance,
            &scenario.0.join("no-root"),
            &["--certificate", public.to_str().unwrap()],
        );
        let (status, _, error) = run(
            &scenario,
            &instance,
            &scenario.0.join("no-root"),
            &["--", "account", "list"],
        );
        assert!(
            !status.success() && error.contains("No existing installation root"),
            "{error}"
        );
        let wrong = scenario.0.join("wrong-ca.pem");
        fs::write(&wrong, exported(&scenario.0.join("wrong-state"))).unwrap();
        let (status, output, error) = run(
            &scenario,
            &instance,
            &state,
            &[
                "--certificate",
                wrong.to_str().unwrap(),
                "--",
                "account",
                "list",
            ],
        );
        assert!(!status.success() && output.is_empty(), "{error}");
        assert!(
            error.contains("CERTIFICATE_VERIFY_FAILED")
                || error.contains("certificate verify failed"),
            "{error}"
        );
        assert!(!error.contains("not-a-real-secret"), "{error}");
        let (status, _, error) = run(
            &scenario,
            &instance,
            &state,
            &["--", "no-such-test-command"],
        );
        assert_eq!(status.code(), Some(2), "{error}");
        drop(instance);
        let state = scenario.0.join("replacement-state");
        let instance = start(&scenario, &state, &origins);
        accounts(&scenario, &instance, &state, &[]);
        assert_eq!(
            fs::read(scenario.0.join("real-profile/config")).unwrap(),
            b"keep the real profile"
        );
        assert_eq!(
            fs::read_dir(scenario.0.join("real-profile"))
                .unwrap()
                .count(),
            1
        );
        assert!(!scenario.0.join("real-extensions").exists());
        assert!(!scenario.0.join("no-root/azure-double").exists());
    }

    /// The seed names Graph's default address. This test's Graph listens at a free port, so it
    /// edits the seed for that address first, as the CLI guide says to.
    #[test]
    fn released_client_lists_the_seeds_directory_and_checks_its_group() {
        let scenario = Scenario::new("directory");
        let origins = [5, 6, 7].map(origin);
        let path = scenario.0.join("tenant.json");
        let seed = fs::read_to_string(&path).unwrap();
        assert_eq!(seed.matches("https://localhost:7403").count(), 2, "{seed}");
        fs::write(&path, seed.replace("https://localhost:7403", &origins[2])).unwrap();
        let state = scenario.0.join("state");
        let instance = start(&scenario, &state, &origins);
        let az = |args: &[&str]| -> Value {
            let args = [&["--", "ad"], args, &["--output", "json"]].concat();
            let (status, output, error) = run(&scenario, &instance, &state, &args);
            assert!(status.success(), "{args:?}: {error}");
            serde_json::from_str(&output).expect("the client returned JSON")
        };
        let users = az(&["user", "list", "--query", "[].displayName"]);
        assert_eq!(users, serde_json::json!(["Alex Example", "Blake Example"]));
        let groups = az(&["group", "list", "--query", "[].displayName"]);
        assert_eq!(groups, serde_json::json!(["Operators"]));
        for (name, member) in [("alex", true), ("blake", false)] {
            let name = format!("{name}@contoso.example");
            let id = az(&["user", "show", "--id", &name, "--query", "id"]);
            let id = id.as_str().expect("a user ID");
            let args = ["group", "member", "check", "--group", "Operators"];
            let checked = az(&[&args[..], &["--member-id", id]].concat());
            assert_eq!(checked["value"], member, "{name}");
        }
    }

    #[test]
    fn refuses_missing_clients_and_conflicting_or_linked_profiles() {
        let scenario = Scenario::new("profile-failures");
        fs::create_dir(scenario.0.join("real-profile")).unwrap();
        fs::write(
            scenario.0.join("real-profile/config"),
            b"keep the real profile",
        )
        .unwrap();
        let state = scenario.0.join("state");
        let origins = [8, 9, 10].map(origin);
        let instance = start(&scenario, &state, &origins);
        accounts(&scenario, &instance, &state, &[]);
        let empty = scenario.0.join("empty-path");
        fs::create_dir(&empty).unwrap();
        let (status, _, error) = Child::spawn(
            scenario
                .command(instance.endpoint("portal"), &["--", "account", "list"])
                .env("XDG_STATE_HOME", &state)
                .env("PATH", &empty),
        )
        .exit_within(Duration::from_secs(30));
        assert!(!status.success() && error.contains("Azure CLI"), "{error}");
        let link = scenario.0.join("azure-cli/linked-profile");
        #[cfg(unix)]
        std::os::unix::fs::symlink(scenario.0.join("real-profile"), &link).unwrap();
        #[cfg(windows)]
        let (status, _, error) = {
            let script = format!(
                "New-Item -ItemType Junction -Path {} -Target {} | Out-Null",
                azure_double_tls::powershell_string(link.to_str().unwrap()),
                azure_double_tls::powershell_string(
                    scenario.0.join("real-profile").to_str().unwrap()
                )
            );
            Child::spawn(Command::new("powershell.exe").args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ]))
            .exit_within(Duration::from_secs(10))
        };
        #[cfg(windows)]
        assert!(status.success(), "{error}");
        let (status, _, error) = run(&scenario, &instance, &state, &["--", "account", "list"]);
        assert!(!status.success() && error.contains("links"), "{error}");
        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        fs::write(scenario.0.join("azure-cli/scenario.json"), b"unrecognized").unwrap();
        let (status, _, error) = run(&scenario, &instance, &state, &["--", "account", "list"]);
        assert!(
            !status.success() && error.contains("unrecognized"),
            "{error}"
        );
        assert_eq!(
            fs::read(scenario.0.join("real-profile/config")).unwrap(),
            b"keep the real profile"
        );
        assert_eq!(
            fs::read_dir(scenario.0.join("real-profile"))
                .unwrap()
                .count(),
            1
        );
        assert!(!scenario.0.join("real-extensions").exists());
    }
}
