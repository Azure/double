//! Tests for `factory/checks/acceptance/podman-machine.sh`.
//!
//! Each test runs the script as the documentation does, `bash
//! factory/checks/acceptance/podman-machine.sh`, with a cleared environment.
//! `PATH` holds only stand-ins for `curl`, `sha256sum`, `tar`, `uname`, `id`,
//! `rustc`, `cargo`, and `podman`, then links to the few real programs the
//! script needs, so no test uses the network and no system C compiler is
//! found unless a test adds one. The stand-in `rustup-init` installs a
//! stand-in `rustup`, and the stand-in `tar` unpacks a stand-in `zig`; each
//! logs its arguments.
#![cfg(unix)]

#[path = "../../../../xtask/tests/support/executable.rs"]
mod executable;

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const SCRIPT: &str = "factory/checks/acceptance/podman-machine.sh";

/// The real programs the script and the stand-ins run.
const PROGRAMS: &[&str] = &[
    "bash", "sh", "env", "cat", "chmod", "dirname", "grep", "mkdir", "mktemp", "mv", "rm",
];

/// A folder this test run created, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir();
        for attempt in 0.. {
            let dir = base.join(format!("podman-machine-{name}-{}-{attempt}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => {
                    let scratch = Self(dir);
                    scratch.link_programs();
                    scratch.stand_ins();
                    return scratch;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create {}: {error}", dir.display()),
            }
        }
        unreachable!("some attempt finds a free name")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn link_programs(&self) {
        let programs = self.path("programs");
        fs::create_dir(&programs).expect("the program folder is created");
        let path = std::env::var_os("PATH").expect("PATH is set");
        for name in PROGRAMS {
            let found = std::env::split_paths(&path)
                .map(|dir| dir.join(name))
                .find(|file| file.is_file())
                .unwrap_or_else(|| panic!("{name} is on PATH"));
            symlink(found, programs.join(name)).expect("the program is linked");
        }
    }

    /// Writes an executable called `name` into `dir`.
    fn executable(&self, dir: &str, name: &str, body: &str) {
        let dir = self.path(dir);
        fs::create_dir_all(&dir).expect("the folder is created");
        let file = dir.join(name);
        executable::write_executable(&file, &format!("#!/usr/bin/env bash\nset -eu\n{body}\n"));
    }

    fn stand_in(&self, name: &str, body: &str) {
        self.executable("bin", name, body);
    }

    fn stand_ins(&self) {
        self.stand_in("uname", "[[ $1 == -m ]]\necho x86_64");
        self.stand_in("id", "[[ $1 == -u ]]\necho 1000");
        // Copies the stand-in rustup-init for any download; the zig archive's content doesn't
        // matter, because the stand-in tar ignores it.
        self.stand_in(
            "curl",
            "while [[ $# -gt 0 ]]; do\n  \
               if [[ $1 == https://* ]]; then echo \"$1\" >> \"$SCRATCH/urls\"; fi\n  \
               if [[ $1 == --output ]]; then cat \"$SCRATCH/rustup-init\" > \"$2\"; fi\n  \
               shift\n\
             done",
        );
        self.stand_in("sha256sum", "cat >> \"$SCRATCH/checked\"");
        // tar xJf ARCHIVE -C DIR --strip-components=1
        self.stand_in(
            "tar",
            "echo \"$*\" >> \"$SCRATCH/tar-calls\"\n\
             printf '#!/usr/bin/env bash\\necho \"$*\" >> \"$SCRATCH/zig-calls\"\\n' > \"$4/zig\"\n\
             chmod 755 \"$4/zig\"",
        );
        for name in ["rustc", "cargo", "podman"] {
            self.stand_in(name, "exit 0");
        }
        // The installed rustup and cargo report the homes they would use, as the real ones do.
        self.executable(
            "installed",
            "rustup",
            "echo \"$*\" >> \"$SCRATCH/rustup-calls\"\n\
             if [[ $* == 'show home' ]]; then echo \"${RUSTUP_HOME:-$HOME/.rustup}\"; fi",
        );
        self.executable(
            "installed",
            "cargo",
            "echo \"cargo in ${CARGO_HOME:-$HOME/.cargo} with ${RUSTUP_HOME:-$HOME/.rustup}\"",
        );
        self.executable(
            ".",
            "rustup-init",
            "echo \"$*\" >> \"$SCRATCH/rustup-init-calls\"\n\
             mkdir -p \"$CARGO_HOME/bin\"\n\
             for name in rustup cargo; do\n  \
               cat \"$SCRATCH/installed/$name\" > \"$CARGO_HOME/bin/$name\"\n  \
               chmod 755 \"$CARGO_HOME/bin/$name\"\n\
             done",
        );
    }

    /// The lines of a log file, or none when nothing wrote it.
    fn lines(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.path(name))
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    }

    /// The stand-ins, then the real programs.
    fn search_path(&self) -> String {
        format!(
            "{}:{}",
            self.path("bin").display(),
            self.path("programs").display()
        )
    }

    /// Runs the script with `HOME` and `CARGO_HOME` in this folder.
    fn run(&self) -> Output {
        self.run_with_path(&self.search_path())
    }

    fn run_with_path(&self, path: &str) -> Output {
        self.run_with(path, &[])
    }

    /// Runs the script with `PATH`, then `HOME` and `CARGO_HOME` in this folder, then `vars`.
    fn run_with(&self, path: &str, vars: &[(&str, PathBuf)]) -> Output {
        let mut command = Command::new(self.path("programs/bash"));
        command
            .arg(root().join(SCRIPT))
            .current_dir(root())
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("CARGO_HOME", self.path("cargo-home"))
            .env("SCRATCH", &self.0);
        for (name, value) in vars {
            command.env(name, value);
        }
        command.output().expect("bash runs")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the check lives three folders below the workspace root")
        .to_path_buf()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn succeeded(output: &Output) {
    assert!(
        output.status.success(),
        "the script fails: {}{}",
        text(&output.stdout),
        text(&output.stderr)
    );
}

const RUSTUP_URL: &str =
    "https://static.rust-lang.org/rustup/archive/1.29.3/x86_64-unknown-linux-gnu/rustup-init";
const ZIG_URL: &str = "https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz";
/// Where the script writes its cc and ar, relative to the scratch folder, given `HOME` there.
const SHIMS: &str = "home/.local/share/azure-double/bin";
/// The env file the script writes, relative to the scratch folder.
const ENV: &str = "home/.local/share/azure-double/env";

/// On a machine with no C compiler, the first run installs rustup, the toolchain, and Zig, and
/// a second run downloads nothing and leaves the installation working. Neither run changes the
/// user's Cargo configuration.
#[test]
fn a_second_run_downloads_nothing_and_keeps_the_cargo_configuration() {
    let scratch = Scratch::new("again");
    let config = scratch.path("cargo-home/config.toml");
    fs::create_dir_all(scratch.path("cargo-home")).expect("the Cargo home is created");
    let settings = "[net]\nretry = 7\n";
    fs::write(&config, settings).expect("the configuration is written");

    succeeded(&scratch.run());
    assert_eq!(scratch.lines("urls"), [RUSTUP_URL, ZIG_URL]);
    let checked = scratch.lines("checked");
    assert_eq!(checked.len(), 2, "{checked:?}");
    assert!(
        checked[0]
            .starts_with("b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55  "),
        "{checked:?}"
    );
    assert!(
        checked[1]
            .starts_with("3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a  "),
        "{checked:?}"
    );
    assert_eq!(
        scratch.lines("rustup-init-calls"),
        ["-y --no-modify-path --profile minimal --default-toolchain none"]
    );

    let second = scratch.run();
    succeeded(&second);
    assert_eq!(scratch.lines("urls"), [RUSTUP_URL, ZIG_URL]);
    assert_eq!(scratch.lines("rustup-init-calls").len(), 1);
    assert_eq!(
        scratch.lines("rustup-calls"),
        [
            "set auto-self-update disable",
            "toolchain install",
            "set auto-self-update disable",
            "toolchain install",
        ]
    );
    let stdout = text(&second.stdout);
    assert!(stdout.contains("rustup is already installed"), "{stdout}");
    let stderr = text(&second.stderr);
    assert!(
        stderr.contains("Zig 0.17.1 is already installed"),
        "{stderr}"
    );
    assert_eq!(
        scratch.lines(ENV),
        [
            format!(
                "export CARGO_HOME='{}'",
                scratch.path("cargo-home").display()
            ),
            format!(
                "export RUSTUP_HOME='{}'",
                scratch.path("home/.rustup").display()
            ),
            format!(
                "export PATH='{}:{}':\"$PATH\"",
                scratch.path(SHIMS).display(),
                scratch.path("cargo-home/bin").display()
            )
        ]
    );

    // The cc and ar the script wrote run Zig for the machine's architecture, and cc drops the
    // Rust target name that the cc crate passes, which Zig doesn't parse.
    let bin = scratch.path(SHIMS);
    for (command, arguments) in [
        (
            "cc",
            ["--target=x86_64-unknown-linux-gnu", "-o", "main", "main.o"].as_slice(),
        ),
        ("ar", ["crs", "lib.a", "main.o"].as_slice()),
    ] {
        let output = Command::new(bin.join(command))
            .args(arguments)
            .env("SCRATCH", &scratch.0)
            .env("PATH", scratch.path("programs"))
            .output()
            .expect("the command runs");
        succeeded(&output);
    }
    assert_eq!(
        scratch.lines("zig-calls"),
        [
            "cc -target x86_64-linux-gnu -o main main.o",
            "ar crs lib.a main.o"
        ]
    );
    assert_eq!(
        fs::read_to_string(&config).expect("the configuration is read"),
        settings
    );
}

/// A C compiler the system provides is used as it is, so the script installs no Zig.
#[test]
fn a_system_c_compiler_is_kept() {
    let scratch = Scratch::new("system-cc");
    scratch.stand_in("cc", "exit 0");
    let output = scratch.run();
    succeeded(&output);
    assert_eq!(scratch.lines("urls"), [RUSTUP_URL]);
    assert!(!scratch.path(SHIMS).exists());
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("Linking with the C compiler at"),
        "{stderr}"
    );
}

