use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(unix)]
use crate::scratch::Scratch;

use super::super::{Fixture, Names, Program, Setting, copy_tracked, with_fixture};
use super::{results, script};

const SYSTEM: &str = "00000000-0000-0000-0000-000000000001";

/// What a subscription in which everything works answers.
fn working(command: &str) -> &'static str {
    let answers = [
        ("provider show", "Registered"),
        ("group exists", "false"),
        ("account show", "subscription-id tenant-id"),
        ("identity create", "user-object user-client"),
        ("vm identity show", SYSTEM),
        ("webapp identity show", "app-object"),
        ("rest --method get", "system-client"),
        (
            "keyvault create",
            "/subscriptions/subscription-id/vault https://vault.example/",
        ),
    ];
    answers
        .iter()
        .find(|(start, _)| command.starts_with(start))
        .map_or("", |(_, answer)| answer)
}

/// Creates and deletes a machine with an Azure CLI that `answer` stands in for. Returns the settings
/// and each command.
fn run(
    answer: impl Fn(&str) -> Result<String, String>,
) -> (Result<Vec<Setting>, String>, Vec<String>) {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        let answer = answer(&command);
        commands.push(command);
        answer
    };
    let names = Names::new(0xab, 0xcd, 0xef);
    let result = with_fixture(
        &mut az,
        &names,
        "Test",
        Fixture::MachineAndApp,
        |settings| Ok(settings.to_vec()),
    );
    (result.map_err(|error| error.to_string()), commands)
}

fn starting<'a>(commands: &'a [String], start: &str) -> Vec<&'a String> {
    commands
        .iter()
        .filter(|command| command.starts_with(start))
        .collect()
}

#[test]
fn a_program_gets_the_vault_and_the_identities() {
    let (result, commands) = run(|command| Ok(working(command).to_owned()));
    let expected = [
        ("MANAGED_IDENTITY_AZURE_TENANT", "tenant-id"),
        ("MANAGED_IDENTITY_AZURE_VAULT", "https://vault.example/"),
        ("MANAGED_IDENTITY_AZURE_SYSTEM_OBJECT", SYSTEM),
        ("MANAGED_IDENTITY_AZURE_SYSTEM_CLIENT", "system-client"),
        ("MANAGED_IDENTITY_AZURE_USER_OBJECT", "user-object"),
        ("MANAGED_IDENTITY_AZURE_USER_CLIENT", "user-client"),
        ("MANAGED_IDENTITY_AZURE_APP_OBJECT", "app-object"),
        ("MANAGED_IDENTITY_AZURE_APP_CLIENT", "system-client"),
    ];
    assert_eq!(
        result.expect("a run"),
        expected.map(|(name, value)| (name, value.to_owned()))
    );
    assert_eq!(starting(&commands, "provider show").len(), 5);
    assert_eq!(starting(&commands, "group delete").len(), 1);
    assert_eq!(starting(&commands, "keyvault purge").len(), 1);
}

/// Nothing outside the machine may connect to it, and only its own identity gets a role.
#[test]
fn the_machine_has_no_public_address_and_its_identity_one_role() {
    let (_, commands) = run(|command| Ok(working(command).to_owned()));
    let machines = starting(&commands, "vm create");
    assert_eq!(machines.len(), 1);
    assert!(
        machines[0].contains(" --public-ip-address  --nsg "),
        "{machines:?}"
    );
    let roles = starting(&commands, "role assignment");
    assert_eq!(roles.len(), 1);
    assert!(
        roles[0].contains(&format!("--assignee-object-id {SYSTEM} ")),
        "{roles:?}"
    );
    assert!(
        roles[0].contains("--scope /subscriptions/subscription-id/vault "),
        "{roles:?}"
    );
}

