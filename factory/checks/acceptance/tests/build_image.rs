//! With `--build-image`, the check runs its own cargo commands, the pack validator and the run
//! harness, in a build image it provisions, rather than with the host's cargo, and removes
//! what it created when it returns.
//!
//! This test binary also serves as the stand-ins of [`engine`], the stand-in engine the build
//! image's tests share. With `BUILD_IMAGE_TEST_SCRIPTS` set, each `provision.sh` step runs
//! with bash in a stand-in container, where the stand-ins for every tool that reaches a network,
//! [`TOOLS`], record the source they would reach.
#![expect(
    clippy::unwrap_used,
    clippy::print_stdout,
    reason = "A plain harness has no cfg(test), so it reports through standard output, and its \
              test and stand-ins fail by panicking, as libtest tests do."
)]

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;

#[path = "../../../build-image/tests/support/engine.rs"]
mod engine;
#[path = "../../../../xtask/tests/support/executable.rs"]
mod executable;
#[path = "../../../../xtask/tests/support/executable_copy.rs"]
mod executable_copy;
#[expect(dead_code, reason = "these tests let the guard remove its folder")]
#[path = "../../../../xtask/tests/support/scratch.rs"]
mod scratch;

use scratch::Scratch;

use engine::{
    ABSENT, BASH, BREAK, BROKEN, CHECKED, CLEAN_FAILS, CRATES_FAIL, EDIT, ENGINE, ENGINE_HOST,
    FAIL_CREATED, FAIL_RM, IMAGE_ID, IN_USE, LABEL, LABELS, LAYERS, LOG, MOVE, NOT_REMOVED, OWNER,
    PACKAGES, PINS, PROVISIONED, REFUSED, REMOTE, SCRIPTS, SERVICE, STAND_IN_IMAGE, STATE, STEP,
    TOOLCHAIN, commands, committed_pins, engine_path, options,
};

/// A test's name and body.
type Test = (&'static str, fn(&StandIns));

/// The tests the functions `$name` are, each named after its function.
macro_rules! tests {
    ($($name:ident),* $(,)?) => {
        vec![$((stringify!($name), $name as fn(&StandIns))),*]
    };
}

/// The crate source the configured Cargo settings name.
const CONFIGURED: &str = "packages.example.test";
/// The variable that names the reuse scope whose build cache volume the check keeps.
const SCOPE: &str = "DOUBLE_BUILD_CACHE_SCOPE";
/// What the stand-in for the image's package manager records.
const OS_REPOSITORY: &str = "the image's package repository";

fn main() -> ExitCode {
    if let Some(code) = engine::stand_in() {
        return code;
    }
    let stand_ins = StandIns::new();
    let mut tests: Vec<Test> = tests![
        cargo_commands_run_in_the_provisioned_image,
        every_container_meets_the_capability_rule,
        only_the_opt_in_turns_off_the_harness_labelling,
        disabling_the_labelling_needs_the_build_image,
        a_local_engine_without_a_socket_gets_a_service,
        a_service_that_cannot_start_fails_the_check,
        provisioning_reads_the_configured_package_source,
        provisioning_needs_a_local_toolchain_image,
        provisioning_reaches_only_the_configured_sources,
        the_engine_client_installs_from_the_input_cache,
        a_client_never_removes_another_clients_resources,
        redirected_run_storage_is_rejected,
        the_committed_pins_are_checked_not_the_worktree,
        the_build_image_gets_lf_even_when_the_host_uses_crlf,
        the_image_tag_follows_the_provisioning_inputs,
        an_unlabelled_image_with_the_pinned_facts_is_accepted,
        a_labelled_image_on_another_base_is_rejected,
        a_labelled_image_with_another_rustc_is_rejected,
        a_missing_base_image_fails_with_its_name,
        the_provisioning_log_keeps_each_steps_output,
        the_cargo_commands_use_the_committed_rust_channel,
        provisioning_starts_from_the_checked_image,
        two_reports_in_one_folder_keep_their_own_logs,
        a_refused_replay_setup_runs_no_engine_command,
        unapproved_address_setup_provisions_nothing,
        both_settings_checks_agree,
        the_crates_step_takes_the_channel_the_check_read,
        the_log_shows_the_mounts_socket_and_cleanup,
        the_log_records_the_toolchain_probe,
        settings_edited_during_provisioning_dont_reach_the_image,
        a_log_write_failure_still_removes_what_was_created,
        a_failed_removal_is_tried_again_before_the_image,
        a_probe_or_cargo_container_left_by_an_engine_error_is_removed,
        settings_that_keep_crates_io_are_refused,
        the_crates_step_refuses_settings_that_keep_crates_io,
        a_failed_listing_of_the_committed_files_stops_provisioning,
        a_scope_keeps_the_build_cache_for_its_next_check,
        a_reused_build_cache_that_cannot_be_cleaned_fails_the_check,
        an_empty_scope_keeps_nothing,
        the_build_cache_follows_the_scope_and_what_compiled_it,
        a_failed_check_leaves_only_the_scopes_build_cache,
        a_build_cache_in_use_fails_the_check,
        a_build_cache_another_owner_labelled_is_refused,
        a_scope_that_cannot_name_a_volume_is_refused,
        a_missing_cached_crate_parks_before_any_check_command,
        a_complete_engine_cache_proceeds_though_the_checker_sees_none,
        a_missing_engine_client_inventory_parks_before_any_check_command,
        the_preflight_reads_the_committed_lock_file,
        later_provisioning_failures_keep_their_classification,
        an_archive_that_fails_its_checksum_is_still_refused,
        an_oversized_committed_input_still_runs_the_preflight,
    ];
    tests.extend(unix_only());
    let mut failed = Vec::new();
    for (name, test) in tests {
        if panic::catch_unwind(AssertUnwindSafe(|| test(&stand_ins))).is_ok() {
            println!("test {name} ... ok");
        } else {
            println!("test {name} ... FAILED");
            failed.push(name);
        }
    }
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        println!("failed: {failed:?}");
        ExitCode::FAILURE
    }
}

/// The tool stand-ins, each a bash script that records, as `<step>\t<source>`, the source the
/// tool would reach. A download fails after it is recorded, as it would with no network. The
/// images have no awk, so its stand-in fails as a missing command does.
const TOOLS: [(&str, &str); 13] = [
    ("awk", r#"echo "awk: command not found" >&2; exit 127"#),
    (
        "curl",
        r#"for a in "$@"; do [[ $a == http*://* ]] && record "$(host "$a")"; done; exit 22"#,
    ),
    (
        "tdnf",
        r#"[[ $1 == install && " $* " != *" --disablerepo="* ]] && record "the image's package repository"
for a in "$@"; do [[ $a == *.rpm ]] && printf '%s\t%s\n' "$STEP" "${a##*/}" >> "$SOURCES.installed"; done
exit 0"#,
    ),
    (
        "rustup",
        r#"[[ $1 == toolchain && $2 == install ]] && record "$(host "${RUSTUP_DIST_SERVER:-https://static.rust-lang.org}")"
[[ $1 == run && -z $2 ]] && exit 1
exit 0"#,
    ),
    (
        "cargo",
        r#"case $1 in
fetch)
    config=$HOME/.cargo/config.toml
    [[ -f $config ]] && cp "$config" "$SOURCES.config"
    if [[ -f $config ]] && grep -q replace-with "$config"; then
        sed -n 's/^registry = "\(.*\)"$/\1/p' "$config" | while read -r url; do record "$(host "$url")"; done
        grep -q '^directory = ' "$config" && record directory
    else
        record crates.io
    fi ;;
deny) [[ $2 == fetch ]] && record github.com ;;
esac
exit 0"#,
    ),
    (
        "npm",
        r#"for a in "$@"; do [[ $a == --registry=* ]] && record "$(host "${a#--registry=}")"; done; exit 0"#,
    ),
    ("useradd", "exit 0"),
    ("install", "exit 0"),
    ("chown", "exit 0"),
    ("ln", "exit 0"),
    ("id", "exit 0"),
    (
        "rpmkeys",
        r#"[[ $1 == --checksig ]] && echo "${*: -1}: digests signatures OK"; exit 0"#,
    ),
    ("rpm", "exit 0"),
];

/// The stand-ins on `PATH`, and the worktree and suite the check runs on.
struct StandIns {
    /// The folder of the stand-ins and of every file and socket the tests write. Dropping it
    /// removes them, also when a panic outside a test ends the run.
    dir: Scratch,
    path: Vec<PathBuf>,
    root: PathBuf,
    suite: PathBuf,
    /// The base image and toolchain the worktree's `HEAD` pins, tab-separated, which is what
    /// [`PINS`] and [`LABELS`] give.
    pins: String,
}

/// What one check printed and what the stand-ins recorded while it ran.
struct Checked {
    code: Option<i32>,
    stderr: String,
    commands: Vec<Vec<String>>,
}

impl StandIns {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new() -> Self {
        let dir = Scratch::new("build-image", "stand-ins");
        let exe = env::current_exe().unwrap();
        for name in ["podman", "cargo"] {
            let stand_in = dir.path(name).with_extension(env::consts::EXE_EXTENSION);
            executable_copy::copy_executable(&exe, &stand_in);
        }
        let mut path = vec![dir.as_ref().to_path_buf()];
        path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = manifest.ancestors().find(|p| p.join(".git").exists());
        let root = root.unwrap().to_owned();
        let pins = committed_pins(&root);
        Self {
            dir,
            path,
            root,
            suite: manifest.join("tests/fixtures/pass.toml"),
            pins,
        }
    }

    /// The Cargo settings that point crates.io at [`CONFIGURED`].
    fn settings(&self) -> PathBuf {
        let settings = self.dir.path("config.toml");
        fs::write(
            &settings,
            format!(
                "[source.crates-io]\nreplace-with = \"configured\"\n\n[source.configured]\n\
                 registry = \"sparse+https://{CONFIGURED}/index/\"\n"
            ),
        )
        .unwrap();
        settings
    }