/// When a native cc appears after an earlier run installed Zig, the native cc is the one the
/// env file selects, even for a shell that still has the old commands first on PATH.
#[test]
fn a_native_cc_replaces_leftover_zig_commands() {
    let scratch = Scratch::new("native-after-zig");
    succeeded(&scratch.run());
    assert!(scratch.path(SHIMS).join("cc").is_file());
    scratch.stand_in("cc", "echo \"$*\" >> \"$SCRATCH/native-cc-calls\"");
    let old_path = format!(
        "{}:{}",
        scratch.path(SHIMS).display(),
        scratch.search_path()
    );
    let output = scratch.run_with_path(&old_path);
    succeeded(&output);
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains(&format!(
            "Linking with the C compiler at {}",
            scratch.path("bin/cc").display()
        )),
        "{stderr}"
    );

    let compile = Command::new(scratch.path("programs/bash"))
        .args(["-c", ". \"$1\" && cc -o main main.o", "bash"])
        .arg(scratch.path(ENV))
        .env_clear()
        .env("PATH", &old_path)
        .env("SCRATCH", &scratch.0)
        .output()
        .expect("bash runs");
    succeeded(&compile);
    assert_eq!(scratch.lines("native-cc-calls"), ["-o main main.o"]);
    assert_eq!(scratch.lines("zig-calls"), Vec::<String>::new());
}