#[test]
fn a_machine_that_was_not_created_leaves_no_group() {
    let (result, commands) = run(|command| {
        if command.starts_with("vm create") {
            return Err(format!("az {command} failed: no capacity"));
        }
        Ok(working(command).to_owned())
    });
    let error = result.expect_err("a failure");
    assert!(error.contains("no capacity"), "{error}");
    // People paste errors into issues.
    assert!(
        error.contains("--admin-password <password> ") && !error.contains("Aa-00000000000000ef"),
        "{error}"
    );
    assert_eq!(starting(&commands, "group delete").len(), 1);
    assert!(starting(&commands, "keyvault").is_empty(), "{commands:?}");
}

/// The app comes after the machine and the vault, and the run deletes those too.
#[test]
fn an_app_that_was_not_created_leaves_no_group_and_no_vault() {
    for failing in ["appservice plan create", "webapp create"] {
        let (result, commands) = run(|command| {
            if command.starts_with(failing) {
                return Err("no quota".to_owned());
            }
            Ok(working(command).to_owned())
        });
        assert_eq!(result.expect_err("a failure"), "no quota");
        assert_eq!(starting(&commands, "group delete").len(), 1);
        assert_eq!(starting(&commands, "keyvault purge").len(), 1);
    }
}

/// A failed program's log can name the identity that it checked.
#[test]
fn a_failed_program_leaves_nothing_and_its_log_has_no_identity() {
    let mut commands = Vec::new();
    let mut az = |args: &[&str]| {
        let command = args.join(" ");
        let answer = working(&command).to_owned();
        commands.push(command);
        Ok(answer)
    };
    let error = with_fixture(
        &mut az,
        &Names::new(0xab, 0xcd, 0xef),
        "Test",
        Fixture::MachineAndApp,
        |_| Err::<(), _>("The log: app-object and system-client".into()),
    )
    .expect_err("a failure")
    .to_string();
    assert_eq!(error, "The log: <identity> and <identity>");
    assert_eq!(starting(&commands, "group delete").len(), 1);
    assert_eq!(starting(&commands, "keyvault purge").len(), 1);
}

#[test]
fn an_error_does_not_hold_an_identity() {
    for failing in ["rest --method get", "role assignment"] {
        let (result, _) = run(|command| {
            if command.starts_with(failing) {
                return Err(format!("az {command} was refused"));
            }
            Ok(working(command).to_owned())
        });
        let error = result.expect_err("a failure");
        assert!(
            error.contains("<identity>") && !error.contains(SYSTEM),
            "{error}"
        );
    }
}

#[test]
fn an_identity_without_an_id_is_refused() {
    let (result, _) = run(|command| {
        if command.starts_with("vm identity show") {
            return Ok(String::new());
        }
        Ok(working(command).to_owned())
    });
    let error = result.expect_err("a failure");
    assert_eq!(error, "The Azure CLI didn't return an identity's ID.");
}

#[test]
fn only_results_after_the_marker_count() {
    let printed =
        "[stdout]\nResults: {\"started\":\"now\",\"versions\":{},\"cases\":[]}\n\n[stderr]\n";
    assert_eq!(results(printed).expect("results").started, "now");
    let error = results("[stdout]\nno space left\n").err().expect("refused");
    assert!(error.to_string().contains("no space left"), "{error}");
}