    /// Runs the check with `--build-image` on a stand-in engine that `engine` describes, with
    /// the stand-in toolchain image and the Cargo settings of [`StandIns::settings`].
    fn check(&self, engine: &str, service: &str) -> Checked {
        let settings = self.settings();
        self.check_with(
            engine,
            service,
            &[
                (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
                ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            ],
        )
    }

    /// Runs the check as [`StandIns::check`] does, with only the settings `vars`.
    fn check_with(&self, engine: &str, service: &str, vars: &[(&str, &OsStr)]) -> Checked {
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.env(ENGINE, engine).env(SERVICE, service);
        self.run(command, vars)
    }

    /// Runs the check on a remote stand-in engine in the worktree at `cwd`, with the stand-in
    /// toolchain image, the Cargo settings of [`StandIns::settings`], and `vars`.
    fn check_in(&self, cwd: &Path, vars: &[(&str, &OsStr)]) -> Checked {
        let settings = self.settings();
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.current_dir(cwd).env(ENGINE, "remote");
        let mut all = vec![
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
        ];
        all.extend(vars);
        self.run(command, &all)
    }

    /// Runs the check on a remote stand-in engine that runs each provisioning step in the
    /// stand-in container at `dir`, with the stand-in toolchain image and `vars`.
    fn check_scripts(&self, dir: &Path, vars: &[(&str, &OsStr)]) -> Checked {
        let bash = bash();
        let mut all = vec![
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            (SCRIPTS, dir.as_os_str()),
            (BASH, bash.as_os_str()),
        ];
        all.extend(vars);
        self.check_with("remote", "", &all)
    }

    /// Runs the check on a remote stand-in engine in the worktree at `cwd`, with the stand-in
    /// toolchain image, the input cache that [`engine_cache`] keeps on the stand-in engine's host,
    /// `vars`, and, given `scripts`, each provisioning step run in that stand-in container.
    fn check_cached(&self, cwd: &Path, scripts: Option<&Path>, vars: &[(&str, &OsStr)]) -> Checked {
        let (cache, host) = (self.dir.path("input-cache"), self.dir.path("engine-host"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command
            .current_dir(cwd)
            .env(ENGINE, "remote")
            .env(SERVICE, "");
        let mut all = vec![
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_INPUT_CACHE", cache.as_os_str()),
            (ENGINE_HOST, host.as_os_str()),
        ];
        all.extend(scripts.map(|dir| (SCRIPTS, dir.as_os_str())));
        all.extend(vars);
        self.run(command, &all)
    }

    /// Runs `command`, the check, with `--build-image`, the stand-ins first on `PATH`, a fresh
    /// stand-in engine, and the settings `vars`.
    fn run(&self, command: Command, vars: &[(&str, &OsStr)]) -> Checked {
        self.run_suite(command, vars, &self.suite, OsStr::new("-"))
    }

    /// Runs `command` as [`StandIns::run`] does, on the suite at `suite`, writing the report to
    /// `report`.
    fn run_suite(
        &self,
        mut command: Command,
        vars: &[(&str, &OsStr)],
        suite: &Path,
        report: &OsStr,
    ) -> Checked {
        let log = self.dir.path("commands.log");
        let _ = fs::remove_file(&log);
        let state = self.dir.path("engine");
        let _ = fs::remove_dir_all(&state);
        let output = command
            .args(["--image", "localhost/sample-product", "--suite"])
            .arg(suite)
            .arg("--report")
            .arg(report)
            .arg("--build-image")
            .env("PATH", env::join_paths(&self.path).unwrap())
            .env(LOG, &log)
            .env(STATE, &state)
            .env(PINS, &self.pins)
            .env(BASH, bash())
            .env_remove(OWNER)
            .env_remove(LAYERS)
            .env_remove(LABELS)
            .env_remove(MOVE)
            .env_remove(EDIT)
            .env_remove(BREAK)
            .env_remove(FAIL_RM)
            .env_remove(FAIL_CREATED)
            .env_remove(PACKAGES)
            .env_remove(IMAGE_ID)
            .env_remove(CLEAN_FAILS)
            .env_remove(IN_USE)
            .env_remove(ENGINE_HOST)
            .env_remove(CRATES_FAIL)
            .env_remove(SCOPE)
            .env_remove("DOUBLE_INPUT_CACHE")
            .env_remove("DOUBLE_CARGO_CONFIG")
            .env_remove(TOOLCHAIN)
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        Checked {
            code: output.status.code(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            commands: commands(&log),
        }
    }
}

impl Checked {
    /// The commands that start with `prefix`.
    fn starting(&self, prefix: &[&str]) -> Vec<&Vec<String>> {
        self.commands
            .iter()
            .filter(|args| {
                args.len() >= prefix.len() && args.iter().zip(prefix).all(|(a, p)| a == p)
            })
            .collect()
    }

    /// Each `podman run` that ran cargo in a container.
    fn containers(&self) -> Vec<&Vec<String>> {
        self.starting(&["run", "--rm"])
    }

    /// Asserts the check reached the stand-in harness and the host's cargo never ran.
    fn reached_the_harness(&self) {
        assert_eq!(self.code, Some(2), "{}", self.stderr);
        assert!(self.stderr.contains(REFUSED), "{}", self.stderr);
        assert!(
            self.starting(&["host-cargo"]).is_empty(),
            "the host's cargo ran: {:?}",
            self.commands
        );
    }

    /// The source the harness's container mounts at the engine's socket path.
    fn harness_socket(&self) -> String {
        let harness = self
            .containers()
            .into_iter()
            .find(|args| args.contains(&"xtask".to_owned()));
        let volumes = options(harness.unwrap(), "--volume");
        let socket = volumes
            .iter()
            .find_map(|v| v.strip_suffix(":/run/podman/podman.sock"));
        socket
            .unwrap_or_else(|| panic!("no socket is mounted: {volumes:?}"))
            .to_owned()
    }
}

/// The bash that runs the provisioning steps: on Windows, Git's, which converts paths, rather
/// than whichever `bash` comes first on `PATH`.
fn bash() -> PathBuf {
    if cfg!(unix) {
        return PathBuf::from("bash");
    }
    let out = Command::new("git").arg("--exec-path").output().unwrap();
    let exec = PathBuf::from(String::from_utf8(out.stdout).unwrap().trim());
    exec.ancestors()
        .map(|dir| dir.join("bin").join("bash.exe"))
        .find(|bash| bash.is_file())
        .unwrap()
}

fn git(root: &Path, rev: &str) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", rev])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn cargo_commands_run_in_the_provisioned_image(stand_ins: &StandIns) {
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert!(provision[0].contains(&CHECKED.to_owned()), "{provision:?}");
    assert_eq!(options(provision[0], "--user"), ["root"], "{provision:?}");
    assert!(
        checked.starting(&["pull"]).is_empty(),
        "{:?}",
        checked.commands
    );
    let name = options(provision[0], "--name").remove(0);
    let script = "/build/xtask/ci/provision.sh";
    let commit = git(&stand_ins.root, "HEAD");
    let tree = git(&stand_ins.root, "HEAD^{tree}");
    for step in [
        &["system"][..],
        &["engine-client"],
        &["crates", &commit, &tree],
    ] {
        let tail: Vec<String> = std::iter::once(script)
            .chain(step.iter().copied())
            .map(str::to_owned)
            .collect();
        let ran = checked
            .starting(&["exec"])
            .into_iter()
            .any(|args| args.contains(&name) && args.ends_with(&tail));
        assert!(
            ran,
            "provision.sh {step:?} didn't run: {:?}",
            checked.commands
        );
    }
    let commit_args = checked.starting(&["commit"]);
    let tag = commit_args[0].last().unwrap().clone();
    let volume = checked.starting(&["volume", "create"])[0]
        .last()
        .unwrap()
        .clone();

    let validate = [
        "run",
        "-q",
        "--locked",
        "-p",
        "factory-schemas",
        "--",
        "validate",
    ];
    let start = ["xtask", "run", "start", "--runtime", "podman"];
    let containers = checked.containers();
    let ran: Vec<(String, Vec<String>)> = containers
        .iter()
        .map(|args| {
            let at = args.iter().position(|arg| arg == "cargo").unwrap();
            (args[at - 1].clone(), args[at + 1..].to_vec())
        })
        .collect();
    let expected: Vec<(String, Vec<String>)> = [&validate[..], &start[..]]
        .iter()
        .map(|args| {
            let args = args.iter().map(|&a| a.to_owned()).collect();
            (PROVISIONED.to_owned(), args)
        })
        .collect();
    assert_eq!(ran, expected);
    for args in &containers {
        runs_like_ci(stand_ins, args, &volume);
    }
    assert_eq!(checked.harness_socket(), REMOTE);
    assert!(
        checked.starting(&["system", "service"]).is_empty(),
        "{:?}",
        checked.commands
    );

    let id = labelled(&checked);
    assert!(
        name.contains(&id) && volume.contains(&id) && tag.ends_with(&format!(":{id}")),
        "{name} {volume} {tag}"
    );
    for (kind, resource) in [("image", &tag), ("volume", &volume), ("container", &name)] {
        assert!(
            checked
                .starting(&[kind, "rm"])
                .iter()
                .any(|args| args.last() == Some(resource)),
            "the {kind} is kept: {:?}",
            checked.commands
        );
    }
}

/// Every container the check starts, the toolchain probe, the provisioning container, and both
/// cargo containers, meets the acceptance inventory's capability rule whatever the engine's
/// defaults: it adds no capability, doesn't run privileged, and drops `CAP_NET_ADMIN` and
/// `CAP_SYS_ADMIN`.
fn every_container_meets_the_capability_rule(stand_ins: &StandIns) {
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let started = checked.starting(&["run"]);
    // The rustc probe, the provisioning container, and the two cargo containers.
    assert_eq!(started.len(), 4, "{:?}", checked.commands);
    for args in started {
        assert!(
            !args
                .iter()
                .any(|a| a.starts_with("--cap-add") || a.starts_with("--privileged")),
            "{args:?}"
        );
        assert_eq!(
            options(args, "--cap-drop"),
            ["CAP_NET_ADMIN", "CAP_SYS_ADMIN"],
            "{args:?}"
        );
    }
}

/// Asserts that every container, image, and volume the check created carries the label with
/// the run ID the check printed, so removing by that label recovers all a killed check left,
/// and returns the run ID.
fn labelled(checked: &Checked) -> String {
    let id = checked
        .stderr
        .lines()
        .find_map(|line| line.strip_prefix("Build image run ID: "))
        .unwrap_or_else(|| panic!("no run ID: {}", checked.stderr))
        .to_owned();
    let label = format!("{LABEL}={id}");
    let creating: Vec<&Vec<String>> = checked
        .commands
        .iter()
        .filter(|args| {
            args[0] == "run"
                || args[0] == "commit"
                || args.get(..2) == Some(&["volume".to_owned(), "create".to_owned()][..])
        })
        .collect();
    assert!(creating.len() >= 4, "{:?}", checked.commands);
    for args in creating {
        let mut labels = options(args, "--label");
        let changes = options(args, "--change");
        labels.extend(
            changes
                .iter()
                .filter_map(|c| c.strip_prefix("LABEL ").map(str::to_owned)),
        );
        assert_eq!(labels, std::slice::from_ref(&label), "{args:?}");
    }
    id
}

/// Asserts a cargo container runs as the CI job's do: as `dev`, with no network, the worktree
/// read-only, the run storage and the build cache writable, the CI job's environment, and the
/// engine's socket only for the harness.
fn runs_like_ci(stand_ins: &StandIns, args: &[String], volume: &str) {
    assert_eq!(options(args, "--network"), ["none"], "{args:?}");
    assert_eq!(options(args, "--user"), ["dev"], "{args:?}");
    assert_eq!(
        options(args, "--userns"),
        ["keep-id:uid=1000,gid=1000"],
        "{args:?}"
    );
    let workdir = options(args, "--workdir").remove(0);
    let mount = workdir.strip_suffix("/factory/checks/acceptance").unwrap();
    let root = stand_ins.root.display();
    let hermetic = stand_ins.root.join("target").join("hermetic");
    let mut volumes = options(args, "--volume");
    volumes.retain(|v| !v.ends_with(":/run/podman/podman.sock"));
    assert_eq!(
        volumes,
        [
            format!("{root}:{mount}:ro"),
            format!("{}:{mount}/target/hermetic", hermetic.display()),
            format!("{volume}:/cargo-target"),
        ],
        "{args:?}"
    );
    let env = options(args, "--env");
    for var in [
        "HOME=/home/dev",
        "CARGO_NET_OFFLINE=true",
        "CARGO_INCREMENTAL=0",
        "CARGO_PROFILE_DEV_DEBUG=0",
        "CARGO_TARGET_DIR=/cargo-target",
    ] {
        assert!(env.contains(&var.to_owned()), "{var} is not set: {args:?}");
    }
    let engine = env.contains(&"CONTAINER_HOST=unix:///run/podman/podman.sock".to_owned());
    let socket = options(args, "--volume")
        .iter()
        .any(|v| v.ends_with(":/run/podman/podman.sock"));
    let harness = args.contains(&"xtask".to_owned());
    assert_eq!(
        (engine, socket),
        (harness, harness),
        "only the harness reaches the engine: {args:?}"
    );
}

/// Every container keeps the engine's `SELinux` labelling by default. With
/// `--disable-selinux-labels` the harness's containers, and no other, run without it.
fn only_the_opt_in_turns_off_the_harness_labelling(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    for opted_in in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.env(ENGINE, "remote").env(SERVICE, "");
        if opted_in {
            command.arg("--disable-selinux-labels");
        }
        let checked = stand_ins.run(command, &vars);
        checked.reached_the_harness();
        let mut harnesses = 0;
        for args in checked.starting(&["run"]) {
            let harness = args.contains(&"xtask".to_owned());
            harnesses += usize::from(harness);
            let expected: &[&str] = if harness && opted_in {
                &["label=disable"]
            } else {
                &[]
            };
            assert_eq!(options(args, "--security-opt"), expected, "{args:?}");
        }
        assert_eq!(harnesses, 1, "{:?}", checked.commands);
    }
}

/// `--disable-selinux-labels` without `--build-image` names no container, so the check refuses it.
fn disabling_the_labelling_needs_the_build_image(_: &StandIns) {
    let output = Command::new(env!("CARGO_BIN_EXE_acceptance"))
        .args([
            "--disable-selinux-labels",
            "--image",
            "localhost/sample-product",
        ])
        .args(["--suite", "absent.toml", "--report", "-"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("--disable-selinux-labels needs --build-image"),
        "{stderr}"
    );
}

fn a_local_engine_without_a_socket_gets_a_service(stand_ins: &StandIns) {
    let absent = stand_ins.dir.path("absent.sock");
    let checked = stand_ins.check(&format!("local:{}", absent.display()), "");
    checked.reached_the_harness();
    let service = checked.starting(&["system", "service", "--time=0"]);
    assert_eq!(service.len(), 1, "{:?}", checked.commands);
    let socket = service[0][3].strip_prefix("unix://").unwrap().to_owned();
    assert_ne!(Path::new(&socket), absent);
    assert_eq!(checked.harness_socket(), socket);
    assert!(
        !Path::new(&socket).exists(),
        "the service's socket outlived the check: {socket}"
    );
}

fn a_service_that_cannot_start_fails_the_check(stand_ins: &StandIns) {
    let absent = stand_ins.dir.path("absent.sock");
    let checked = stand_ins.check(&format!("local:{}", absent.display()), "broken");
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("the engine service could not start")
            && checked.stderr.contains(BROKEN),
        "{}",
        checked.stderr
    );
    assert!(checked.containers().is_empty(), "{:?}", checked.commands);
    assert!(
        checked
            .starting(&["run", "--pull=never", "--detach"])
            .is_empty()
            && checked.starting(&["commit"]).is_empty(),
        "the check provisioned for an engine it can't reach: {:?}",
        checked.commands
    );
}

fn provisioning_reads_the_configured_package_source(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let name = options(
        checked.starting(&["run", "--pull=never", "--detach"])[0],
        "--name",
    )
    .remove(0);
    let copied = format!("{name}:/home/dev/.cargo/config.toml");
    let at =
        |found: &dyn Fn(&[String]) -> bool| checked.commands.iter().position(|args| found(args));
    let copy = at(&|args| args.len() == 3 && args[0] == "cp" && args[2] == copied);
    let owned = at(&|args| {
        args.ends_with(&[
            "chown".to_owned(),
            "dev:dev".to_owned(),
            "/home/dev/.cargo/config.toml".to_owned(),
        ])
    });
    let system = at(&|args| args.last().is_some_and(|a| a == "system"));
    let packages = at(&|args| args.contains(&"crates".to_owned()));
    let (Some(copy), Some(owned), Some(system), Some(packages)) = (copy, owned, system, packages)
    else {
        panic!(
            "the settings weren't given to the packages step: {:?}",
            checked.commands
        );
    };
    assert!(
        system < copy && copy < owned && owned < packages,
        "{:?}",
        checked.commands
    );
    let record = stand_ins.dir.path("engine").join("record");
    assert_eq!(parsed(&record.join("config")), parsed(&settings));
    let runs = checked.starting(&["run"]);
    assert!(
        !checked.commands.iter().any(|args| mounts_cache(args))
            && runs.len() > 1
            && is(runs[0], "rustc")
            && is(runs[1], "detach"),
        "the registry route reads an input cache, or doesn't start the rustc probe and then the \
         provisioning container: {:?}",
        checked.commands
    );

    let cache = stand_ins.dir.path("input-cache");
    let image = (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE));
    fill(
        &stand_ins.root,
        &engine_cache(stand_ins),
        &[],
        Lacks::Nothing,
    );
    let checked = stand_ins.check_cached(&stand_ins.root, None, &[]);
    checked.reached_the_harness();
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert_eq!(
        options(provision[0], "--volume"),
        [format!("{}:/input-cache:ro", cache.display())]
    );
    assert!(
        checked
            .starting(&["cp"])
            .iter()
            .all(|args| !args[2].ends_with("config.toml"))
    );

    let both = [
        image,
        ("DOUBLE_INPUT_CACHE", cache.as_os_str()),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.check_with("remote", "", &both);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(checked.stderr.contains("not both"), "{}", checked.stderr);
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);

    let checked = stand_ins.check_with("remote", "", &[image]);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("DOUBLE_CARGO_CONFIG")
            && checked.stderr.contains("DOUBLE_INPUT_CACHE"),
        "{}",
        checked.stderr
    );
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
}

fn provisioning_needs_a_local_toolchain_image(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let config = ("DOUBLE_CARGO_CONFIG", settings.as_os_str());
    let checked = stand_ins.check_with("remote", "", &[config]);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(checked.stderr.contains(TOOLCHAIN), "{}", checked.stderr);
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);

    let absent = (TOOLCHAIN, OsStr::new(ABSENT));
    let checked = stand_ins.check_with("remote", "", &[absent, config]);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(checked.stderr.contains(ABSENT), "{}", checked.stderr);
    assert!(
        checked.starting(&["pull"]).is_empty() && checked.starting(&["run"]).is_empty(),
        "{:?}",
        checked.commands
    );
}