/// Bash 3.2, the system Bash on macOS, has no `inherit_errexit`; the script runs without it.
#[test]
fn a_shell_without_inherit_errexit_runs_the_script() {
    let scratch = Scratch::new("old-bash");
    let old = scratch.path("old-shopt");
    fs::write(
        &old,
        "shopt() {\n  \
           if [[ $* == *inherit_errexit* ]]; then\n    \
             echo 'shopt: inherit_errexit: invalid shell option name' >&2\n    \
             return 1\n  \
           fi\n  \
           builtin shopt \"$@\"\n\
         }\n",
    )
    .expect("the stand-in shopt is written");
    succeeded(&scratch.run_with(&scratch.search_path(), &[("BASH_ENV", old)]));
    assert_eq!(scratch.lines("urls"), [RUSTUP_URL, ZIG_URL]);
}

/// The workflow is tested only on x86-64, so the script stops on any other machine before it
/// downloads anything.
#[test]
fn an_arm64_machine_is_refused_before_any_download() {
    let scratch = Scratch::new("arm64");
    scratch.stand_in("uname", "[[ $1 == -m ]]\necho aarch64");
    let output = scratch.run();
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(
        stderr
            .contains("This workflow requires an x86-64 Podman machine; this machine is aarch64."),
        "{stderr}"
    );
    assert_eq!(scratch.lines("urls"), Vec::<String>::new());
}

