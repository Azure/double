//! Exercises private-profile setup and real Azure CLI requests through the public command.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde_json::Value;

#[expect(dead_code, reason = "these tests use only part of the process helper")]
#[path = "support/child.rs"]
mod child;
#[expect(
    dead_code,
    reason = "these tests use only startup and endpoints from the instance helper"
)]
#[path = "support/instance.rs"]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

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

#[test]
fn requires_explicit_authority_acknowledgment_and_client_arguments() {
    for args in [
        vec!["client", "run", "azure-cli", "--", "account", "list"],
        vec!["client", "run", "azure-cli", "--accept-local-authority"],
        vec!["client", "run", "unknown"],
        vec!["client", "run", "azure-cli", "--directory"],
        vec!["client", "run", "azure-cli", "--unexpected"],
        vec![
            "client",
            "run",
            "azure-cli",
            "--accept-local-authority",
            "--accept-local-authority",
        ],
    ] {
        let (status, _, error) =
            Child::spawn(Command::new(BIN).args(args)).exit_within(Duration::from_secs(10));
        assert_eq!(status.code(), Some(2), "{error}");
    }
    let (status, output, error) = Child::spawn(Command::new(BIN).args(["client", "--help"]))
        .exit_within(Duration::from_secs(10));
    assert!(status.success(), "{error}");
    assert!(output.contains("authority validation") && output.contains("Certificate verification"));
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
    app["id"] = "99999999-9999-4999-8999-999999999999".into();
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

#[cfg(feature = "engine")]
mod engine {
    use std::net::TcpListener;
    use std::path::Path;

    use tokio_rustls::rustls::pki_types::CertificateDer;
    use tokio_rustls::rustls::pki_types::pem::PemObject as _;

    use super::*;

    fn origin() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free loopback port");
        format!(
            "https://localhost:{}",
            listener.local_addr().expect("the bound address").port()
        )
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
        let origins = [origin(), origin(), origin()];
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
        let origins = [origin(), origin(), origin()];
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