/// Runs each provisioning step the check gives the engine, with stand-ins that record the
/// network source each tool would reach, and checks that every step reaches only the image's
/// package repository and the configured crate source.
fn provisioning_reaches_only_the_configured_sources(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let settings = stand_ins.settings();
    let checked = stand_ins.check_scripts(&dir, &[("DOUBLE_CARGO_CONFIG", settings.as_os_str())]);
    let text = fs::read_to_string(dir.join("sources")).unwrap_or_default();
    let reached: Vec<(&str, &str)> = text
        .lines()
        .map(|line| line.split_once('\t').unwrap())
        .collect();
    let elsewhere: Vec<_> = reached
        .iter()
        .filter(|(_, source)| ![OS_REPOSITORY, CONFIGURED].contains(source))
        .collect();
    assert!(
        elsewhere.is_empty(),
        "provisioning reaches sources other than the configured ones: {elsewhere:?}"
    );
    for (step, source) in [
        ("system", OS_REPOSITORY),
        ("engine-client", OS_REPOSITORY),
        ("crates", CONFIGURED),
    ] {
        assert!(
            reached.contains(&(step, source)),
            "{step} didn't reach {source}: {reached:?}\n{}",
            checked.stderr
        );
    }
    checked.reached_the_harness();
    let _ = fs::remove_dir_all(&dir);
}

/// When Git can't list the committed tree, provisioning stops with that cause before it gives any
/// file a mode, and the check commits no image and starts no cargo container.
fn a_failed_listing_of_the_committed_files_stops_provisioning(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let settings = stand_ins.settings();
    let checked = stand_ins.check_scripts(
        &dir,
        &[
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (engine::LISTING_FAILS, OsStr::new("1")),
        ],
    );
    assert_ne!(checked.code, Some(0), "{}", checked.stderr);
    for said in [
        "fatal: stand-in listing failure",
        "Git couldn't list the files of the committed tree",
    ] {
        assert!(checked.stderr.contains(said), "{}", checked.stderr);
    }
    assert!(
        checked.starting(&["commit"]).is_empty() && checked.containers().is_empty(),
        "{:?}",
        checked.commands
    );
    let _ = fs::remove_dir_all(&dir);
}

/// The image tag names the provisioning inputs, the toolchain image, the committed tree, and the
/// package source, and the run's ID: two runs with the same inputs share the name and differ in
/// the ID, and another package source gives another name.
fn the_image_tag_follows_the_provisioning_inputs(stand_ins: &StandIns) {
    let tag = |checked: &Checked| {
        checked.reached_the_harness();
        let tag = checked.starting(&["commit"])[0].last().unwrap().clone();
        let (name, id) = tag.rsplit_once(':').unwrap();
        (name.to_owned(), id.to_owned())
    };
    let first = tag(&stand_ins.check("remote", ""));
    let second = tag(&stand_ins.check("remote", ""));
    assert_eq!(first.0, second.0);
    assert_ne!(first.1, second.1);
    let other = stand_ins.dir.path("other.toml");
    fs::write(
        &other,
        "[source.crates-io]\nreplace-with = \"other\"\n\n[source.other]\n\
         registry = \"sparse+https://other.example.test/index/\"\n",
    )
    .unwrap();
    let elsewhere = tag(&stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", other.as_os_str()),
        ],
    ));
    assert_ne!(first.0, elsewhere.0);
}

/// A fresh stand-in container folder, with the tool stand-ins.
fn scripted(stand_ins: &StandIns) -> PathBuf {
    let dir = stand_ins.dir.path("container");
    let _ = fs::remove_dir_all(&dir);
    let stubs = dir.join("stubs");
    fs::create_dir_all(&stubs).unwrap();
    fs::create_dir_all(dir.join("home")).unwrap();
    let common = "#!/usr/bin/env bash\n\
        record() { printf '%s\\t%s\\n' \"$STEP\" \"$1\" >> \"$SOURCES\"; \
        printf 'reached %s\\n' \"$1\" >&2; }\n\
        host() { local u=${1#*://}; printf '%s' \"${u%%/*}\"; }\n";
    for (tool, body) in TOOLS {
        let stub = stubs.join(tool);
        executable::write_executable(&stub, &format!("{common}{body}\n"));
    }
    dir
}

/// Fills an input cache at `$2` for the worktree at `$1` as `cargo xtask input-cache` does,
/// with a stand-in package for the remote engine client and one for the system packages, under
/// the key that `fill-system` gives them: the full package list, with no `PORTAL` setting.
const FILL: &str = r#"
posix() { cygpath -u "$1" 2>/dev/null || printf '%s' "$1"; }
root=$(posix "$1") filled=$(posix "$2")
cd "$root"
source xtask/ci/provision.sh
cache=$filled
key=$(system_key)
mkdir -p "$cache/system" "$cache/sha256"
for file in podman-remote-0.rpm system-0.rpm; do
    printf 'stand-in %s\n' "$file" > "$cache/new"
    sum=$(sha256sum < "$cache/new")
    sum=${sum%% *}
    mv "$cache/new" "$cache/sha256/$sum"
    printf '%s %s\n' "$sum" "$file" >> "$cache/system/$key"
done
"#;

/// With an input cache, the system step installs the remote engine client from the cache with
/// every repository off, and no step reaches the image's package repository. The crates step
/// still names the first locked crate the cache lacks, with the status the check parks on.
fn the_engine_client_installs_from_the_input_cache(stand_ins: &StandIns) {
    let (dir, checked) = stand_in_archives(stand_ins);
    let reached = fs::read_to_string(dir.join("sources")).unwrap_or_default();
    assert!(
        reached.is_empty(),
        "with an input cache, provisioning reaches {reached}"
    );
    installed_then_refused(&dir, &checked);
    let _ = fs::remove_dir_all(&dir);
    let cache = engine_cache(stand_ins);
    fill(&stand_ins.root, &cache, &[0], Lacks::Nothing);
    let (code, stderr, _) = crates_step_from(stand_ins, &stand_ins.root, (None, None), &cache);
    let first = &locked_crates(&stand_ins.root)[0].0;
    assert_eq!(
        code,
        Some(69),
        "classification: the crates step no longer ends with the status the check parks on: \
         {stderr}"
    );
    assert!(
        stderr.contains(&format!("The input cache lacks crate {first}.")),
        "identity: the crates step doesn't name the crate the cache lacks: {stderr}"
    );
}

/// Runs the check with each provisioning step run in a stand-in container and an input cache on
/// the engine's host that holds the system packages and an archive with stand-in content for each
/// locked crate. Returns the container's folder and what the check did.
fn stand_in_archives(stand_ins: &StandIns) -> (PathBuf, Checked) {
    let dir = scripted(stand_ins);
    fill(
        &stand_ins.root,
        &engine_cache(stand_ins),
        &[],
        Lacks::Nothing,
    );
    let checked = stand_ins.check_cached(&stand_ins.root, Some(&dir), &[]);
    (dir, checked)
}

/// Asserts that the system step installed the remote engine client from the cache, and that the
/// crates step, which runs last, then refused the first crate archive, whose content is a
/// stand-in's, for its checksum, which parks the check.
fn installed_then_refused(dir: &Path, checked: &Checked) {
    let installed = fs::read_to_string(dir.join("sources.installed")).unwrap_or_default();
    assert!(
        installed
            .lines()
            .any(|line| line == "system\tpodman-remote-0.rpm"),
        "the client isn't installed from the cache: {installed:?}\n{}",
        checked.stderr
    );
    assert_eq!(checked.code, Some(6), "classification: {}", checked.stderr);
    assert!(
        checked
            .stderr
            .contains("doesn't match the checksum in Cargo.lock"),
        "identity: the crates step didn't refuse the archive for its checksum: {}",
        checked.stderr
    );
}

/// The provisioning commands that follow a preflight that passed, in their order, as [`is`]
/// reads each.
const ORDER: [&str; 6] = [
    "rustc",
    "detach",
    "system",
    "engine-client",
    "crates",
    "commit",
];

/// Whether `args` is the provisioning command `step` of [`ORDER`].
fn is(args: &[String], step: &str) -> bool {
    match step {
        "rustc" => args.ends_with(&["rustc".to_owned(), "--version".to_owned()]),
        "detach" => args.starts_with(&["run", "--pull=never", "--detach"].map(str::to_owned)),
        "commit" => args[0] == "commit",
        _ => {
            args[0] == "exec"
                && args.iter().any(|arg| arg.ends_with("provision.sh"))
                && args.iter().any(|arg| arg == step)
        }
    }
}

/// Whether `args` mounts the input cache.
fn mounts_cache(args: &[String]) -> bool {
    options(args, "--volume")
        .iter()
        .any(|volume| volume.contains(":/input-cache"))
}

impl Checked {
    /// Where the check first read the input cache, after asserting that only the engine's
    /// description, its socket, and image inspections came before, so not the rustc probe, and
    /// that each preflight container has no network, removes itself, mounts the cache read-only,
    /// and carries the run's label.
    fn preflight(&self) -> usize {
        let Some(first) = self.commands.iter().position(|args| mounts_cache(args)) else {
            panic!(
                "ordering: no command mounts the input cache: {:?}\n{}",
                self.commands, self.stderr
            );
        };
        let before: Vec<_> = self.commands[..first]
            .iter()
            .filter(|args| !["info", "system", "image"].contains(&args[0].as_str()))
            .collect();
        assert!(
            before.is_empty(),
            "ordering: {before:?} ran before the input cache was first read\n{}",
            self.stderr
        );
        let id = self
            .stderr
            .lines()
            .find_map(|line| line.strip_prefix("Build image run ID: "))
            .unwrap_or_default();
        for args in self
            .commands
            .iter()
            .filter(|a| mounts_cache(a) && !is(a, "detach"))
        {
            let isolated = ["--rm", "--network=none"]
                .iter()
                .all(|flag| args.iter().any(|arg| arg == flag))
                && options(args, "--volume")
                    .iter()
                    .filter(|volume| volume.contains(":/input-cache"))
                    .all(|volume| volume.ends_with(":/input-cache:ro"));
            assert!(
                isolated,
                "isolation: the preflight isn't an offline container that removes itself and \
                 mounts the cache read-only: {args:?}"
            );
            assert_eq!(
                options(args, "--label"),
                [format!("{LABEL}={id}")],
                "identity: the preflight doesn't carry the run's label: {args:?}"
            );
        }
        first
    }

    /// Asserts that only preflight containers and cleanup followed the preflight at `at`: no
    /// rustc probe, provisioning container, provisioning step, copy, commit, or cargo container.
    fn stopped_at(&self, at: usize) {
        let later: Vec<_> = self.commands[at + 1..]
            .iter()
            .filter(|args| {
                let cleanup = ["rm", "rmi"].contains(&args[0].as_str())
                    || matches!(
                        args.get(1).map(String::as_str),
                        Some("rm" | "inspect" | "exists")
                    );
                !(cleanup || mounts_cache(args) && !is(args, "detach"))
            })
            .collect();
        assert!(
            later.is_empty(),
            "ordering: {later:?} ran after the preflight failed\n{}",
            self.stderr
        );
    }

    /// Asserts that each of `steps` of [`ORDER`] first ran after the one before it, and the
    /// first after the preflight.
    fn ran_in_order(&self, steps: &[&str]) {
        let mut after = ("the preflight", self.preflight());
        for &step in steps {
            let at = self.commands.iter().position(|args| is(args, step));
            let Some(at) = at.filter(|at| *at > after.1) else {
                panic!(
                    "ordering: {step} didn't run after {}: {:?}\n{}",
                    after.0, self.commands, self.stderr
                );
            };
            after = (step, at);
        }
    }
}

/// What a filled input cache lacks of the system packages.
#[derive(Clone, Copy)]
enum Lacks {
    Nothing,
    /// The list of system packages under this image's key.
    List,
    /// The remote engine client's package, which the list names.
    Client,
}

/// Empties the stand-in engine's host and leaves nothing at the path on the checker of the input
/// cache that [`StandIns::check_cached`] names. Returns where that host keeps the cache.
fn engine_cache(stand_ins: &StandIns) -> PathBuf {
    let path = stand_ins.dir.path("input-cache");
    let _ = fs::remove_dir_all(&path);
    let host = fresh(stand_ins, "engine-host");
    engine_path(Some(&host), &path.to_string_lossy())
}

/// The text of `file` in the commit the worktree at `root` has checked out.
fn committed(root: &Path, file: &str) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args(["show", &format!("HEAD:{file}")])
        .output()
        .unwrap();
    assert!(out.status.success(), "fixture: git show HEAD:{file}");
    String::from_utf8(out.stdout).unwrap()
}

/// The crates with a checksum that the committed `Cargo.lock` of the worktree at `root` pins, in
/// its order, each as `name version` and its checksum.
fn locked_crates(root: &Path) -> Vec<(String, String)> {
    let (mut name, mut crates) = (String::new(), Vec::new());
    for line in committed(root, "Cargo.lock").lines() {
        let value = |key: &str| line.strip_prefix(key).map(|v| v.trim_end_matches('"'));
        if let Some(found) = value("name = \"") {
            found.clone_into(&mut name);
        } else if let Some(version) = value("version = \"") {
            name = format!("{name} {version}");
        } else if let Some(sum) = value("checksum = \"") {
            crates.push((name.clone(), sum.to_owned()));
        }
    }
    crates
}

/// Fills the input cache at `cache` for the worktree at `root`: the system packages as [`FILL`]
/// does, less what `lacks` says, and an archive with stand-in content for each crate that the
/// committed `Cargo.lock` pins, but those at the places in it that `gaps` gives. Returns the key
/// of the system package list.
fn fill(root: &Path, cache: &Path, gaps: &[usize], lacks: Lacks) -> String {
    let _ = fs::remove_dir_all(cache);
    let filled = Command::new(bash())
        .args(["-c", FILL, "fill"])
        .arg(root)
        .arg(cache)
        .env_remove("PORTAL")
        .env_remove("CI_TASK")
        .status();
    assert!(filled.unwrap().success(), "fixture: FILL failed");
    let key = fs::read_dir(cache.join("system")).unwrap().next().unwrap();
    let list = key.unwrap().path();
    match lacks {
        Lacks::Nothing => {}
        Lacks::List => fs::remove_file(&list).unwrap(),
        Lacks::Client => {
            let text = fs::read_to_string(&list).unwrap();
            let sum = text
                .lines()
                .find_map(|line| line.strip_suffix(" podman-remote-0.rpm"));
            fs::remove_file(cache.join("sha256").join(sum.unwrap())).unwrap();
        }
    }
    for (at, (_, sum)) in locked_crates(root).iter().enumerate() {
        if !gaps.contains(&at) {
            fs::write(cache.join("sha256").join(sum), "stand-in crate archive\n").unwrap();
        }
    }
    list.file_name().unwrap().to_string_lossy().into_owned()
}