/// The cc and ar commands go into the script's own folder, so an `ar` the user keeps in the Cargo
/// home stays as it was.
#[test]
fn an_existing_ar_is_left_alone() {
    let scratch = Scratch::new("user-ar");
    scratch.executable("cargo-home/bin", "ar", "echo the user's ar");
    let ar = scratch.path("cargo-home/bin/ar");
    let before = fs::read(&ar).expect("the user's ar is read");
    let output = scratch.run();
    succeeded(&output);
    assert_eq!(fs::read(&ar).expect("the user's ar is read"), before);
    assert!(!scratch.path("cargo-home/bin/cc").exists());
    assert!(scratch.path(SHIMS).join("ar").is_file());
    let env = scratch.lines(ENV);
    assert!(
        env[2].contains(&scratch.path(SHIMS).display().to_string()),
        "{env:?}"
    );
}

/// The env file names the Cargo and rustup homes the script used, so a later shell that doesn't
/// set them still runs this toolchain.
#[test]
fn the_env_file_restores_custom_homes() {
    let scratch = Scratch::new("homes");
    let cargo = scratch.path("custom cargo");
    let rustup = scratch.path("custom rustup");
    succeeded(&scratch.run_with(
        &scratch.search_path(),
        &[
            ("CARGO_HOME", cargo.clone()),
            ("RUSTUP_HOME", rustup.clone()),
        ],
    ));

    let shell = Command::new(scratch.path("programs/bash"))
        .args([
            "-c",
            ". \"$1\" && rustup show home && cargo --version",
            "bash",
        ])
        .arg(scratch.path(ENV))
        .env_clear()
        .env("PATH", scratch.path("programs"))
        .env("HOME", scratch.path("home"))
        .env("SCRATCH", &scratch.0)
        .output()
        .expect("bash runs");
    succeeded(&shell);
    assert_eq!(
        text(&shell.stdout).lines().collect::<Vec<_>>(),
        [
            rustup.display().to_string(),
            format!("cargo in {} with {}", cargo.display(), rustup.display())
        ]
    );
}