/// A repository in a new folder, in which Git tracks only the program of a suite.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment and scratch directories"
)]
fn repository(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("xtask-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let root = folder.join("root");
    fs::create_dir_all(root.join("tests/suite/python")).expect("a suite");
    fs::write(root.join("tests/suite/python/run.py"), "tracked text\n").expect("a program");
    // The account's Git configuration can ignore more files.
    fs::write(folder.join("gitconfig"), "").expect("an empty Git configuration");
    for args in [
        &["init", "--quiet"][..],
        &["add", "tests/suite/python/run.py"],
    ] {
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", folder.join("gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .expect("git starts");
        assert!(status.success(), "git {args:?}");
    }
    folder
}

/// The script for the suite in a [`repository`], or why the suite's files aren't copied.
fn script_of(folder: &Path) -> Result<String, Box<dyn Error>> {
    let copy = folder.join("copy");
    copy_tracked(&folder.join("root"), "tests/suite", &copy)?;
    let program = Program::Python {
        folder: "python",
        script: "run.py",
    };
    script(&copy, "image", program, &[])
}

/// A developer's own file next to the program, ignored or not, never leaves this machine.
#[test]
fn the_script_holds_only_files_that_git_tracks() {
    let folder = repository("tracked");
    let suite = folder.join("root/tests/suite");
    fs::write(suite.join(".gitignore"), "ignored\n").expect("an ignore file");
    fs::write(suite.join("python/ignored"), "ignored text\n").expect("an ignored file");
    fs::write(suite.join("python/notes"), "untracked text\n").expect("an untracked file");
    let text = script_of(&folder).expect("a script");
    assert!(text.contains("tracked text"), "{text}");
    for local in ["ignored", "notes", "untracked text"] {
        assert!(!text.contains(local), "{local}: {text}");
    }
    fs::remove_dir_all(folder).expect("the folder is removed");
}

/// A link in place of a tracked file, or of a folder above it, can lead to any file on this machine.
#[cfg(unix)]
#[test]
fn a_link_on_the_path_of_a_tracked_file_is_refused() {
    for (name, linked) in [
        ("file", "tests/suite/python/run.py"),
        ("folder", "tests/suite/python"),
        ("suite", "tests/suite"),
        ("parent", "tests"),
    ] {
        let folder = repository(&format!("link-{name}"));
        let path = folder.join("root").join(linked);
        let outside = folder.join("outside");
        fs::rename(&path, &outside).expect("the original is moved out of the repository");
        std::os::unix::fs::symlink(&outside, &path).expect("a link");
        let error = script_of(&folder).expect_err("refused").to_string();
        assert_eq!(
            error,
            format!("{linked} is a link, and a run copies only regular files that Git tracks")
        );
        assert!(!folder.join("copy/python/run.py").exists(), "{linked}");
        fs::remove_dir_all(folder).expect("the folder is removed");
    }
}

#[cfg(unix)]
fn write_cloud_init(dir: &Path, contents: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    fs::create_dir(dir).expect("create a folder for the cloud-init fixture");
    let path = std::path::absolute(dir.join("cloud-init")).expect("an absolute fixture path");
    fs::write(&path, contents).expect("write the cloud-init fixture");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
        .expect("make the cloud-init fixture executable");
    path
}

#[cfg(unix)]
fn preflight_cloud_init(folder: &Scratch, stubs: &Path, bin: &Path) {
    let stub = write_cloud_init(stubs, "#!/bin/sh\nexit 1\n");
    let canary = write_cloud_init(
        bin,
        "#!/bin/sh\nprintf '%s\\n' 'would wait' >\"$CLOUD_INIT_MARKER\"\nexit 124\n",
    );
    // Mode bits alone do not establish that a fixture can run on a noexec mount.
    let stub_status = Command::new(stub)
        .args(["status", "--wait"])
        .status()
        .expect("run the cloud-init stub by absolute path");
    assert_eq!(stub_status.code(), Some(1), "cloud-init stub exit code");
    let marker = folder.path("would-wait-preflight");
    let canary_status = Command::new(canary)
        .args(["status", "--wait"])
        .env("CLOUD_INIT_MARKER", &marker)
        .status()
        .expect("run the cloud-init canary by absolute path");
    assert_eq!(
        canary_status.code(),
        Some(124),
        "cloud-init canary exit code"
    );
    assert_eq!(
        fs::read_to_string(marker).expect("read the cloud-init preflight marker"),
        "would wait\n"
    );
}

#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness reads PATH to prepend its private fixtures for the child"
)]
fn machine_shell(folder: &Scratch, out: &Path) -> Command {
    use std::env;

    let suite = folder.path("suite");
    let bin = folder.path("bin");
    let stubs = folder.path("stubs");
    let tmp = folder.path("tmp");
    fs::create_dir_all(suite.join("python/obj")).expect("a suite");
    fs::create_dir(&tmp).expect("a folder for shell temporary files");
    fs::create_dir(out).expect("a folder for Podman output");
    preflight_cloud_init(folder, &stubs, &bin);
    let inherited_path = env::var_os("PATH").expect("a PATH for shell utilities");
    let path = env::join_paths(
        [stubs, bin]
            .into_iter()
            .chain(env::split_paths(&inherited_path)),
    )
    .expect("a child PATH");
    fs::write(suite.join("python/run.py"), "print('$HOME `x` \\')\n").expect("a program");
    fs::write(suite.join("python/lock"), "no line end").expect("a lock file");
    let program = Program::Python {
        folder: "python",
        script: "run.py",
    };
    let settings = [("NAME", "it's a value".to_owned())];
    let text = script(&suite, "image", program, &settings).expect("a script");
    let machine = folder.path("machine.sh");
    fs::write(&machine, text).expect("the script");

    let podman = r#"podman() {
  printf '%s\n' "$@" >"$OUT/args"
  for arg; do case "$arg" in
    *:/source:ro) cp "${arg%:/source:ro}"/* "$OUT" ;;
    *:/results) echo '{"cases":[]}' >"${arg%:/results}/results.json" ;;
  esac; done
  echo noise
  return "$STATUS"
}
. "$SCRIPT"
"#;
    let mut shell = Command::new("sh");
    shell
        .args(["-c", podman])
        .env("PATH", path)
        .env("TMPDIR", tmp)
        .env("OUT", out)
        .env("SCRIPT", machine);
    shell
}

/// A shell on this machine runs the script, with a stand-in for the programs it needs.
#[cfg(unix)]
#[test]
fn the_script_starts_the_program_with_its_files_and_prints_the_results() {
    let folder = Scratch::new("xtask", "machine");
    let out = folder.path("out");
    let mut shell = machine_shell(&folder, &out);
    let mut start = |status: &str, marker: &Path| {
        shell
            .env("CLOUD_INIT_MARKER", marker)
            .env("STATUS", status)
            .output()
            .expect("a shell")
    };
    let success_marker = folder.path("would-wait-success");
    let success = start("0", &success_marker);
    assert!(
        success.status.success(),
        "Podman exited 0: {:?}",
        success.status
    );
    let printed = String::from_utf8(success.stdout).expect("text");
    assert_eq!(printed.trim_end(), "Results: {\"cases\":[]}");
    let args = fs::read_to_string(out.join("args")).expect("the arguments");
    assert!(args.contains("--network\nhost\n"), "{args}");
    assert!(
        args.contains("--env\nDOTNET_CLI_TELEMETRY_OPTOUT=1\n"),
        "{args}"
    );
    assert!(
        args.contains("--env\nNAME=it's a value\n--\nimage\n"),
        "{args}"
    );
    assert!(
        args.ends_with(
            "/acceptance/venv/bin/python /acceptance/run.py --results /results/results.json\n"
        ),
        "{args}"
    );
    let copied = |name| fs::read_to_string(out.join(name)).expect("a copied file");
    assert_eq!(copied("run.py"), "print('$HOME `x` \\')\n");
    assert_eq!(copied("lock"), "no line end\n");
    // A failure prints the log instead.
    let failure_marker = folder.path("would-wait-failure");
    let failure = start("1", &failure_marker);
    assert!(
        failure.status.code().is_some_and(|code| code != 0),
        "Podman exited 1: {:?}",
        failure.status
    );
    let failed = String::from_utf8(failure.stdout).expect("text");
    assert!(failed.ends_with("noise\n"), "{failed}");
    assert!(!failed.contains("Results: "), "{failed}");
    let reached = [success_marker, failure_marker]
        .map(|marker| marker.try_exists().expect("check the cloud-init marker"));
    assert_eq!(
        reached,
        [false, false],
        "cloud-init canary reached for Podman exit codes 0 and 1, respectively"
    );
    folder.remove().expect("the folder is removed");
}