/// Where `text` names `needle` whole, not as the start of a longer name or version.
fn whole(text: &str, needle: &str) -> Vec<usize> {
    text.match_indices(needle)
        .map(|(at, _)| at)
        .filter(|at| {
            let after = &text[at + needle.len()..];
            !after.starts_with(|c: char| c.is_alphanumeric() || "-+_".contains(c))
                && !after
                    .strip_prefix('.')
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect()
}

/// Commits everything in the repository at `repo`.
fn commit_all(repo: &Path, message: &str) {
    for args in [
        &["add", "--all"][..],
        &["-c", "user.name=test", "-c", "user.email=test@example.test"],
    ] {
        let mut command = Command::new("git");
        command.current_dir(repo).args(args);
        if args[0] == "-c" {
            command.args(["commit", "--quiet", "-m", message]);
        }
        assert!(command.status().unwrap().success(), "fixture: git {args:?}");
    }
}

/// When the engine's input cache lacks locked crates, the check names each once, in the lock
/// file's order, with the remedy, and parks before the rustc probe or any command that checks the
/// work, although a complete cache sits at the same path on the checker. Its message is the same
/// from one run to the next, and no preflight container is left.
fn a_missing_cached_crate_parks_before_any_check_command(stand_ins: &StandIns) {
    let crates = locked_crates(&stand_ins.root);
    let gaps = [0, crates.len() / 2, crates.len() - 1];
    fill(
        &stand_ins.root,
        &engine_cache(stand_ins),
        &gaps,
        Lacks::Nothing,
    );
    let decoy = stand_ins.dir.path("input-cache");
    fill(&stand_ins.root, &decoy, &[], Lacks::Nothing);
    let mut said = Vec::new();
    for _ in 0..2 {
        let checked = stand_ins.check_cached(&stand_ins.root, None, &[]);
        checked.stopped_at(checked.preflight());
        let kept = left(&stand_ins.dir.path("engine"), "container");
        assert!(kept.is_empty(), "cleanup: the containers {kept:?} are left");
        assert_eq!(checked.code, Some(6), "classification: {}", checked.stderr);
        assert_eq!(
            checked.stderr.matches("The input cache lacks").count(),
            1,
            "identity: the gaps aren't named in one message: {}",
            checked.stderr
        );
        let mut last = 0;
        for &gap in &gaps {
            let named = format!("crate {}", crates[gap].0);
            let at = whole(&checked.stderr, &named);
            assert!(
                at.len() == 1 && at[0] > last,
                "identity: {named} isn't named once, after the crate before it in Cargo.lock: {}",
                checked.stderr
            );
            last = at[0];
        }
        let hint = "cargo xtask input-cache <directory> crates";
        assert!(
            checked.stderr.contains(hint),
            "identity: {}",
            checked.stderr
        );
        let lines = checked.stderr.lines();
        said.push(
            lines
                .filter(|l| l.contains("crate "))
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
    assert_eq!(
        said[0], said[1],
        "identity: the message changes between runs"
    );
    let _ = fs::remove_dir_all(&decoy);
}

/// An input cache that is complete on the engine's host passes the preflight although nothing is
/// at its path on the checker, and provisioning then runs in the order it runs without one.
fn a_complete_engine_cache_proceeds_though_the_checker_sees_none(stand_ins: &StandIns) {
    fill(
        &stand_ins.root,
        &engine_cache(stand_ins),
        &[],
        Lacks::Nothing,
    );
    assert!(!stand_ins.dir.path("input-cache").exists(), "fixture");
    let checked = stand_ins.check_cached(&stand_ins.root, None, &[]);
    checked.ran_in_order(&ORDER);
    checked.reached_the_harness();
}

/// When the engine's input cache lacks the system package list under this image's key, or the
/// remote engine client's package that the list names, the check names what it lacks and parks
/// before the rustc probe or any provisioning step.
fn a_missing_engine_client_inventory_parks_before_any_check_command(stand_ins: &StandIns) {
    for lacks in [Lacks::List, Lacks::Client] {
        let key = fill(&stand_ins.root, &engine_cache(stand_ins), &[], lacks);
        let checked = stand_ins.check_cached(&stand_ins.root, None, &[]);
        checked.stopped_at(checked.preflight());
        assert_eq!(checked.code, Some(6), "classification: {}", checked.stderr);
        let named = match lacks {
            Lacks::Client => vec!["system package podman-remote-0.rpm".to_owned()],
            _ => vec![key, "The cache holds: none".to_owned()],
        };
        for text in named {
            assert!(
                checked.stderr.contains(&text),
                "identity: the message doesn't name {text:?}: {}",
                checked.stderr
            );
        }
    }
}

/// The preflight reads the lock file that the commit holds, not the worktree's: an uncommitted
/// crate the cache lacks doesn't stop provisioning, and a committed one is named before the probe.
fn the_preflight_reads_the_committed_lock_file(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "committed-lock");
    for file in ["xtask/ci/provision.sh", "xtask/ci/prepare.sh", "Cargo.lock"] {
        fs::write(repo.join(file), committed(&stand_ins.root, file)).unwrap();
    }
    commit_all(&repo, "lock");
    fill(&repo, &engine_cache(stand_ins), &[], Lacks::Nothing);
    let lock = committed(&repo, "Cargo.lock");
    let with = |name: &str| {
        format!(
            "{lock}\n[[package]]\nname = \"{name}\"\nversion = \"9.9.9\"\n\
             source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
             checksum = \"{}\"\n",
            "ab".repeat(32)
        )
    };
    fs::write(repo.join("Cargo.lock"), with("uncommitted-crate")).unwrap();
    let checked = stand_ins.check_cached(&repo, None, &[]);
    checked.ran_in_order(&ORDER[..2]);
    assert!(
        !checked.stderr.contains("uncommitted-crate"),
        "identity: the preflight read the worktree's lock file: {}",
        checked.stderr
    );
    fs::write(repo.join("Cargo.lock"), with("committed-crate")).unwrap();
    commit_all(&repo, "a crate the cache lacks");
    let checked = stand_ins.check_cached(&repo, None, &[]);
    checked.stopped_at(checked.preflight());
    assert_eq!(checked.code, Some(6), "classification: {}", checked.stderr);
    assert_eq!(
        whole(&checked.stderr, "crate committed-crate 9.9.9").len(),
        1,
        "identity: {}",
        checked.stderr
    );
}

/// With a complete input cache, a later provisioning step's failure keeps the kind its cause
/// gives it: a cache gap the crates step finds parks the check, a stale lock file fails it, and
/// an engine it can't reach parks it. Each comes after the preflight, the probe, and the steps
/// before the crates step.
fn later_provisioning_failures_keep_their_classification(stand_ins: &StandIns) {
    fill(
        &stand_ins.root,
        &engine_cache(stand_ins),
        &[],
        Lacks::Nothing,
    );
    for (said, code) in [
        ("The input cache lacks crate diffy 0.5.2.", 6),
        (
            "error: the lock file /build/Cargo.lock needs to be updated but --locked was passed",
            2,
        ),
        ("Error: Cannot connect to Podman", 6),
    ] {
        let failing = [(CRATES_FAIL, OsStr::new(said))];
        let checked = stand_ins.check_cached(&stand_ins.root, None, &failing);
        checked.ran_in_order(&ORDER[..5]);
        assert_eq!(
            checked.code,
            Some(code),
            "classification: {said}: {}",
            checked.stderr
        );
        assert!(checked.stderr.contains(said), "{}", checked.stderr);
    }
}

/// Crate archives that are all there pass the preflight, which checks only that each locked input
/// is there, and the crates step still refuses one that doesn't match its checksum in Cargo.lock.
fn an_archive_that_fails_its_checksum_is_still_refused(stand_ins: &StandIns) {
    let (dir, checked) = stand_in_archives(stand_ins);
    checked.ran_in_order(&ORDER[..5]);
    installed_then_refused(&dir, &checked);
    let _ = fs::remove_dir_all(&dir);
}

/// The registry crates that the oversized lock file adds, `oversized-0000` to `oversized-0599` at
/// 0.1.0, each with its checksum.
fn oversized_crates() -> Vec<(String, String)> {
    (0..600)
        .map(|i| (format!("oversized-{i:04}"), format!("{i:064x}")))
        .collect()
}

/// A committed lock file too large for a command's arguments still reaches the preflight, on its
/// standard input: one offline preflight reads the cache after the image is inspected, carries
/// none of the lock file in its arguments, names the two crates the cache lacks once each, in the
/// lock file's order, with the remedy, and parks the check before the rustc probe.
fn an_oversized_committed_input_still_runs_the_preflight(stand_ins: &StandIns) {
    use std::fmt::Write as _;

    let repo = scratch_repo(stand_ins, "oversized-input");
    for file in ["xtask/ci/provision.sh", "xtask/ci/prepare.sh"] {
        fs::write(repo.join(file), committed(&stand_ins.root, file)).unwrap();
    }
    let crates = oversized_crates();
    let mut lock = committed(&stand_ins.root, "Cargo.lock");
    for (name, sum) in &crates {
        write!(
            lock,
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n\
             source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
             checksum = \"{sum}\"\n"
        )
        .unwrap();
    }
    fs::write(repo.join("Cargo.lock"), lock).unwrap();
    commit_all(&repo, "oversized lock");
    let locked = locked_crates(&repo);
    let missing = ["oversized-0000 0.1.0", "oversized-0599 0.1.0"];
    let gaps: Vec<usize> = missing
        .iter()
        .map(|wanted| {
            let found = locked
                .iter()
                .position(|(named, _)| named.as_str() == *wanted);
            found.unwrap()
        })
        .collect();
    fill(&repo, &engine_cache(stand_ins), &gaps, Lacks::Nothing);

    let checked = stand_ins.check_cached(&repo, None, &[]);
    let at = checked.preflight();
    checked.stopped_at(at);
    let reads = checked
        .commands
        .iter()
        .filter(|args| mounts_cache(args))
        .count();
    let inspected = checked.commands[..at]
        .iter()
        .any(|args| args.starts_with(&["image".to_owned(), "inspect".to_owned()]));
    assert!(
        reads == 1 && inspected,
        "ordering: the input cache isn't read by one preflight after the image is inspected: {:?}",
        checked.commands
    );
    let preflight = &checked.commands[at];
    let cache = format!(
        "{}:/input-cache:ro",
        stand_ins.dir.path("input-cache").display()
    );
    let other_mounts = preflight.iter().any(|arg| {
        ["-v", "--mount"].contains(&arg.as_str())
            || ["-v=", "--volume=", "--mount="]
                .iter()
                .any(|form| arg.starts_with(*form))
    });
    assert!(
        preflight.iter().any(|arg| arg == "--interactive")
            && options(preflight, "--volume") == [cache]
            && !other_mounts,
        "transport: the preflight doesn't read its standard input with the input cache as its \
         one read-only mount: {preflight:?}"
    );
    let kept = left(&stand_ins.dir.path("engine"), "container");
    assert!(kept.is_empty(), "cleanup: the containers {kept:?} are left");
    assert_oversized_stdin(stand_ins, &crates, preflight);
    assert_oversized_missing(&checked, missing);
}

fn assert_oversized_stdin(stand_ins: &StandIns, crates: &[(String, String)], preflight: &[String]) {
    let length: usize = preflight.iter().map(|arg| arg.len() + 1).sum();
    let carried = crates
        .iter()
        .flat_map(|(name, sum)| [name, sum])
        .filter(|needle| preflight.iter().any(|arg| arg.contains(needle.as_str())))
        .count();
    assert!(
        length < 8192 && carried == 0,
        "transport: the preflight's {length} bytes of arguments carry {carried} of the oversized \
         crates' names and checksums"
    );
    let recorded = stand_ins
        .dir
        .path("engine")
        .join("record")
        .join("preflight_input");
    let input = fs::read(&recorded)
        .unwrap_or_else(|e| panic!("transport: the preflight got no standard input: {e}"));
    let text = String::from_utf8_lossy(&input);
    let lost = crates
        .iter()
        .filter(|(_, sum)| !text.contains(sum.as_str()))
        .count();
    assert!(
        input.len() > 32767 && lost == 0,
        "transport: the preflight's {} bytes of standard input lack {lost} of the oversized \
         crates' checksums",
        input.len()
    );
}

fn assert_oversized_missing(checked: &Checked, missing: [&str; 2]) {
    assert_eq!(checked.code, Some(6), "classification: {}", checked.stderr);
    assert!(
        !checked.stderr.contains("usage: acceptance"),
        "transport: the preflight printed its usage: {}",
        checked.stderr
    );
    let lacks: Vec<usize> = checked
        .stderr
        .match_indices("The input cache lacks")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        lacks.len(),
        1,
        "identity: the gaps aren't named in one message: {}",
        checked.stderr
    );
    let mut last = lacks[0];
    for wanted in missing {
        let found = whole(&checked.stderr, &format!("crate {wanted}"));
        assert!(
            found.len() == 1 && found[0] > last,
            "identity: crate {wanted} isn't named once in the message, after the crate before it \
             in Cargo.lock: {}",
            checked.stderr
        );
        last = found[0];
    }
    let hint = "cargo xtask input-cache <directory> crates";
    assert!(
        checked.stderr.matches("crate oversized-").count() == 2
            && checked.stderr[lacks[0]..].contains(hint),
        "identity: the message names other oversized crates or gives no remedy: {}",
        checked.stderr
    );
}

/// Each run of the check has its own run ID, and the check removes no resource whose label
/// names another run: the stand-in engine reports another client's label on each resource, as
/// the engine would if two clients' names collided.
fn a_client_never_removes_another_clients_resources(stand_ins: &StandIns) {
    let first = labelled(&stand_ins.check("remote", ""));
    let second = labelled(&stand_ins.check("remote", ""));
    assert_ne!(first, second);
    assert_eq!(
        first.split_once('-').unwrap().0,
        second.split_once('-').unwrap().0
    );
    let settings = stand_ins.settings();
    let checked = stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (OWNER, OsStr::new(&first)),
        ],
    );
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("ownership label mismatch"),
        "{}",
        checked.stderr
    );
    let removals: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| {
            ["rm", "rmi"].contains(&args[0].as_str())
                || args.get(1).is_some_and(|word| word == "rm")
        })
        .collect();
    assert!(removals.is_empty(), "{removals:?}");
    let left = fs::read_dir(stand_ins.dir.path("engine").join("container")).unwrap();
    assert_eq!(left.count(), 1, "the other client's container is gone");
}