/// A download that fails to arrive or to match its checksum stops the script before it runs or
/// unpacks that download. When rustup-init fails, rustup isn't installed and nothing else is
/// written. When Zig fails, rustup, installed before it, stays, but nothing is unpacked, and no
/// Zig, `cc`/`ar` command or `env` file is written.
#[test]
fn a_failed_download_is_neither_run_nor_unpacked() {
    let zig = "home/.local/share/azure-double/zig-0.17.1";
    for (case, failing, curl) in [
        ("bad-rustup", "b1c8cb14", ""),
        ("bad-zig", "3581863e", ""),
        (
            "lost-zig",
            "",
            "for arg do\n  if [[ $arg == *ziglang* ]]; then echo \"$arg\" >> \"$SCRATCH/urls\"; exit 22; fi\ndone\n",
        ),
    ] {
        let scratch = Scratch::new(case);
        scratch.stand_in(
            "sha256sum",
            &format!(
                "input=$(cat)\necho \"$input\" >> \"$SCRATCH/checked\"\n[[ -z '{failing}' || $input != '{failing}'* ]]"
            ),
        );
        if !curl.is_empty() {
            let body = fs::read_to_string(scratch.path("bin/curl")).expect("curl is read");
            let body = body.replacen("set -eu\n", &format!("set -eu\n{curl}"), 1);
            fs::write(scratch.path("bin/curl"), body).expect("curl is written");
        }
        let output = scratch.run();
        assert!(!output.status.success(), "{case} succeeds");
        let stderr = text(&output.stderr);
        if case == "bad-rustup" {
            assert_eq!(scratch.lines("urls"), [RUSTUP_URL], "{case}");
            assert!(
                stderr.contains("The rustup-init download failed or didn't match its checksum"),
                "{case}: {stderr}"
            );
            assert_eq!(scratch.lines("rustup-init-calls"), Vec::<String>::new());
            assert!(!scratch.path("cargo-home/bin/rustup").exists(), "{case}");
        } else {
            assert_eq!(scratch.lines("urls"), [RUSTUP_URL, ZIG_URL], "{case}");
            assert!(
                stderr.contains("The Zig download failed or didn't match its checksum"),
                "{case}: {stderr}"
            );
            let checks = if case == "lost-zig" { 1 } else { 2 };
            assert_eq!(scratch.lines("checked").len(), checks, "{case}");
            assert!(scratch.path("cargo-home/bin/rustup").is_file(), "{case}");
        }
        assert_eq!(scratch.lines("tar-calls"), Vec::<String>::new(), "{case}");
        assert!(!scratch.path(zig).exists(), "{case}");
        assert!(!scratch.path(SHIMS).exists(), "{case}");
        assert!(!scratch.path(ENV).exists(), "{case}");
    }
}

/// The env file and the cc and ar commands hold their paths as literal text, so a data folder
/// and a Cargo home whose names hold a space, a `$`, and a quote still work, and the command
/// the script prints to load the env file runs as printed.
#[test]
fn paths_are_written_as_literal_text() {
    let scratch = Scratch::new("quoted");
    let data = scratch.path("data $HOME 'quoted'");
    let cargo = scratch.path("cargo $PATH home");
    let output = scratch.run_with(
        &scratch.search_path(),
        &[
            ("XDG_DATA_HOME", data.clone()),
            ("CARGO_HOME", cargo.clone()),
        ],
    );
    succeeded(&output);
    let stdout = text(&output.stdout);
    let load = stdout
        .lines()
        .last()
        .and_then(|line| line.strip_prefix("Run this in each shell that runs the check: "))
        .unwrap_or_else(|| panic!("the script names its env file: {stdout}"));

    let shell = Command::new(scratch.path("programs/bash"))
        .args([
            "-c",
            &format!(
                "set -e\n{load}\ncc --target=x86_64-unknown-linux-gnu -o main main.o\nar crs lib.a main.o\nrustup --version"
            ),
        ])
        .env_clear()
        .env("PATH", scratch.path("programs"))
        .env("SCRATCH", &scratch.0)
        .output()
        .expect("bash runs");
    succeeded(&shell);
    assert_eq!(
        scratch.lines("zig-calls"),
        [
            "cc -target x86_64-linux-gnu -o main main.o",
            "ar crs lib.a main.o"
        ]
    );
    assert_eq!(
        scratch.lines("rustup-calls").last().map(String::as_str),
        Some("--version")
    );
    assert!(data.join("azure-double/zig-0.17.1/zig").is_file());
}

/// A command whose output the script uses, such as `id -u`, stops the script when it fails,
/// before any download.
#[test]
fn a_failed_command_stops_the_script() {
    for name in ["id", "uname"] {
        let scratch = Scratch::new(&format!("failed-{name}"));
        scratch.stand_in(name, "exit 1");
        let output = scratch.run();
        assert!(
            !output.status.success(),
            "the script succeeds without {name}"
        );
        assert_eq!(scratch.lines("urls"), Vec::<String>::new(), "{name}");
    }
}

/// The toolchain belongs to the machine's own user, so the script refuses to run as root.
#[test]
fn root_is_refused_before_any_download() {
    let scratch = Scratch::new("root");
    scratch.stand_in("id", "[[ $1 == -u ]]\necho 0");
    let output = scratch.run();
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(
        stderr.contains("Run podman-machine.sh as the machine's own user, not as root."),
        "{stderr}"
    );
    assert_eq!(scratch.lines("urls"), Vec::<String>::new());
}