/// A repository at `name` in the scratch folder that commits the stand-in pins.
fn scratch_repo(stand_ins: &StandIns, name: &str) -> PathBuf {
    let repo = stand_ins.dir.path(name);
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(repo.join("xtask/ci")).unwrap();
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    fs::write(repo.join(".gitattributes"), "* text=auto\n").unwrap();
    fs::write(repo.join("schema.json"), "{\n}\n").unwrap();
    fs::write(repo.join("xtask/ci/azure-linux-image"), format!("{base}\n")).unwrap();
    fs::write(
        repo.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = \"{channel}\"\n"),
    )
    .unwrap();
    let init = Command::new("git")
        .current_dir(&repo)
        .args(["init", "--quiet"])
        .status();
    assert!(init.unwrap().success());
    commit_all(&repo, "pins");
    repo
}

fn the_build_image_gets_lf_even_when_the_host_uses_crlf(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "line-endings");
    let checked = stand_ins.check_in(
        &repo,
        &[
            ("GIT_CONFIG_COUNT", OsStr::new("1")),
            ("GIT_CONFIG_KEY_0", OsStr::new("core.eol")),
            ("GIT_CONFIG_VALUE_0", OsStr::new("crlf")),
        ],
    );
    assert_eq!(checked.starting(&["commit"]).len(), 1, "{}", checked.stderr);
    let copied = stand_ins.dir.path("engine/record/schema");
    assert_eq!(fs::read(copied).unwrap(), b"{\n}\n");
}

/// Makes `link` a symbolic link, or on Windows a junction, to the directory `to`.
fn link(to: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(not(unix))]
    assert!(
        Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(to)
            .output()
            .unwrap()
            .status
            .success()
    );
}

/// The check refuses run storage that a link sends outside the worktree, before any engine
/// command, and creates nothing where the link points.
fn redirected_run_storage_is_rejected(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "redirected");
    let elsewhere = stand_ins.dir.path("elsewhere");
    let _ = fs::remove_dir_all(&elsewhere);
    fs::create_dir_all(&elsewhere).unwrap();
    link(&elsewhere, &repo.join("target"));
    let checked = stand_ins.check_in(&repo, &[]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("worktree-local"),
        "{}",
        checked.stderr
    );
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
    assert!(!elsewhere.join("hermetic").exists());
    unlink(&repo.join("target"));
}

/// Removes the link that [`link`] made, which is a file on Unix and a directory on Windows.
fn unlink(link: &Path) {
    #[cfg(unix)]
    fs::remove_file(link).unwrap();
    #[cfg(not(unix))]
    fs::remove_dir(link).unwrap();
}

/// The check compares the toolchain image with the pins of the committed `HEAD` it provisions,
/// and an uncommitted pin reaches no engine command.
fn the_committed_pins_are_checked_not_the_worktree(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "dirty");
    let dirty = "example.test/dirty-pin:1";
    fs::write(
        repo.join("xtask/ci/azure-linux-image"),
        format!("{dirty}\n"),
    )
    .unwrap();
    let checked = stand_ins.check_in(&repo, &[]);
    let provision = checked.starting(&["run", "--pull=never", "--detach"]);
    assert_eq!(provision.len(), 1, "{}", checked.stderr);
    assert!(
        !checked.commands.iter().flatten().any(|a| a.contains(dirty)),
        "{:?}",
        checked.commands
    );

    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let built = format!("{dirty}\t{channel}");
    let checked = stand_ins.check_in(&repo, &[(PINS, OsStr::new(&built))]);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(checked.stderr.contains(base), "{}", checked.stderr);
    assert!(
        checked.starting(&["run"]).is_empty(),
        "{:?}",
        checked.commands
    );
}

/// A suite with addresses whose tools image the operator hasn't approved is refused before the
/// build image is provisioned, so the refusal starts no container and runs no engine command.
fn unapproved_address_setup_provisions_nothing(stand_ins: &StandIns) {
    let pass = fs::read_to_string(&stand_ins.suite).unwrap();
    let pack = stand_ins.suite.with_file_name("pass-pack.json");
    let suite = stand_ins.dir.path("addresses.toml");
    let text = pass
        .replace(
            "pack = \"pass-pack.json\"",
            &format!("pack = '{}'", pack.display()),
        )
        .replace(
            "tools = \"localhost/acceptance-check-tools\"",
            &format!(
                "tools = \"localhost/acceptance-check-tools@sha256:{}\"",
                "0".repeat(64)
            ),
        )
        .replace(
            "ready_seconds",
            "addresses = [\"169.254.169.254/32\"]\nready_seconds",
        );
    fs::write(&suite, text).unwrap();
    let settings = stand_ins.settings();
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command
        .env(ENGINE, "remote")
        .env(SERVICE, "")
        .env_remove("ACCEPTANCE_TOOLS_IMAGE");
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.run_suite(command, &vars, &suite, OsStr::new("-"));
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("ACCEPTANCE_TOOLS_IMAGE"),
        "{}",
        checked.stderr
    );
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
}

/// Runs the check with the stand-in toolchain image and `vars`, and returns what it printed and
/// ran, after asserting it failed before provisioning and ran nothing but the `rustc` check.
fn rejected(stand_ins: &StandIns, vars: &[(&str, &OsStr)]) -> Checked {
    let checked = stand_ins.check_in(&stand_ins.root, vars);
    assert_eq!(checked.code, Some(6), "{}", checked.stderr);
    assert!(
        checked.stderr.contains(STAND_IN_IMAGE) || checked.stderr.contains("base image"),
        "{}",
        checked.stderr
    );
    let ran: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| args[0] == "run" || args[0] == "pull" || args[0] == "commit")
        .filter(|args| !args.ends_with(&["rustc".to_owned(), "--version".to_owned()]))
        .collect();
    assert!(ran.is_empty(), "{ran:?}");
    checked
}

/// An image with no labels is accepted when its layers begin with the pinned base image's and
/// its `rustc`, run with no network and no pull, reports the pinned toolchain.
fn an_unlabelled_image_with_the_pinned_facts_is_accepted(stand_ins: &StandIns) {
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    assert_eq!(checked.starting(&["image", "inspect", base]).len(), 1);
    let rustc = checked.starting(&["run", "--pull=never", "--rm", "--network=none"]);
    assert_eq!(rustc.len(), 1, "{:?}", checked.commands);
    assert!(
        rustc[0].ends_with(&[CHECKED, "rustc", "--version"].map(str::to_owned)),
        "{:?}",
        rustc[0]
    );
    assert!(
        options(rustc[0], "--env").contains(&format!("RUSTUP_TOOLCHAIN={channel}")),
        "{:?}",
        rustc[0]
    );
    labelled(&checked);
}

/// Labels that claim the pins don't make an image whose layers don't begin with the pinned
/// base image's acceptable.
fn a_labelled_image_on_another_base_is_rejected(stand_ins: &StandIns) {
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (LAYERS, OsStr::new("sha256:other-base,sha256:toolchain")),
        ],
    );
    assert!(checked.stderr.contains("layers"), "{}", checked.stderr);
}

/// Labels that claim the pins don't make an image whose `rustc` reports another version
/// acceptable.
fn a_labelled_image_with_another_rustc_is_rejected(stand_ins: &StandIns) {
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let other = format!("{base}\t1.0.0");
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (PINS, OsStr::new(&other)),
        ],
    );
    assert!(
        checked.stderr.contains("rustc 1.0.0") && checked.stderr.contains(channel),
        "{}",
        checked.stderr
    );
}

/// When the pinned base image isn't on the machine, the check pulls nothing and names it.
fn a_missing_base_image_fails_with_its_name(stand_ins: &StandIns) {
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let other = format!("example.test/other-base:1\t{channel}");
    let checked = rejected(
        stand_ins,
        &[
            (LABELS, OsStr::new(&stand_ins.pins)),
            (PINS, OsStr::new(&other)),
        ],
    );
    assert!(
        checked.stderr.contains(base) && checked.stderr.contains("isn't on this machine"),
        "{}",
        checked.stderr
    );
}

/// A successful provisioning keeps a log, beside the report, of each provisioning step's command
/// and output, which names every source the step reached, and the report names the log. The
/// suite's one untraced scenario ends the check with a report before any client runs.
fn the_provisioning_log_keeps_each_steps_output(stand_ins: &StandIns) {
    let dir = scripted(stand_ins);
    let suite = untraced(stand_ins);
    let kept = fresh(stand_ins, "kept");
    let report = kept.join("report.json");
    let settings = stand_ins.settings();
    let bash = bash();
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command.env(ENGINE, "remote").env(SERVICE, "");
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        (SCRIPTS, dir.as_os_str()),
        (BASH, bash.as_os_str()),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.run_suite(command, &vars, &suite, report.as_os_str());
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    let log = kept_log(&report, &kept);
    let text = fs::read_to_string(&log).unwrap();
    let steps: Vec<&str> = text.split("\n$ ").collect();
    for (step, source) in [
        ("system", OS_REPOSITORY),
        ("engine-client", OS_REPOSITORY),
        ("crates", CONFIGURED),
    ] {
        let named = format!("provision.sh\" \"{step}\"");
        assert!(
            steps.iter().any(|section| section.contains(&named)
                && section.contains(&format!("reached {source}"))),
            "the log has no output of {step}:\n{text}"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// The standard library has Unix sockets and file modes only on Unix, so only there can a local
/// engine's live socket be stood in, or a copy lose its modes. Elsewhere the remote engine's
/// socket, which the first test reuses, is the reuse there is.
#[cfg(unix)]
fn unix_only() -> Vec<Test> {
    tests![
        a_local_engine_serving_its_socket_is_reused,
        a_long_temporary_folder_still_gets_a_short_service_socket,
        provisioning_restores_the_committed_file_modes,
    ]
}

/// A host that records no file modes, such as Windows, copies the clone in with one mode for every
/// file. Provisioning gives each tracked file the mode its commit records, so a tracked script
/// runs in the image and a tracked file that isn't executable stays so, whatever the file creation
/// mask of the provisioning steps.
#[cfg(unix)]
fn provisioning_restores_the_committed_file_modes(stand_ins: &StandIns) {
    for copied in ["644", "755"] {
        let dir = scripted(stand_ins);
        let settings = stand_ins.settings();
        let checked = stand_ins.check_scripts(
            &dir,
            &[
                ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
                (engine::ONE_MODE, OsStr::new(copied)),
                (engine::UMASK, OsStr::new("077")),
            ],
        );
        let modes = fs::read_to_string(dir.join("modes"))
            .unwrap_or_else(|_| panic!("no image was committed:\n{}", checked.stderr));
        assert_eq!(
            modes, ".githooks/pre-commit\t755\nxtask/ci/provision.sh\t644\n",
            "copied with mode {copied}:\n{}",
            checked.stderr
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(not(unix))]
fn unix_only() -> Vec<Test> {
    Vec::new()
}

/// macOS binds a Unix socket path of at most 103 bytes, and its temporary folder is already long.
#[cfg(unix)]
fn a_long_temporary_folder_still_gets_a_short_service_socket(stand_ins: &StandIns) {
    let long = fresh(stand_ins, &"long".repeat(25));
    let absent = stand_ins.dir.path("absent.sock");
    let settings = stand_ins.settings();
    let checked = stand_ins.check_with(
        &format!("local:{}", absent.display()),
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            ("TMPDIR", long.as_os_str()),
        ],
    );
    checked.reached_the_harness();
    let socket = checked.harness_socket();
    assert!(socket.len() < 104, "{socket}");
    let folder = Path::new(&socket).parent().unwrap();
    assert!(!folder.exists(), "{socket} outlived the check");
}

#[cfg(unix)]
fn a_local_engine_serving_its_socket_is_reused(stand_ins: &StandIns) {
    let live = stand_ins.dir.path("live.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&live).unwrap();
    let checked = stand_ins.check(&format!("local:{}", live.display()), "");
    checked.reached_the_harness();
    assert!(
        checked.starting(&["system", "service"]).is_empty(),
        "{:?}",
        checked.commands
    );
    assert_eq!(checked.harness_socket(), live.display().to_string());
}

/// A suite whose one untraced scenario ends the check with a report before any client runs.
fn untraced(stand_ins: &StandIns) -> PathBuf {
    let pass = fs::read_to_string(&stand_ins.suite).unwrap();
    let pack = stand_ins.suite.with_file_name("pass-pack.json");
    let suite = stand_ins.dir.path("untraced.toml");
    let text = pass
        .replace(
            "pack = \"pass-pack.json\"",
            &format!("pack = '{}'", pack.display()),
        )
        .replace("required = [", "required = [\"untraced\", ");
    fs::write(&suite, text).unwrap();
    suite
}

/// A new empty folder `name` in the scratch folder.
fn fresh(stand_ins: &StandIns, name: &str) -> PathBuf {
    let dir = stand_ins.dir.path(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The provisioning log the report at `report` names, after asserting that it is a log of its
/// run's own in the folder `kept`.
fn kept_log(report: &Path, kept: &Path) -> PathBuf {
    let report: Value = serde_json::from_str(&fs::read_to_string(report).unwrap()).unwrap();
    let log = PathBuf::from(report["provision_log"].as_str().unwrap());
    assert_eq!(log.parent(), Some(kept), "{report}");
    let name = log.file_name().unwrap().to_string_lossy();
    let id = report["run"].as_str().unwrap_or_default();
    assert!(
        name.starts_with("provision-") && name.ends_with(".log") && !name.contains(id)
            || id.is_empty(),
        "{report}"
    );
    log
}

/// Runs the check with the stand-in toolchain image and Cargo settings on the untraced suite, so
/// it writes the report at `report`, and returns what it printed and ran.
fn reported(stand_ins: &StandIns, report: &Path) -> Checked {
    let settings = stand_ins.settings();
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command.env(ENGINE, "remote").env(SERVICE, "");
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let suite = untraced(stand_ins);
    let checked = stand_ins.run_suite(command, &vars, &suite, report.as_os_str());
    assert_eq!(checked.code, Some(1), "{}", checked.stderr);
    checked
}

/// An uncommitted `rust-toolchain.toml` in the worktree the cargo commands run in doesn't choose
/// their toolchain: each cargo container gets the committed channel, with no automatic install.
fn the_cargo_commands_use_the_committed_rust_channel(stand_ins: &StandIns) {
    let repo = scratch_repo(stand_ins, "dirty-channel");
    fs::write(
        repo.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.0.0\"\n",
    )
    .unwrap();
    let checked = stand_ins.check_in(&repo, &[]);
    let containers = checked.containers();
    assert!(!containers.is_empty(), "{}", checked.stderr);
    let channel = stand_ins.pins.split_once('\t').unwrap().1;
    for args in containers {
        let env = options(args, "--env");
        assert!(
            env.contains(&format!("RUSTUP_TOOLCHAIN={channel}"))
                && env.contains(&"RUSTUP_AUTO_INSTALL=0".to_owned()),
            "the cargo container doesn't pin the committed channel: {args:?}"
        );
    }
}

/// A local build that moves the toolchain image's tag after the check verified it doesn't change
/// what is provisioned: the provisioning container starts from the image the facts were checked
/// on.
fn provisioning_starts_from_the_checked_image(stand_ins: &StandIns) {
    let settings = stand_ins.settings();
    let checked = stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (MOVE, OsStr::new("1")),
        ],
    );
    checked.reached_the_harness();
    let rustc = checked.starting(&["run", "--pull=never", "--rm", "--network=none"]);
    let probed = &rustc[0][rustc[0].len() - 3];
    let record = stand_ins.dir.path("engine").join("record");
    let started = fs::read_to_string(record.join("provisioned_from")).unwrap();
    assert_eq!(&started, probed, "{:?}", checked.commands);
    assert_eq!(started, CHECKED);
}

/// Two reports in one folder each name a provisioning log of their own, and the second run leaves
/// the first run's log as it was.
fn two_reports_in_one_folder_keep_their_own_logs(stand_ins: &StandIns) {
    let kept = fresh(stand_ins, "shared");
    let first = kept.join("acceptance.json");
    reported(stand_ins, &first);
    let first_log = kept_log(&first, &kept);
    let before = fs::read_to_string(&first_log).unwrap();
    let second = kept.join("replay.json");
    reported(stand_ins, &second);
    let second_log = kept_log(&second, &kept);
    assert_ne!(first_log, second_log);
    assert_eq!(fs::read_to_string(&first_log).unwrap(), before);
    assert!(fs::read_to_string(&second_log).unwrap().contains("$ "));
}

/// A replay whose setup the replay refuses reports setup status 2 and its reasons without any
/// engine command, so a build image is never provisioned for it.
fn a_refused_replay_setup_runs_no_engine_command(stand_ins: &StandIns) {
    let kept = fresh(stand_ins, "replay");
    let plan = kept.join("plan.json");
    fs::write(
        &plan,
        r#"{"setup": ["touch ~/.curlrc"], "demonstrations": ["echo $ENDPOINT"]}"#,
    )
    .unwrap();
    let report = kept.join("report.json");
    let settings = stand_ins.settings();
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command
        .env(ENGINE, "remote")
        .env(SERVICE, "")
        .arg("--replay")
        .arg(&plan);
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
    ];
    let checked = stand_ins.run_suite(command, &vars, &stand_ins.suite, report.as_os_str());
    assert_eq!(checked.code, Some(0), "{}", checked.stderr);
    assert!(checked.commands.is_empty(), "{:?}", checked.commands);
    let report: Value = serde_json::from_str(&fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(report["setup"]["status"], 2, "{report}");
    assert!(report.get("provision_log").is_none(), "{report}");
}

/// The provisioning log and standard error show the worktree's bind mounts and the engine socket
/// the cargo containers use, and the log records what cleanup removed.
fn the_log_shows_the_mounts_socket_and_cleanup(stand_ins: &StandIns) {
    let kept = fresh(stand_ins, "evidence");
    let report = kept.join("report.json");
    let checked = reported(stand_ins, &report);
    let text = fs::read_to_string(kept_log(&report, &kept)).unwrap();
    let root = stand_ins.root.display().to_string();
    for line in [
        format!("Worktree mount: {root} at "),
        "Run storage mount: ".to_owned(),
        format!("Engine socket: {REMOTE}, the remote engine's socket"),
        "The run harness runs: ".to_owned(),
        "The pack validator runs: ".to_owned(),
    ] {
        assert!(text.contains(&line), "the log lacks {line:?}:\n{text}");
        assert!(
            checked.stderr.contains(&line),
            "standard error lacks {line:?}:\n{}",
            checked.stderr
        );
    }
    let harness = text
        .lines()
        .find(|line| line.starts_with("The run harness runs: "))
        .unwrap();
    assert!(
        harness.contains(&format!("{REMOTE}:/run/podman/podman.sock")),
        "{harness}"
    );
    let tag = checked.starting(&["commit"])[0].last().unwrap().clone();
    let volume = checked.starting(&["volume", "create"])[0]
        .last()
        .unwrap()
        .clone();
    for line in [
        format!("cleanup: removed the image {tag}"),
        format!("cleanup: removed the volume {volume}"),
        "cleanup: removed the scratch folder ".to_owned(),
    ] {
        assert!(text.contains(&line), "the log lacks {line:?}:\n{text}");
    }
}

/// The provisioning log records the `rustc` probe's command, the version it reported, and its
/// exit status, the facts the check accepted the toolchain image on, and the target volume's
/// creation, as it records every other provisioning command.
fn the_log_records_the_toolchain_probe(stand_ins: &StandIns) {
    let kept = fresh(stand_ins, "probe");
    let report = kept.join("report.json");
    let checked = reported(stand_ins, &report);
    let text = fs::read_to_string(kept_log(&report, &kept)).unwrap();
    let (base, channel) = stand_ins.pins.split_once('\t').unwrap();
    let version = format!("rustc {channel} (stand-in 2026-01-01)");
    let lines: Vec<&str> = text.lines().collect();
    for (kind, command) in [
        ("rustc", r#""rustc" "--version""#),
        ("volume", r#""volume" "create""#),
    ] {
        let at = lines
            .iter()
            .position(|line| line.starts_with("$ ") && line.contains(command))
            .unwrap_or_else(|| panic!("the log lacks the {kind} command:\n{text}"));
        let status = lines[at + 1..]
            .iter()
            .find(|line| line.starts_with('['))
            .unwrap_or_else(|| panic!("the log lacks the {kind} status:\n{text}"));
        assert!(status.ends_with(": 0]"), "{kind}: {status}\n{text}");
        if kind == "rustc" {
            assert!(lines[at].contains("acceptance-rustc"), "{}", lines[at]);
            assert_eq!(lines[at + 1], version, "{text}");
        }
    }
    for line in [
        format!("Toolchain image: {STAND_IN_IMAGE} is {CHECKED}, whose layers begin with "),
        format!("layers of the base image {base} that commit "),
        format!("Toolchain: {version}, the Rust {channel} that commit "),
    ] {
        assert!(text.contains(&line), "the log lacks {line:?}:\n{text}");
    }
    assert!(
        checked.stderr.contains("Provisioning log: "),
        "{}",
        checked.stderr
    );
}

/// The Cargo settings copied into the provisioning container are the settings the check read
/// and keyed the image by, even when the file changes while provisioning runs.
fn settings_edited_during_provisioning_dont_reach_the_image(stand_ins: &StandIns) {
    let settings = stand_ins.dir.path("edited.toml");
    let original = fs::read_to_string(stand_ins.settings()).unwrap();
    fs::write(&settings, &original).unwrap();
    let checked = stand_ins.check_with(
        "remote",
        "",
        &[
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (EDIT, settings.as_os_str()),
        ],
    );
    checked.reached_the_harness();
    assert_ne!(fs::read_to_string(&settings).unwrap(), original);
    let record = stand_ins.dir.path("engine").join("record");
    assert_eq!(
        parsed(&record.join("config")),
        original.parse::<toml::Table>().unwrap()
    );
}

/// The Cargo settings in the file at `path`, as TOML, which the check copies in rewritten.
fn parsed(path: &Path) -> toml::Table {
    fs::read_to_string(path).unwrap().parse().unwrap()
}

/// A failure to write the provisioning log after the engine created the provisioning container,
/// or committed the image, still removes what was created: each is recorded for cleanup before
/// the command that creates it runs.
fn a_log_write_failure_still_removes_what_was_created(stand_ins: &StandIns) {
    for at in ["run", "commit"] {
        let kept = fresh(stand_ins, "broken-log");
        let report = kept.join("report.json");
        let settings = stand_ins.settings();
        let target = format!("{at}\t{}", kept.display());
        let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
        command.env(ENGINE, "remote").env(SERVICE, "");
        let vars = [
            (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
            ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
            (BREAK, OsStr::new(&target)),
        ];
        let checked = stand_ins.run_suite(command, &vars, &stand_ins.suite, report.as_os_str());
        assert!(
            checked.stderr.contains("the provisioning log")
                && checked.starting(&["run", "--rm"]).is_empty(),
            "a log write failure after {at} didn't stop the check:\n{}",
            checked.stderr
        );
        let engine = stand_ins.dir.path("engine");
        for kind in ["container", "image", "volume"] {
            let left: Vec<_> = fs::read_dir(engine.join(kind))
                .map(|dir| dir.map(|entry| entry.unwrap().file_name()).collect())
                .unwrap_or_default();
            assert!(
                left.is_empty(),
                "after a log write failure at {at}, the {kind}s {left:?} are left:\n{}",
                checked.stderr
            );
        }
    }
}

/// When removing the provisioning container after the commit fails, the container stays on the
/// cleanup list, and cleanup removes it before it removes the committed image.
fn a_failed_removal_is_tried_again_before_the_image(stand_ins: &StandIns) {
    let checked = stand_ins.check_in(&stand_ins.root, &[(FAIL_RM, OsStr::new("1"))]);
    assert_ne!(checked.code, Some(0), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("can't remove"),
        "the removal didn't fail: {}",
        checked.stderr
    );
    let removals: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| args.get(1).is_some_and(|word| word == "rm"))
        .map(|args| (args[0].clone(), args.last().unwrap().clone()))
        .collect();
    let container = removals
        .iter()
        .find(|(kind, _)| kind == "container")
        .map(|(_, name)| name.clone())
        .unwrap_or_default();
    let tries: Vec<_> = removals
        .iter()
        .enumerate()
        .filter(|(_, (kind, name))| kind == "container" && *name == container)
        .map(|(at, _)| at)
        .collect();
    let image = removals.iter().position(|(kind, _)| kind == "image");
    assert_eq!(tries.len(), 2, "{removals:?}");
    assert!(
        image.is_some_and(|image| tries[1] < image),
        "cleanup didn't try the container again before the image: {removals:?}"
    );
    let engine = stand_ins.dir.path("engine");
    for kind in ["container", "image", "volume"] {
        let left: Vec<_> = fs::read_dir(engine.join(kind))
            .map(|dir| dir.map(|entry| entry.unwrap().file_name()).collect())
            .unwrap_or_default();
        assert!(
            left.is_empty(),
            "the {kind}s {left:?} are left: {}",
            checked.stderr
        );
    }
}

/// When the engine creates the `rustc` probe or a cargo container and then fails, before `--rm`
/// removes it, cleanup still removes the container, before the image and the volume.
fn a_probe_or_cargo_container_left_by_an_engine_error_is_removed(stand_ins: &StandIns) {
    for container in ["rustc", "cargo"] {
        let checked = stand_ins.check_in(&stand_ins.root, &[(FAIL_CREATED, OsStr::new(container))]);
        assert_ne!(checked.code, Some(0), "{container}: {}", checked.stderr);
        let left = fs::read_to_string(stand_ins.dir.path("engine/record/left")).unwrap();
        let removals: Vec<_> = checked
            .commands
            .iter()
            .filter(|args| args.get(1).is_some_and(|word| word == "rm"))
            .map(|args| (args[0].clone(), args.last().unwrap().clone()))
            .collect();
        let removed = removals
            .iter()
            .position(|(kind, name)| kind == "container" && *name == left);
        assert!(
            removed.is_some(),
            "{container}: {left} wasn't removed: {removals:?}"
        );
        for kind in ["image", "volume"] {
            assert!(
                removals
                    .iter()
                    .position(|(k, _)| k == kind)
                    .is_none_or(|at| removed < Some(at)),
                "{container}: the {kind} was removed before {left}: {removals:?}"
            );
        }
        if container == "cargo" {
            assert!(
                removals.iter().any(|(kind, _)| kind == "image")
                    && removals.iter().any(|(kind, _)| kind == "volume"),
                "{container}: {removals:?}"
            );
        }
        let engine = stand_ins.dir.path("engine");
        for kind in ["container", "image", "volume"] {
            let rest: Vec<_> = fs::read_dir(engine.join(kind))
                .map(|dir| dir.map(|entry| entry.unwrap().file_name()).collect())
                .unwrap_or_default();
            assert!(
                rest.is_empty(),
                "{container}: the {kind}s {rest:?} are left"
            );
        }
        let _ = fs::remove_file(engine.join("record/left"));
    }
}

/// Runs the check for the reuse scope `scope` on the stand-in engine whose state `engine` keeps
/// from one check to the next, with `vars`.
fn scoped(stand_ins: &StandIns, engine: &Path, scope: &str, vars: &[(&str, &OsStr)]) -> Checked {
    let mut all = vec![(STATE, engine.as_os_str()), (SCOPE, OsStr::new(scope))];
    all.extend(vars);
    stand_ins.check_in(&stand_ins.root, &all)
}

/// The volume each cargo container of `checked` mounts as its build cache, after asserting that
/// they all mount the same one.
fn build_cache(checked: &Checked) -> String {
    let mut caches: Vec<String> = checked
        .containers()
        .into_iter()
        .flat_map(|args| options(args, "--volume"))
        .filter_map(|v| v.strip_suffix(":/cargo-target").map(str::to_owned))
        .collect();
    caches.dedup();
    assert_eq!(caches.len(), 1, "{:?}", checked.commands);
    caches.remove(0)
}

/// The cargo command each cargo container of `checked` ran, by its first argument.
fn tasks(checked: &Checked) -> Vec<&str> {
    let containers = checked.containers();
    containers
        .into_iter()
        .map(|args| {
            let at = args.iter().position(|arg| arg == "cargo").unwrap();
            args[at + 1].as_str()
        })
        .collect()
}

/// The provisioning log `checked` named on standard error.
fn provisioning_log(checked: &Checked) -> String {
    let path = checked
        .stderr
        .lines()
        .find_map(|line| line.strip_prefix("Provisioning log: "))
        .unwrap();
    fs::read_to_string(path).unwrap()
}

/// The names of the `kind` resources the stand-in engine at `engine` still has.
fn left(engine: &Path, kind: &str) -> Vec<String> {
    let mut left: Vec<String> = fs::read_dir(engine.join(kind))
        .map(|dir| {
            dir.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    left.sort();
    left
}

/// A check that reuses a volume and can't remove a workspace artifact from it fails before any
/// command builds, although Cargo read the workspace, and says why.
fn a_reused_build_cache_that_cannot_be_cleaned_fails_the_check(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "unclean-engine");
    scoped(stand_ins, &engine, "run-1", &[]).reached_the_harness();
    let second = scoped(
        stand_ins,
        &engine,
        "run-1",
        &[(CLEAN_FAILS, OsStr::new("1"))],
    );
    assert_ne!(second.code, Some(0), "{}", second.stderr);
    assert_eq!(
        tasks(&second),
        ["metadata", "clean"],
        "{:?}",
        second.commands
    );
    let why = "the reused build cache's local artifacts weren't removed for the worktree";
    assert!(second.stderr.contains(why), "{}", second.stderr);
    assert!(second.stderr.contains(NOT_REMOVED), "{}", second.stderr);
    assert!(
        !second.stderr.contains("Build cache volume: removed"),
        "{}",
        second.stderr
    );
}

/// With `DOUBLE_BUILD_CACHE_SCOPE`, the first check creates the build cache volume under the
/// scope's name and label and leaves it when it returns, and the next check of the scope mounts
/// the same volume without creating one. Both checks provision an image of their own and remove
/// it, with its containers, as a check without a scope does, and both say on standard error and
/// in the provisioning log which volume they used and whether they created it. The log also lists
/// the installed packages that the volume's name stands for. A scope whose own name starts with
/// `scope-` is named whole.
fn a_scope_keeps_the_build_cache_for_its_next_check(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "kept-engine");
    let first = scoped(stand_ins, &engine, "run-1", &[]);
    first.reached_the_harness();
    let creates = first.starting(&["volume", "create"]);
    assert_eq!(creates.len(), 1, "{:?}", first.commands);
    let volume = creates[0].last().unwrap().clone();
    assert!(volume.starts_with("double-scope-run-1-target-"), "{volume}");
    assert_eq!(
        options(creates[0], "--label"),
        [format!("{LABEL}=scope-run-1")]
    );
    assert_eq!(build_cache(&first), volume);
    assert!(
        first.starting(&["volume", "rm"]).is_empty(),
        "{:?}",
        first.commands
    );
    assert_eq!(left(&engine, "volume").len(), 1, "{}", first.stderr);
    let said = format!("Build cache volume: {volume}, created for the reuse scope run-1");
    assert!(first.stderr.contains(&said), "{}", first.stderr);
    let log = provisioning_log(&first);
    assert!(log.contains(&said), "{log}");
    assert!(log.contains("stand-in-package-1"), "{log}");

    let second = scoped(stand_ins, &engine, "run-1", &[]);
    second.reached_the_harness();
    assert!(
        second.starting(&["volume", "create"]).is_empty(),
        "{:?}",
        second.commands
    );
    assert_eq!(build_cache(&second), volume);
    let said = format!("Build cache volume: {volume}, reused for the reuse scope run-1");
    assert!(second.stderr.contains(&said), "{}", second.stderr);
    let log = provisioning_log(&second);
    assert!(log.contains(&said), "{log}");
    // Only the check that reuses the volume removes the local crates' artifacts from it, in its
    // first two cargo containers, in the worktree its commands build, with no network, before
    // any other cargo command. It runs no command in the image's clone, so it cleans nothing
    // there. It names each crate to clean, this workspace's own among them.
    assert!(!tasks(&first).contains(&"clean"), "{:?}", first.commands);
    let ran = tasks(&second);
    assert_eq!(ran[..2], ["metadata", "clean"], "{:?}", second.commands);
    assert!(
        ran.len() > 2 && !ran[2..].contains(&"clean"),
        "{:?}",
        second.commands
    );
    let args = second.containers()[1].clone();
    let named = options(&args, "--package");
    assert!(named.contains(&"xtask".to_owned()), "{named:?}");
    assert!(!named.contains(&"serde_json".to_owned()), "{named:?}");
    // The worktree, not the clone, by where it works and what it mounts: the path alone can't
    // tell them apart when the worktree itself is at the clone's path, as in a build image.
    let root = stand_ins.root.display().to_string();
    let mount = log
        .lines()
        .find_map(|line| line.strip_prefix(&format!("Worktree mount: {root} at ")))
        .and_then(|rest| rest.strip_suffix(", read-only"))
        .unwrap_or_else(|| panic!("{log}"));
    assert_eq!(options(&args, "--workdir"), [mount], "{args:?}");
    assert_eq!(options(&args, "--network"), ["none"]);
    let mounts = options(&args, "--volume");
    assert!(mounts.contains(&format!("{root}:{mount}:ro")), "{args:?}");
    assert!(
        mounts.contains(&format!("{volume}:/cargo-target")),
        "{args:?}"
    );
    let removed = "Build cache volume: removed the local crates' artifacts for the worktree";
    assert!(second.stderr.contains(removed), "{}", second.stderr);
    assert!(log.contains(removed), "{log}");
    assert!(!first.stderr.contains(removed), "{}", first.stderr);
    for checked in [&first, &second] {
        assert_eq!(checked.starting(&["commit"]).len(), 1);
        assert_eq!(checked.starting(&["image", "rm"]).len(), 1);
        for var in ["CARGO_INCREMENTAL=0", "CARGO_TARGET_DIR=/cargo-target"] {
            for args in checked.containers() {
                assert!(options(args, "--env").contains(&var.to_owned()), "{args:?}");
            }
        }
    }
    assert!(labelled_run_resources(&first) >= 4, "{:?}", first.commands);
    assert!(left(&engine, "container").is_empty() && left(&engine, "image").is_empty());
    assert_eq!(left(&engine, "volume").len(), 1, "{}", second.stderr);

    let prefixed = scoped(stand_ins, &engine, "scope-1", &[]);
    prefixed.reached_the_harness();
    assert!(
        prefixed
            .stderr
            .contains(", created for the reuse scope scope-1, "),
        "{}",
        prefixed.stderr
    );
}

/// An empty `DOUBLE_BUILD_CACHE_SCOPE` is no scope: the check creates a build cache volume under
/// its own run's label, removes it when it returns, and names no kept volume.
fn an_empty_scope_keeps_nothing(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "empty-scope-engine");
    let checked = scoped(stand_ins, &engine, "", &[]);
    checked.reached_the_harness();
    assert!(
        !checked.stderr.contains("Build cache volume:"),
        "{}",
        checked.stderr
    );
    assert!(
        build_cache(&checked).starts_with("double-"),
        "{:?}",
        checked.commands
    );
    assert!(
        !build_cache(&checked).contains("scope"),
        "{:?}",
        checked.commands
    );
    assert!(left(&engine, "volume").is_empty(), "{:?}", checked.commands);
}

/// How many containers and images `checked` created, after asserting that each carries the label
/// with the run ID the check printed and that no volume does.
fn labelled_run_resources(checked: &Checked) -> usize {
    let id = checked
        .stderr
        .lines()
        .find_map(|line| line.strip_prefix("Build image run ID: "))
        .unwrap();
    let label = format!("{LABEL}={id}");
    let creating: Vec<_> = checked
        .commands
        .iter()
        .filter(|args| args[0] == "run" || args[0] == "commit")
        .collect();
    for args in &creating {
        let mut labels = options(args, "--label");
        let changes = options(args, "--change");
        labels.extend(
            changes
                .iter()
                .filter_map(|c| c.strip_prefix("LABEL ").map(str::to_owned)),
        );
        assert_eq!(labels, std::slice::from_ref(&label), "{args:?}");
    }
    for args in checked.starting(&["volume", "create"]) {
        assert_ne!(
            options(args, "--label"),
            std::slice::from_ref(&label),
            "{args:?}"
        );
    }
    creating.len()
}

/// Another scope, another set of installed packages, another package source, another toolchain
/// image, and another worktree each get a build cache volume of their own, under their own scope's
/// label, and leave the first scope's volume in place and unmounted. A check of the first scope
/// then mounts its own volume again.
fn the_build_cache_follows_the_scope_and_what_compiled_it(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "scoped-engine");
    let volume = |scope: &str, vars: &[(&str, &OsStr)]| {
        let checked = scoped(stand_ins, &engine, scope, vars);
        checked.reached_the_harness();
        for args in checked.starting(&["volume", "create"]) {
            assert_eq!(options(args, "--label"), [format!("{LABEL}=scope-{scope}")]);
        }
        assert!(
            checked.starting(&["volume", "rm"]).is_empty(),
            "{:?}",
            checked.commands
        );
        build_cache(&checked)
    };
    let first = volume("run-1", &[]);
    let other_scope = volume("run-2", &[]);
    assert!(
        other_scope.starts_with("double-scope-run-2-target-"),
        "{other_scope}"
    );
    let other_packages = volume("run-1", &[(PACKAGES, OsStr::new("stand-in-package-2"))]);
    let other = stand_ins.dir.0.join("other-source.toml");
    fs::write(
        &other,
        "[source.crates-io]\nreplace-with = \"other\"\n\n[source.other]\n\
         registry = \"sparse+https://other.example.test/index/\"\n",
    )
    .unwrap();
    let other_source = volume("run-1", &[("DOUBLE_CARGO_CONFIG", other.as_os_str())]);
    let other_image = volume(
        "run-1",
        &[(IMAGE_ID, OsStr::new("sha256:another-stand-in"))],
    );
    // A second worktree of the same commit, at another path.
    let elsewhere = stand_ins.dir.0.join("other-worktree");
    let worktree = |args: &[&str]| {
        let done = Command::new("git")
            .current_dir(&stand_ins.root)
            .arg("worktree")
            .args(args)
            .arg(&elsewhere)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    worktree(&["add", "--detach"]);
    let all = vec![(STATE, engine.as_os_str()), (SCOPE, OsStr::new("run-1"))];
    let checked = stand_ins.check_in(&elsewhere, &all);
    let reached = checked.code == Some(2) && checked.stderr.contains(REFUSED);
    let other_worktree = reached.then(|| build_cache(&checked));
    worktree(&["remove", "--force"]);
    assert!(reached, "{}", checked.stderr);
    let other_worktree = other_worktree.unwrap();
    let mut all = vec![
        first.clone(),
        other_scope,
        other_packages.clone(),
        other_source.clone(),
        other_image.clone(),
        other_worktree.clone(),
    ];
    all.sort();
    all.dedup();
    assert_eq!(all.len(), 6, "{all:?}");
    for kept in [
        &other_packages,
        &other_source,
        &other_image,
        &other_worktree,
    ] {
        assert!(kept.starts_with("double-scope-run-1-target-"), "{kept}");
    }
    assert_eq!(left(&engine, "volume").len(), 6);
    assert_eq!(volume("run-1", &[]), first);
    assert_eq!(left(&engine, "volume").len(), 6);
}

/// A check with a scope that fails keeps nothing but the scope's build cache. One that fails
/// while it provisions, here on a write to its log, creates no build cache and leaves no
/// resource. One whose cargo container the engine created and then failed removes that
/// container and its image, and leaves the build cache.
fn a_failed_check_leaves_only_the_scopes_build_cache(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "failed-engine");
    let kept = fresh(stand_ins, "failed-log");
    let settings = stand_ins.settings();
    let target = format!("run\t{}", kept.display());
    let mut command = Command::new(env!("CARGO_BIN_EXE_acceptance"));
    command.env(ENGINE, "remote").env(SERVICE, "");
    let vars = [
        (TOOLCHAIN, OsStr::new(STAND_IN_IMAGE)),
        ("DOUBLE_CARGO_CONFIG", settings.as_os_str()),
        (STATE, engine.as_os_str()),
        (SCOPE, OsStr::new("run-1")),
        (BREAK, OsStr::new(&target)),
    ];
    let report = kept.join("report.json");
    let checked = stand_ins.run_suite(command, &vars, &stand_ins.suite, report.as_os_str());
    assert!(
        checked.stderr.contains("the provisioning log") && checked.containers().is_empty(),
        "{}",
        checked.stderr
    );
    for kind in ["container", "image", "volume"] {
        assert!(left(&engine, kind).is_empty(), "{kind}: {}", checked.stderr);
    }
    let checked = scoped(
        stand_ins,
        &engine,
        "run-1",
        &[(FAIL_CREATED, OsStr::new("cargo"))],
    );
    assert_ne!(checked.code, Some(0), "{}", checked.stderr);
    let volume = checked.starting(&["volume", "create"])[0]
        .last()
        .unwrap()
        .clone();
    assert!(left(&engine, "container").is_empty() && left(&engine, "image").is_empty());
    assert_eq!(left(&engine, "volume").len(), 1, "{}", checked.stderr);
    assert!(
        checked.starting(&["volume", "rm"]).is_empty(),
        "{:?}",
        checked.commands
    );
    assert!(volume.starts_with("double-scope-run-1-target-"), "{volume}");
}

/// When a running container already mounts the scope's build cache, as another check of the
/// scope's cargo container does, the check fails before it runs a cargo command, names the
/// container, and leaves the volume.
fn a_build_cache_in_use_fails_the_check(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "busy-engine");
    let first = scoped(stand_ins, &engine, "run-1", &[]);
    first.reached_the_harness();
    let volume = build_cache(&first);
    let busy = "double-another-check-acceptance-cargo-0";
    let checked = scoped(stand_ins, &engine, "run-1", &[(IN_USE, OsStr::new(busy))]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    let listed = checked.starting(&["ps"]);
    assert_eq!(listed.len(), 1, "{:?}", checked.commands);
    assert_eq!(options(listed[0], "--filter"), [format!("volume={volume}")]);
    assert!(
        checked.stderr.contains(busy) && checked.stderr.contains("is in use"),
        "{}",
        checked.stderr
    );
    assert!(checked.containers().is_empty(), "{:?}", checked.commands);
    assert!(
        checked.starting(&["volume", "rm"]).is_empty(),
        "{:?}",
        checked.commands
    );
    assert_eq!(left(&engine, "volume").len(), 1);
    assert!(left(&engine, "container").is_empty() && left(&engine, "image").is_empty());
}

/// A volume under the scope's name whose label names another owner is neither mounted nor
/// removed: the check fails on the label before it runs a cargo command.
fn a_build_cache_another_owner_labelled_is_refused(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "foreign-engine");
    scoped(stand_ins, &engine, "run-1", &[]).reached_the_harness();
    let volume = engine.join("volume").join(&left(&engine, "volume")[0]);
    fs::write(&volume, "scope-run-2").unwrap();
    let checked = scoped(stand_ins, &engine, "run-1", &[]);
    assert_eq!(checked.code, Some(2), "{}", checked.stderr);
    assert!(
        checked.stderr.contains("ownership label mismatch"),
        "{}",
        checked.stderr
    );
    assert!(checked.containers().is_empty(), "{:?}", checked.commands);
    assert!(
        checked.starting(&["volume", "rm"]).is_empty(),
        "{:?}",
        checked.commands
    );
    assert_eq!(fs::read_to_string(&volume).unwrap(), "scope-run-2");
}

/// A scope that can't be part of a volume's name is refused before any engine command.
fn a_scope_that_cannot_name_a_volume_is_refused(stand_ins: &StandIns) {
    let engine = fresh(stand_ins, "unnamed-engine");
    for scope in [
        "Run 1",
        "-run",
        "a-scope-name-longer-than-thirty-two-characters",
    ] {
        let checked = scoped(stand_ins, &engine, scope, &[]);
        assert_eq!(checked.code, Some(2), "{scope}: {}", checked.stderr);
        assert!(
            checked.stderr.contains(SCOPE) && checked.stderr.contains("lowercase"),
            "{scope}: {}",
            checked.stderr
        );
        assert!(checked.commands.is_empty(), "{:?}", checked.commands);
    }
}

/// Cargo settings that don't replace crates.io with a source they define are refused before any
/// engine command, so no provisioning step runs and no registry is reached.
fn settings_that_keep_crates_io_are_refused(stand_ins: &StandIns) {
    for (case, text) in [
        ("no replacement", "[net]\nretry = 5\n"),
        (
            "an undefined replacement",
            "[source.crates-io]\nreplace-with = \"mirror\"\n",
        ),
        (
            "a replacement with no location",
            "[source.crates-io]\nreplace-with = \"mirror\"\n\n[source.mirror]\n",
        ),
        (
            "crates.io as its own replacement",
            "[source.crates-io]\nreplace-with = \"crates-io\"\n",
        ),
    ] {
        let dir = scripted(stand_ins);
        let settings = stand_ins.dir.path("incomplete.toml");
        fs::write(&settings, text).unwrap();
        let checked =
            stand_ins.check_scripts(&dir, &[("DOUBLE_CARGO_CONFIG", settings.as_os_str())]);
        assert_eq!(checked.code, Some(6), "{case}: {}", checked.stderr);
        assert!(
            checked.stderr.contains("replace-with"),
            "{case}: {}",
            checked.stderr
        );
        assert!(
            checked.commands.is_empty(),
            "{case}: the engine ran {:?}",
            checked.commands
        );
        let reached = fs::read_to_string(dir.join("sources")).unwrap_or_default();
        assert_eq!(reached, "", "{case}");
        let _ = fs::remove_dir_all(&dir);
    }
}

/// `provision.sh crates` without an input cache fetches only when dev's Cargo settings replace
/// crates.io with a source they define; otherwise it fails before cargo can reach crates.io.
fn the_crates_step_refuses_settings_that_keep_crates_io(stand_ins: &StandIns) {
    let configured = fs::read_to_string(stand_ins.settings()).unwrap();
    let channel = stand_ins.pins.split_once('\t').unwrap().1;
    for (text, fetches) in [
        (None, false),
        (Some("[net]\nretry = 5\n"), false),
        (
            Some("[source.crates-io]\nreplace-with = \"mirror\"\n"),
            false,
        ),
        (Some(configured.as_str()), true),
    ] {
        let (code, stderr, reached) = crates_step(stand_ins, &stand_ins.root, text, Some(channel));
        if fetches {
            assert_eq!(code, Some(0), "{text:?}: {stderr}");
            assert_eq!(reached, format!("crates\t{CONFIGURED}\n"), "{text:?}");
        } else {
            assert_eq!(code, Some(1), "{text:?} was accepted: {stderr}");
            assert!(
                stderr.contains("don't replace crates.io"),
                "{text:?} failed for another reason: {stderr}"
            );
            assert_eq!(reached, "", "{text:?} reached a registry");
        }
    }
}

/// The settings forms both checks read: each with whether it's accepted and, if not, a reason
/// both checks give.
fn settings_forms() -> Vec<(&'static str, String, bool, &'static str)> {
    let registry = format!("registry = \"sparse+https://{CONFIGURED}/index/\"");
    let replace = "[source.crates-io]\nreplace-with = \"configured\"\n";
    let vendored = "isn't a sparse registry";
    let fetch_only = "where cargo fetch gets the locked crates";
    let mut forms = vec![
        (
            "a bare key",
            format!(
                "[source.crates-io]\nreplace-with = \"configured\"\n\n[source.configured]\n{registry}\n"
            ),
            true,
            "",
        ),
        (
            "a single-quoted key",
            format!(
                "[source.'crates-io']\nreplace-with = 'configured'\n\n[source.'configured']\n{registry}\n"
            ),
            true,
            "",
        ),
        (
            "a double-quoted key",
            format!(
                "[source.\"crates-io\"]\nreplace-with = \"configured\"\n\n[source.\"configured\"]\n{registry}\n"
            ),
            true,
            "",
        ),
        (
            "dotted keys",
            format!(
                "source.crates-io.replace-with = \"configured\"\nsource.configured.{registry}\n"
            ),
            true,
            "",
        ),
        (
            "inline tables",
            format!(
                "[source]\ncrates-io = {{ replace-with = \"configured\" }}\nconfigured = {{ {registry} }}\n"
            ),
            true,
            "",
        ),
        (
            "fetch settings and an unused source with a quoted name",
            format!(
                "{replace}\n[source.configured]\n{registry}\n\n[source.\"a b\"]\n{registry}\n\n\
                 [http]\ntimeout = 30\n\n[net]\nretry = 5\n"
            ),
            true,
            "",
        ),
    ];
    forms.extend(refused_settings_forms(
        &registry, replace, vendored, fetch_only,
    ));
    forms
}

fn refused_settings_forms(
    registry: &str,
    replace: &str,
    vendored: &'static str,
    fetch_only: &'static str,
) -> Vec<(&'static str, String, bool, &'static str)> {
    vec![
        (
            "no replacement",
            format!("[source.configured]\n{registry}\n"),
            false,
            "replace-with",
        ),
        (
            "an undefined replacement",
            format!(
                "[source.crates-io]\nreplace-with = \"mirror\"\n\n[source.configured]\n{registry}\n"
            ),
            false,
            "replace-with",
        ),
        (
            "a directory source",
            format!("{replace}\n[source.configured]\ndirectory = \"vendor\"\n"),
            false,
            vendored,
        ),
        (
            "a local registry",
            format!("{replace}\n[source.configured]\nlocal-registry = \"registry\"\n"),
            false,
            vendored,
        ),
        (
            "a git source",
            format!("{replace}\n[source.configured]\ngit = \"https://{CONFIGURED}/crates\"\n"),
            false,
            vendored,
        ),
        (
            "a git-index registry",
            format!("{replace}\n[source.configured]\nregistry = \"https://{CONFIGURED}/index\"\n"),
            false,
            vendored,
        ),
        (
            "a sparse registry beside a directory",
            format!("{replace}\n[source.configured]\n{registry}\ndirectory = \"vendor\"\n"),
            false,
            vendored,
        ),
        (
            "a second replacement",
            format!(
                "{replace}\n[source.configured]\n{registry}\n\n\
                 [source.other]\nreplace-with = \"configured\"\n"
            ),
            false,
            "replacement of crates.io",
        ),
        (
            "a build setting",
            format!("{replace}\n[source.configured]\n{registry}\n\n[build]\njobs = 1\n"),
            false,
            fetch_only,
        ),
        (
            "a top-level value",
            format!("net = 1\n{replace}\n[source.configured]\n{registry}\n"),
            false,
            fetch_only,
        ),
        (
            "an array of tables",
            format!("{replace}\n[source.configured]\n{registry}\n\n[[http]]\ntimeout = 30\n"),
            false,
            fetch_only,
        ),
    ]
}

/// The check's preflight reads the Cargo settings as TOML, and `provision.sh crates` reads the
/// copy the check gives it, so the two agree on every form TOML allows: an input either passes
/// both and reaches only the configured registry, or the check refuses it before any engine
/// command and the crates step, given the same text, refuses it too, for the same reason. Only a
/// sparse registry that replaces crates.io survives into the build image, and the file may set
/// only where cargo fetch gets the locked crates.
fn both_settings_checks_agree(stand_ins: &StandIns) {
    let channel = stand_ins.pins.split_once('\t').unwrap().1;
    for (case, text, accepted, reason) in settings_forms() {
        let dir = scripted(stand_ins);
        let settings = stand_ins.dir.path("forms.toml");
        fs::write(&settings, &text).unwrap();
        let checked =
            stand_ins.check_scripts(&dir, &[("DOUBLE_CARGO_CONFIG", settings.as_os_str())]);
        let reached = fs::read_to_string(dir.join("sources")).unwrap_or_default();
        let given = if accepted {
            assert!(
                reached.contains(&format!("crates\t{CONFIGURED}\n")),
                "{case}: the crates step refused what the check accepted: {reached:?}\n{}",
                checked.stderr
            );
            checked.reached_the_harness();
            fs::read_to_string(dir.join("sources.config")).unwrap()
        } else {
            assert_eq!(checked.code, Some(6), "{case}: {}", checked.stderr);
            assert!(
                checked.commands.is_empty(),
                "{case}: the engine ran {:?}",
                checked.commands
            );
            assert_eq!(reached, "", "{case}");
            assert!(
                checked.stderr.contains(reason),
                "{case}: refused for another reason: {}",
                checked.stderr
            );
            text.clone()
        };
        let (code, stderr, _) =
            crates_step(stand_ins, &stand_ins.root, Some(&given), Some(channel));
        assert_eq!(
            code == Some(0),
            accepted,
            "{case}: the crates step disagrees with the check on {given:?}: {stderr}"
        );
        assert!(
            stderr.contains(reason),
            "{case}: the crates step refused for another reason: {stderr}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

/// The crates step checks for the channel the check read from the committed `rust-toolchain.toml`
/// and passed in, and doesn't read that file itself, so a channel written as a TOML literal
/// string, which the check reads, doesn't make the step refuse; without the channel it refuses.
fn the_crates_step_takes_the_channel_the_check_read(stand_ins: &StandIns) {
    let channel = stand_ins.pins.split_once('\t').unwrap().1;
    let checked = stand_ins.check("remote", "");
    checked.reached_the_harness();
    let crates: Vec<_> = checked
        .starting(&["exec"])
        .into_iter()
        .filter(|args| args.iter().any(|a| a == "crates"))
        .collect();
    assert_eq!(crates.len(), 1, "{:?}", checked.commands);
    assert!(
        options(crates[0], "--env").contains(&format!("RUSTUP_TOOLCHAIN={channel}")),
        "{:?}",
        crates[0]
    );

    let build = stand_ins.dir.path("literal-channel");
    let _ = fs::remove_dir_all(&build);
    fs::create_dir_all(build.join("xtask/ci")).unwrap();
    for script in ["provision.sh", "prepare.sh"] {
        fs::copy(
            stand_ins.root.join("xtask/ci").join(script),
            build.join("xtask/ci").join(script),
        )
        .unwrap();
    }
    fs::write(
        build.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = '{channel}'\n"),
    )
    .unwrap();
    for args in [
        &["init", "--quiet"][..],
        &["add", "."],
        &["-c", "user.name=test", "-c", "user.email=test@example.test"],
    ] {
        let mut command = Command::new("git");
        command.current_dir(&build).args(args);
        if args[0] == "-c" {
            command.args(["commit", "--quiet", "-m", "literal channel"]);
        }
        assert!(command.status().unwrap().success());
    }
    let settings = fs::read_to_string(stand_ins.settings()).unwrap();
    let (code, stderr, reached) = crates_step(stand_ins, &build, Some(&settings), Some(channel));
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(reached, format!("crates\t{CONFIGURED}\n"));
    let (code, stderr, reached) = crates_step(stand_ins, &build, Some(&settings), None);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("RUSTUP_TOOLCHAIN"), "{stderr}");
    assert_eq!(reached, "");
    let _ = fs::remove_dir_all(&build);
}

/// Runs `provision.sh crates` from the worktree `build`, as the stand-in container would with no
/// input cache, with dev's Cargo settings `text`, if any, and `RUSTUP_TOOLCHAIN` set to
/// `channel`, if any, and returns its exit code, its standard error, and the sources it reached.
fn crates_step(
    stand_ins: &StandIns,
    build: &Path,
    text: Option<&str>,
    channel: Option<&str>,
) -> (Option<i32>, String, String) {
    crates_step_from(stand_ins, build, (text, channel), Path::new(""))
}

/// Runs `provision.sh crates` as [`crates_step`] does, with the Cargo settings and channel
/// `given`, from the input cache at `cache`, or from none when `cache` is empty.
fn crates_step_from(
    stand_ins: &StandIns,
    build: &Path,
    given: (Option<&str>, Option<&str>),
    cache: &Path,
) -> (Option<i32>, String, String) {
    let (text, channel) = given;
    let revision = |rev: &str| {
        let out = Command::new("git")
            .current_dir(build)
            .args(["rev-parse", rev])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let (commit, tree) = (revision("HEAD"), revision("HEAD^{tree}"));
    let dir = scripted(stand_ins);
    if let Some(text) = text {
        fs::create_dir_all(dir.join("home/.cargo")).unwrap();
        fs::write(dir.join("home/.cargo/config.toml"), text).unwrap();
    }
    let mut command = Command::new(bash());
    command
        .arg("-c")
        .arg(STEP)
        .args(["step", "crates", &commit, &tree])
        .env("STEP", "crates")
        .env("STUBS", dir.join("stubs"))
        .env("SOURCES", dir.join("sources"))
        .env("STAND_IN_BUILD", build)
        .env("STAND_IN_HOME", dir.join("home"))
        .env("STAND_IN_CACHE", cache)
        .env("PORTAL", "false")
        .env_remove("RUSTUP_TOOLCHAIN");
    if let Some(channel) = channel {
        command.env("RUSTUP_TOOLCHAIN", channel);
    }
    let out = command.output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let reached = fs::read_to_string(dir.join("sources")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    (out.status.code(), stderr, reached)
}
