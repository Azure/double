//! Tests for the input cache: `cargo xtask input-cache`, which fills it, and the functions of
//! `xtask/ci/provision.sh` that install from it.
//!
//! Each test builds a workspace in a scratch folder whose one dependency, `tiny 1.0.0`, exists
//! only as a `.crate` file the test packs. Cargo runs with its home in the scratch folder, so no
//! test reads the account's Cargo settings or reaches a host other than a loopback registry the
//! test serves.
#[cfg(unix)]
#[path = "support/executable.rs"]
mod executable;
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Stdio;
use std::process::{Command, Output};

use sha2::{Digest, Sha256};

const SCRIPT: &str = "xtask/ci/provision.sh";

impl Scratch {
    fn write(&self, name: &str, text: &str) {
        self.write_bytes(name, text.as_bytes());
    }

    fn write_bytes(&self, name: &str, bytes: &[u8]) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().expect("a file has a folder")).expect("folder");
        fs::write(&file, bytes).expect("the file is written");
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace")
        .to_path_buf()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Packs `tiny 1.0.0` as a registry `.crate` file and returns its SHA-256.
fn pack_tiny(scratch: &Scratch) -> String {
    scratch.write(
        "pack/tiny-1.0.0/Cargo.toml",
        "[package]\nname = \"tiny\"\nversion = \"1.0.0\"\nedition = \"2021\"\n",
    );
    scratch.write("pack/tiny-1.0.0/src/lib.rs", "pub const TINY: u8 = 1;\n");
    let packed = Command::new("tar")
        .current_dir(scratch.path("pack"))
        .args(["czf", "../tiny-1.0.0.crate", "tiny-1.0.0"])
        .status()
        .expect("tar runs");
    assert!(packed.success());
    hex(&Sha256::digest(
        fs::read(scratch.path("tiny-1.0.0.crate")).expect("the crate is packed"),
    ))
}

/// Writes a workspace in `app` that depends on `tiny 1.0.0` from crates.io, locked to `sum`.
fn workspace(scratch: &Scratch, sum: &str) {
    scratch.write(
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\ntiny = \"1.0.0\"\n",
    );
    scratch.write("app/src/lib.rs", "pub use tiny::TINY;\n");
    scratch.write(
        "app/Cargo.lock",
        &format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\
             dependencies = [\n \"tiny\",\n]\n\n[[package]]\nname = \"tiny\"\n\
             version = \"1.0.0\"\n\
             source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
             checksum = \"{sum}\"\n"
        ),
    );
}

/// A command with `HOME` and `CARGO_HOME` in the scratch folder, run in the workspace.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn command(scratch: &Scratch, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let rustup = std::env::var_os("RUSTUP_HOME").unwrap_or_else(|| {
        Path::new(&std::env::var_os("HOME").expect("HOME is set"))
            .join(".rustup")
            .into()
    });
    let mut command = Command::new(program);
    command
        .current_dir(scratch.path("app"))
        .env("RUSTUP_HOME", rustup)
        .env("HOME", scratch.path("home"))
        .env("CARGO_HOME", scratch.path("home/.cargo"))
        .env_remove("CARGO_TARGET_DIR")
        .env("CARGO_TARGET_DIR", scratch.path("target"));
    command
}

/// The bash that runs the script: on Windows, Git's, rather than whichever `bash` comes first on
/// `PATH`.
fn bash() -> PathBuf {
    if cfg!(unix) {
        return PathBuf::from("bash");
    }
    let out = Command::new("git")
        .arg("--exec-path")
        .output()
        .expect("git runs");
    PathBuf::from(text(&out.stdout).trim())
        .ancestors()
        .map(|dir| dir.join("bin").join("bash.exe"))
        .find(|bash| bash.is_file())
        .expect("Git has a bash")
}

/// Sources the script, points it at the cache in the scratch folder, and runs `body` in the
/// workspace.
fn provision(scratch: &Scratch, body: &str) -> Output {
    command(scratch, bash())
        .arg("-c")
        .arg(format!(
            "set -euo pipefail\nsource \"$PROVISION\"\ncache=\"$SCRATCH/cache\"\n{body}\n"
        ))
        .env("PROVISION", root().join(SCRIPT))
        .env("SCRATCH", &scratch.0)
        .output()
        .expect("bash runs")
}

/// An image that provisioning committed keeps the mount point of its input cache as an empty
/// folder, so a provisioning step inside it reads that folder as no cache.
#[test]
fn an_empty_folder_that_is_no_mount_is_not_an_input_cache() {
    let scratch = Scratch::new("input-cache", "leftover");
    fs::create_dir_all(scratch.path("app")).expect("the workspace folder");
    fs::create_dir_all(scratch.path("cache")).expect("the empty folder");
    let output = provision(
        &scratch,
        "tdnf() { echo \"tdnf $*\"; }\nln() { :; }\nprovision_engine_client",
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("tdnf install -y podman-remote"),
        "{}",
        text(&output.stdout)
    );
}

/// A mountinfo row names the mounted subtree's root before the mount point, and only the mount
/// point says that a cache is mounted.
#[test]
fn only_a_mount_point_makes_an_empty_folder_an_input_cache() {
    let scratch = Scratch::new("input-cache", "mountinfo");
    fs::create_dir_all(scratch.path("app")).expect("the workspace folder");
    fs::create_dir_all(scratch.path("cache")).expect("the empty folder");
    let has_cache = |root: &str, mount_point: &str| {
        let row = format!("36 35 98:0 {root} {mount_point} rw - ext4 /dev/root rw");
        provision(
            &scratch,
            &format!("mounts=\"$SCRATCH/mountinfo\"\necho \"{row}\" > \"$mounts\"\nhas_cache"),
        )
        .status
        .success()
    };
    assert!(has_cache("/", "$cache"));
    assert!(!has_cache("$cache", "/elsewhere"));
}

/// A Windows checkout can end the image pin's line with CRLF, and the cache it fills must hold
/// the list that a run from the committed pin, which ends with LF, looks for.
#[test]
fn the_system_key_ignores_the_pins_line_ending() {
    let scratch = Scratch::new("input-cache", "system-key");
    fs::create_dir_all(scratch.path("app")).expect("the workspace folder");
    let key = |pin: &str, body: &str| {
        scratch.write("ci/azure-linux-image", pin);
        let output = provision(&scratch, &format!("here=\"$SCRATCH/ci\"\n{body}"));
        assert!(output.status.success(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    let pin = "example.test/azurelinux/base/core:3.0";
    let lf = key(&format!("{pin}\n"), "system_key");
    // An LF pin's key is the hash of the pin's raw bytes, so caches filled from LF pins keep theirs.
    let raw = "{ cat \"$here/azure-linux-image\"; uname -m; cached_packages; } \
               | sha256sum | cut -d' ' -f1";
    assert_eq!(key(&format!("{pin}\n"), raw), lf);
    assert_eq!(key(&format!("{pin}\r\n"), "system_key"), lf);
    assert_eq!(key(&format!(" \t{pin} \t\r\n"), "system_key"), lf);
}

/// A run that finds no list for its key names that key and the keys the cache holds, so a cache
/// filled for another image or machine is easy to tell apart.
#[test]
fn restoring_names_the_system_key_it_needs_and_the_keys_the_cache_holds() {
    let scratch = Scratch::new("input-cache", "system-keys");
    fs::create_dir_all(scratch.path("app")).expect("the workspace folder");
    let restore = || {
        let output = provision(&scratch, "system_key() { echo wanted; }\nrestore_system");
        assert!(!output.status.success());
        text(&output.stderr)
    };
    let lacks = "The input cache lacks the system packages of this image under key wanted. The cache \
                 holds:";
    fs::create_dir_all(scratch.path("cache")).expect("the cache folder");
    let stderr = restore();
    assert!(stderr.contains(&format!("{lacks} none.")), "{stderr}");
    scratch.write("cache/system/other", "");
    let stderr = restore();
    assert!(stderr.contains(&format!("{lacks} other.")), "{stderr}");
}

#[test]
fn cargo_builds_offline_from_the_crates_the_cache_restores() {
    let scratch = Scratch::new("input-cache", "restore");
    let sum = pack_tiny(&scratch);
    workspace(&scratch, &sum);
    fs::create_dir_all(scratch.path("cache/sha256")).expect("the cache folder");
    fs::copy(
        scratch.path("tiny-1.0.0.crate"),
        scratch.path(&format!("cache/sha256/{sum}")),
    )
    .expect("the crate is cached");
    let output = provision(&scratch, "restore_crates");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let built = command(&scratch, env!("CARGO"))
        .args(["build", "--offline", "--locked"])
        .output()
        .expect("cargo runs");
    assert!(built.status.success(), "{}", text(&built.stderr));
}

/// An archive whose bytes don't match Cargo.lock is refused, by name, before any crate is unpacked.
#[test]
fn restoring_refuses_an_archive_that_doesnt_match_cargo_lock() {
    let scratch = Scratch::new("input-cache", "restore-corrupt");
    let sum = pack_tiny(&scratch);
    workspace(&scratch, &sum);
    let mut bytes = fs::read(scratch.path("tiny-1.0.0.crate")).expect("the crate");
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    scratch.write_bytes(&format!("cache/sha256/{sum}"), &bytes);
    let output = provision(&scratch, "restore_crates");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "The input cache's archive of crate tiny 1.0.0 doesn't match the checksum in Cargo.lock."
        ),
        "{stderr}"
    );
    assert!(
        !scratch.path("home/.cargo/input-cache").exists(),
        "a crate was unpacked: {stderr}"
    );
}

/// The restored crate lists each file's checksum, so Cargo refuses a file changed after unpacking.
#[test]
fn cargo_refuses_a_restored_crate_whose_files_changed() {
    let scratch = Scratch::new("input-cache", "restore-changed");
    let sum = pack_tiny(&scratch);
    workspace(&scratch, &sum);
    fs::create_dir_all(scratch.path("cache/sha256")).expect("the cache folder");
    fs::copy(
        scratch.path("tiny-1.0.0.crate"),
        scratch.path(&format!("cache/sha256/{sum}")),
    )
    .expect("the crate is cached");
    let output = provision(&scratch, "restore_crates");
    assert!(output.status.success(), "{}", text(&output.stderr));
    scratch.write(
        "home/.cargo/input-cache/tiny-1.0.0/src/lib.rs",
        "pub const TINY: u8 = 2;\n",
    );
    let built = command(&scratch, env!("CARGO"))
        .args(["build", "--offline", "--locked"])
        .output()
        .expect("cargo runs");
    let stderr = text(&built.stderr);
    assert!(!built.status.success(), "{stderr}");
    assert!(stderr.contains("src/lib.rs"), "{stderr}");
}

/// Cargo checks no file that the list leaves out, so `cargo_checksums` fails, and prints no list,
/// when it can't checksum the crate.
#[test]
fn checksumming_fails_and_prints_no_list_when_a_step_fails() {
    let scratch = Scratch::new("input-cache", "checksums-fail");
    scratch.write("app/crate/src/lib.rs", "pub const TINY: u8 = 1;\n");
    scratch.write("app/stub/sha256sum", "#!/bin/sh\nexit 1\n");
    for (folder, setup) in [
        ("absent", ""),
        ("crate", "chmod +x stub/sha256sum\nPATH=$PWD/stub:$PATH"),
    ] {
        // `||` turns `set -e` off in the function on every Bash, as Bash 3.2 does by itself for a
        // failed `( … )` subshell, so the function has to pass the failure on.
        let output = provision(
            &scratch,
            &format!("{setup}\ncargo_checksums {folder} SUM || exit"),
        );
        let stderr = text(&output.stderr);
        assert!(!output.status.success(), "{folder}: {stderr}");
        assert_eq!(text(&output.stdout), "", "{folder}: {stderr}");
    }
}

#[test]
fn restoring_names_the_crate_the_cache_lacks() {
    let scratch = Scratch::new("input-cache", "restore-missing");
    workspace(&scratch, &"0".repeat(64));
    fs::create_dir_all(scratch.path("cache/sha256")).expect("the cache folder");
    let output = provision(&scratch, "restore_crates");
    let stderr = text(&output.stderr);
    // The status by which the acceptance build image tells a cache gap from other failures.
    assert_eq!(output.status.code(), Some(69), "{stderr}");
    assert!(
        stderr.contains("The input cache lacks crate tiny 1.0.0. Fill it with cargo xtask input-cache <directory> crates"),
        "{stderr}"
    );
}

#[test]
fn filling_names_the_crate_the_configured_source_lacks_and_asks_no_other_registry() {
    let scratch = Scratch::new("input-cache", "fill-missing");
    workspace(&scratch, &"0".repeat(64));
    fs::create_dir_all(scratch.path("mirror")).expect("the mirror folder");
    scratch.write(
        "home/.cargo/config.toml",
        &format!(
            "[source.crates-io]\nreplace-with = \"mirror\"\n\n[source.mirror]\ndirectory = \"{}\"\n",
            scratch.path("mirror").display()
        ),
    );
    let output = command(&scratch, env!("CARGO_BIN_EXE_xtask"))
        .env("CARGO", env!("CARGO"))
        .args(["input-cache", "--manifest-path", "Cargo.toml"])
        .arg(scratch.path("cache"))
        .arg("crates")
        .output()
        .expect("xtask runs");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("The configured Cargo source couldn't supply crate tiny 1.0.0"),
        "{stderr}"
    );
    assert!(
        !scratch.path("home/.cargo/registry/index").exists(),
        "{stderr}"
    );
}

/// The SHA-512 of `present tarball` and of `absent tarball`, in the base64 of an npm integrity
/// and in hex.
const PRESENT_SHA512: &str =
    "43cy9YuC5SW5hZjuoNQgKGaxeK+AUTLZk70pPRZ3ujmw8mQAPwB2QCRUoewZaoaDhlTp7SqmjizuuuFtmeJ2lQ==";
const PRESENT_HEX: &str = "e37732f58b82e525b98598eea0d4202866b178af805132d993bd293d1677ba39b0f264003f0076402454a1ec196a86838654e9ed2aa68e2ceebae16d99e27695";
const ABSENT_SHA512: &str =
    "0VSUBMY9KKlT+8OuZkxZN5Hmw3WyzFuovtxBnvkscadmp8Gif++32UZBWwNfYrywIG07jVT4aotsp0IOhmGlbw==";
const ABSENT_HEX: &str = "d1549404c63d28a953fbc3ae664c593791e6c375b2cc5ba8bedc419ef92c71a766a7c1a27fefb7d946415b035f62bcb0206d3b8d54f86a8b6ca7420e8661a56f";

/// Writes a portal lockfile with `present`, `absent`, and a package for another OS.
fn npm_lock(scratch: &Scratch) {
    // Sixty-four bytes of 2, which no cached package has.
    let other = format!("sha512-{}Ag==", "AgIC".repeat(21));
    scratch.write(
        "app/portal/package-lock.json",
        &serde_json::json!({
            "lockfileVersion": 3,
            "packages": {
                "": { "name": "portal" },
                "node_modules/present": {
                    "version": "1.0.0",
                    "integrity": format!("sha512-{PRESENT_SHA512}"),
                },
                "node_modules/absent": {
                    "version": "2.0.0",
                    "integrity": format!("sha512-{ABSENT_SHA512}"),
                },
                "node_modules/other-os": {
                    "version": "3.0.0",
                    "os": ["darwin"],
                    "integrity": other,
                },
            },
        })
        .to_string(),
    );
}

/// The cache restores the npm packages that install on Linux and names each one it lacks.
#[test]
fn restoring_npm_packages_names_the_package_the_cache_lacks() {
    let scratch = Scratch::new("input-cache", "npm");
    scratch.write(&format!("cache/sha512/{PRESENT_HEX}"), "present tarball");
    npm_lock(&scratch);
    let output = provision(&scratch, "restore_npm");
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(69), "{stderr}");
    assert!(
        stderr.contains("The input cache lacks npm package absent@2.0.0. Fill it"),
        "{stderr}"
    );

    scratch.write(&format!("cache/sha512/{ABSENT_HEX}"), "absent tarball");
    let output = provision(&scratch, "restore_npm");
    assert!(output.status.success(), "{}", text(&output.stderr));
    let lock: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(scratch.path("app/portal/package-lock.json")).expect("the lockfile"),
    )
    .expect("the lockfile is JSON");
    let resolved = lock["packages"]["node_modules/present"]["resolved"]
        .as_str()
        .expect("the package resolves to its tarball");
    let tarball = resolved.strip_prefix("file:").expect("a file URL");
    assert_eq!(
        fs::read_to_string(tarball).expect("the tarball"),
        "present tarball"
    );
    assert!(
        lock["packages"]["node_modules/other-os"]
            .get("resolved")
            .is_none()
    );
}

/// A cached tarball whose bytes don't match the lockfile's integrity is refused, by name, and the
/// lockfile keeps its registry URLs.
#[test]
fn restoring_npm_packages_refuses_a_tarball_that_doesnt_match_the_lockfile() {
    let scratch = Scratch::new("input-cache", "npm-corrupt");
    scratch.write(&format!("cache/sha512/{PRESENT_HEX}"), "present tarball");
    scratch.write(&format!("cache/sha512/{ABSENT_HEX}"), "corrupt tarball");
    npm_lock(&scratch);
    let before = fs::read_to_string(scratch.path("app/portal/package-lock.json")).expect("lock");
    let output = provision(&scratch, "restore_npm");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "The input cache's tarball of npm package absent@2.0.0 doesn't match the integrity"
        ),
        "{stderr}"
    );
    assert_eq!(
        fs::read_to_string(scratch.path("app/portal/package-lock.json")).expect("lock"),
        before
    );
}

/// Packs the folder `name` in `pack` as a gzip-compressed tar archive, with `entry` as what the
/// archive holds, stores it in the cache under its SHA-256, and returns the digest.
fn cache_archive(scratch: &Scratch, name: &str, entry: &str) -> String {
    let packed = Command::new("tar")
        .current_dir(scratch.path(&format!("pack/{name}")))
        .args(["czf", "../archive.tar.gz", entry])
        .status()
        .expect("tar runs");
    assert!(packed.success());
    let bytes = fs::read(scratch.path("pack/archive.tar.gz")).expect("the archive is packed");
    let sum = hex(&Sha256::digest(&bytes));
    scratch.write_bytes(&format!("cache/sha256/{sum}"), &bytes);
    sum
}

/// The release and machine that the deny tests pin, with a `cargo` that runs the installed
/// stand-in, whatever machine and Cargo run the test.
const DENY_PINS: &str = "CARGO_DENY_VERSION=0.0.0\nmachine() { echo x86_64; }\n\
                         cargo() { sh \"$HOME/.cargo/bin/cargo-$1\" \"${@:2}\"; }\n";

/// Stores a stand-in `x86_64` cargo-deny release archive in the cache, which
/// `restore_deny` installs once the script's pins name it, and returns those pins.
fn cache_deny(scratch: &Scratch) -> String {
    let release = "cargo-deny-0.0.0-x86_64-unknown-linux-musl";
    scratch.write(
        &format!("pack/deny/{release}/cargo-deny"),
        "#!/bin/sh\necho stand-in cargo-deny \"$@\"\n",
    );
    let sum = cache_archive(scratch, "deny", release);
    format!("{DENY_PINS}CARGO_DENY_SHA256={sum}\n")
}

/// Restoring cargo-deny names the release archive, then the advisory database, that the cache lacks.
#[test]
fn restoring_deny_names_what_the_cache_lacks() {
    let scratch = Scratch::new("input-cache", "deny-missing");
    fs::create_dir_all(scratch.path("app")).expect("the workspace");
    let output = provision(
        &scratch,
        &format!("{DENY_PINS}CARGO_DENY_SHA256=00\nrestore_deny"),
    );
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "The input cache lacks cargo-deny-0.0.0-x86_64-unknown-linux-musl. Fill it with cargo \
             xtask input-cache <directory> deny"
        ),
        "{stderr}"
    );

    let pins = cache_deny(&scratch);
    let output = provision(&scratch, &format!("{pins}restore_deny"));
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("The input cache lacks the advisory database. Fill it"),
        "{stderr}"
    );
}

/// Filling the `deny` part reads every pin before it downloads anything, and names a pin that
/// `prepare.sh` lacks.
#[test]
fn filling_deny_names_the_pin_prepare_sh_lacks() {
    let scratch = Scratch::new("input-cache", "fill-deny-pins");
    workspace(&scratch, &"0".repeat(64));
    scratch.write(
        "app/xtask/ci/prepare.sh",
        "CARGO_DENY_VERSION=0.0.0\nCARGO_DENY_SHA256=00\n",
    );
    let output = command(&scratch, env!("CARGO_BIN_EXE_xtask"))
        .args(["input-cache", "--manifest-path", "Cargo.toml"])
        .arg(scratch.path("cache"))
        .arg("deny")
        .output()
        .expect("xtask runs");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("xtask/ci/prepare.sh doesn't set CARGO_DENY_AARCH64_SHA256"),
        "{stderr}"
    );
    assert!(!scratch.path("cache/sha256").exists(), "{stderr}");
}

/// What the files that another run left hold.
#[cfg(unix)]
const ANOTHER_RUNS: &str = "from another run";

/// Runs `cargo xtask input-cache <cache> <kind>` in the workspace and returns its output and its
/// process ID. Each stand-in, a program's name and the body of its script, comes ahead of the
/// account's programs. Another run that shares the cache and has the same process ID has left
/// `files` in the cache, where `$$` in a name is that process ID.
#[cfg(unix)]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness puts its stand-ins ahead of the account's PATH"
)]
fn fill(
    scratch: &Scratch,
    kind: &str,
    stand_ins: &[(&str, &str)],
    files: &[&str],
) -> (Output, u32) {
    let stub = scratch.path("stub");
    fs::create_dir_all(&stub).expect("the folder of stand-ins");
    for (name, script) in stand_ins {
        executable::write_executable(&stub.join(name), &format!("#!/bin/sh\n{script}"));
    }
    let account = std::env::var_os("PATH").expect("PATH is set");
    let path = std::env::join_paths(std::iter::once(stub).chain(std::env::split_paths(&account)))
        .expect("the PATH joins");
    // The shell writes the other run's files, then the task replaces it and keeps its process ID.
    let mut script = "set -e\n".to_owned();
    for file in files {
        let _ = writeln!(
            script,
            "file=\"$CACHE/{file}\"\nmkdir -p \"${{file%/*}}\"\nprintf '{ANOTHER_RUNS}' > \"$file\""
        );
    }
    script.push_str("exec \"$0\" \"$@\"\n");
    let child = command(scratch, "sh")
        .args(["-c", &script, env!("CARGO_BIN_EXE_xtask")])
        .args(["input-cache", "--manifest-path", "Cargo.toml"])
        .arg(scratch.path("cache"))
        .arg(kind)
        .env("CACHE", scratch.path("cache"))
        .env("PATH", path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh runs");
    let process = child.id();
    let output = child.wait_with_output().expect("xtask ends");
    (output, process)
}

/// The names in the cache's folder `folder`, or in the cache itself for `""`, in order.
#[cfg(unix)]
fn cached(scratch: &Scratch, folder: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(scratch.path("cache").join(folder))
        .expect("the folder is read")
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.into_string().expect("a UTF-8 name"))
        .collect();
    names.sort();
    names
}

/// Asserts that the cache's folder `folder` holds exactly the entries `names`, in any order.
#[cfg(unix)]
fn assert_holds(scratch: &Scratch, folder: &str, names: &[&str]) {
    let mut names = names.to_vec();
    names.sort_unstable();
    assert_eq!(cached(scratch, folder), names, "{folder}");
}

#[cfg(unix)]
fn assert_file(scratch: &Scratch, name: &str, expected: &str) {
    let bytes = fs::read(scratch.path("cache").join(name)).expect("the file is read");
    assert_eq!(text(&bytes), expected, "{name}");
}

/// Runs in separate containers can share a cache and have the same process ID. Filling the `npm`
/// part stores each package and leaves the other run's folder and partial file as they are. A
/// stand-in for `npm` takes the place of the registry.
#[cfg(unix)]
#[test]
fn filling_npm_leaves_what_another_run_made() {
    let scratch = Scratch::new("input-cache", "fill-npm-shared");
    workspace(&scratch, &"0".repeat(64));
    npm_lock(&scratch);
    let (output, process) = fill(
        &scratch,
        "npm",
        &[(
            "npm",
            "name=${2%@*}\nprintf '%s tarball' \"$name\" > \"$name.tgz\"\n\
             printf '[{\"filename\":\"%s.tgz\"}]' \"$name\"\n",
        )],
        &[".npm-pack-$$/present.tgz", "sha512/.partial-$$"],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let folder = format!(".npm-pack-{process}");
    let partial = format!(".partial-{process}");
    assert_holds(&scratch, "", &[&folder, "sha512"]);
    assert_holds(&scratch, &folder, &["present.tgz"]);
    assert_file(&scratch, &format!("{folder}/present.tgz"), ANOTHER_RUNS);
    assert_holds(&scratch, "sha512", &[&partial, PRESENT_HEX, ABSENT_HEX]);
    assert_file(&scratch, &format!("sha512/{partial}"), ANOTHER_RUNS);
    assert_file(
        &scratch,
        &format!("sha512/{PRESENT_HEX}"),
        "present tarball",
    );
    assert_file(&scratch, &format!("sha512/{ABSENT_HEX}"), "absent tarball");
}

/// Writes the pins of a cargo-deny release whose archive for each machine holds that machine's
/// name, and returns the archives' digests, `x86_64` first.
#[cfg(unix)]
fn deny_pins(scratch: &Scratch) -> [String; 2] {
    let sums = ["x86_64", "aarch64"].map(|bytes| hex(&Sha256::digest(bytes)));
    let [x86_64, aarch64] = &sums;
    scratch.write(
        "app/xtask/ci/prepare.sh",
        &format!(
            "CARGO_DENY_VERSION=0.0.0\nCARGO_DENY_SHA256={x86_64}\n\
             CARGO_DENY_AARCH64_SHA256={aarch64}\n"
        ),
    );
    sums
}

/// Filling the `deny` part stores the release archives and the advisory database, and leaves the
/// folder and the partial files of another run with the same process ID as they are. Stand-ins for
/// `curl` and `git` take the place of GitHub.
#[cfg(unix)]
#[test]
fn filling_deny_leaves_what_another_run_made() {
    let scratch = Scratch::new("input-cache", "fill-deny-shared");
    workspace(&scratch, &"0".repeat(64));
    let [x86_64, aarch64] = deny_pins(&scratch);
    let (output, process) = fill(
        &scratch,
        "deny",
        &[
            (
                "curl",
                "for url; do :; done\ncase $url in\n*x86_64*) printf x86_64 ;;\n\
                 *) printf aarch64 ;;\nesac > release.tar.gz\n",
            ),
            (
                "git",
                "mkdir advisory-db\nprintf advisory > advisory-db/crate.md\n",
            ),
        ],
        &[
            ".deny-$$/release.tar.gz",
            ".partial-$$",
            "sha256/.partial-$$",
        ],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    let folder = format!(".deny-{process}");
    let partial = format!(".partial-{process}");
    assert_holds(&scratch, "", &[&folder, &partial, "advisory-db", "sha256"]);
    assert_holds(&scratch, &folder, &["release.tar.gz"]);
    assert_file(&scratch, &format!("{folder}/release.tar.gz"), ANOTHER_RUNS);
    assert_file(&scratch, &partial, ANOTHER_RUNS);
    let digest = fs::read_to_string(scratch.path("cache/advisory-db")).expect("the digest");
    let database = digest.trim();
    assert_holds(&scratch, "sha256", &[&partial, &x86_64, &aarch64, database]);
    assert_file(&scratch, &format!("sha256/{partial}"), ANOTHER_RUNS);
    assert_file(&scratch, &format!("sha256/{x86_64}"), "x86_64");
    assert_file(&scratch, &format!("sha256/{aarch64}"), "aarch64");
    let archive = scratch.path(&format!("cache/sha256/{database}"));
    let bytes = fs::read(&archive).expect("the advisory database");
    assert_eq!(hex(&Sha256::digest(&bytes)), database);
    let unpacked = command(&scratch, "tar")
        .arg("-xzOf")
        .arg(&archive)
        .arg("./crate.md")
        .output()
        .expect("tar runs");
    assert!(unpacked.status.success(), "{}", text(&unpacked.stderr));
    assert_eq!(text(&unpacked.stdout), "advisory");
}

/// Filling the `deny` part again downloads a cargo-deny archive whose cached bytes don't match its
/// pin, and keeps one whose bytes do. Stand-ins for `curl` and `git` take the place of GitHub.
#[cfg(unix)]
#[test]
fn filling_deny_again_replaces_a_corrupt_release_archive() {
    let scratch = Scratch::new("input-cache", "fill-deny-corrupt");
    workspace(&scratch, &"0".repeat(64));
    let [x86_64, aarch64] = deny_pins(&scratch);
    scratch.write(&format!("cache/sha256/{x86_64}"), "corrupt");
    scratch.write(&format!("cache/sha256/{aarch64}"), "aarch64");
    // The download serves only the x86_64 release, so fetching the intact archive fails.
    let (output, _) = fill(
        &scratch,
        "deny",
        &[
            (
                "curl",
                "for url; do :; done\ncase $url in\n*x86_64*) printf x86_64 > release.tar.gz ;;\n\
                 *) exit 1 ;;\nesac\n",
            ),
            ("git", "mkdir advisory-db\n"),
        ],
        &[],
    );
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_file(&scratch, &format!("sha256/{x86_64}"), "x86_64");
}

/// A cached archive whose bytes don't match the digest that names it is refused.
#[test]
fn restoring_deny_refuses_an_archive_that_doesnt_match_its_digest() {
    let scratch = Scratch::new("input-cache", "deny-corrupt");
    fs::create_dir_all(scratch.path("app")).expect("the workspace");
    let pins = cache_deny(&scratch);
    let sum = hex(&Sha256::digest(b"the advisory database"));
    scratch.write(
        &format!("cache/sha256/{sum}"),
        "a changed advisory database",
    );
    scratch.write("cache/advisory-db", &format!("{sum}\n"));
    let output = provision(&scratch, &format!("{pins}restore_deny"));
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(
            "The input cache's copy of the advisory database doesn't match its SHA-256. Fill the \
             cache again with cargo xtask input-cache <directory> deny."
        ),
        "{stderr}"
    );
    assert!(!scratch.path("home/.cargo/advisory-dbs").exists());
}

/// cargo-deny lands on Cargo's path and the advisory database, Git folder included, where
/// cargo-deny looks for the database that `deny.toml` names by default.
#[test]
fn restoring_deny_installs_cargo_deny_and_the_advisory_database() {
    let scratch = Scratch::new("input-cache", "deny");
    fs::create_dir_all(scratch.path("app")).expect("the workspace");
    let pins = cache_deny(&scratch);
    scratch.write("pack/db/.git/HEAD", "ref: refs/heads/main\n");
    scratch.write("pack/db/crates/tiny/RUSTSEC-0000-0000.md", "an advisory\n");
    let sum = cache_archive(&scratch, "db", ".");
    scratch.write("cache/advisory-db", &format!("{sum}\n"));
    let output = provision(&scratch, &format!("{pins}restore_deny"));
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(
        text(&output.stdout).contains("stand-in cargo-deny --version"),
        "{}",
        text(&output.stdout)
    );
    let db = scratch.path("home/.cargo/advisory-dbs/advisory-db-3157b0e258782691");
    assert_eq!(
        fs::read_to_string(db.join(".git/HEAD")).expect("the Git folder"),
        "ref: refs/heads/main\n"
    );
    assert!(db.join("crates/tiny/RUSTSEC-0000-0000.md").is_file());
}

/// Commits the workspace, as the build image's checkout is, and returns the commit and its tree.
fn commit_app(scratch: &Scratch) -> (String, String) {
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "app",
        ],
    ] {
        let ran = command(scratch, "git")
            .args(args)
            .output()
            .expect("git runs");
        assert!(ran.status.success(), "{}", text(&ran.stderr));
    }
    let rev = |rev: &str| {
        let out = command(scratch, "git")
            .args(["rev-parse", rev])
            .output()
            .expect("git runs");
        text(&out.stdout).trim().to_owned()
    };
    (rev("HEAD"), rev("HEAD^{tree}"))
}

/// The channel the committed `rust-toolchain.toml` pins, which the acceptance check passes in.
fn channel() -> String {
    let pin: toml::Table = fs::read_to_string(root().join("rust-toolchain.toml"))
        .expect("the toolchain pin")
        .parse()
        .expect("the pin is TOML");
    pin["toolchain"]["channel"]
        .as_str()
        .expect("a channel")
        .to_owned()
}

/// Runs `provision.sh crates` with no input cache, as the build image's crates step does, with no
/// proxy, so cargo reaches only the source the scratch Cargo settings name.
fn provision_crates(scratch: &Scratch) -> Output {
    let (commit, tree) = commit_app(scratch);
    let mut command = command(scratch, bash());
    for proxy in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "CARGO_HTTP_PROXY",
        "CARGO_NET_OFFLINE",
    ] {
        command.env_remove(proxy);
    }
    command
        .arg("-c")
        .arg(format!(
            "set -euo pipefail\nsource \"$PROVISION\"\ncache=\"$SCRATCH/cache\"\n\
             provision_packages {commit} {tree} crates\n"
        ))
        .env("PROVISION", root().join(SCRIPT))
        .env("SCRATCH", &scratch.0)
        .env("RUSTUP_TOOLCHAIN", channel())
        .output()
        .expect("bash runs")
}

/// With an input cache, the crates step also installs cargo-deny with the advisory database, and
/// the portal's packages unless the portal is off. Stand-ins take the place of the cache restores,
/// which other tests cover, and of `npm`, so the script's own function chooses the folder.
#[test]
fn the_crates_step_installs_the_workspace_tests_needs_from_a_cache() {
    for (portal, installed) in [
        ("true", "npm\ndeny\nci --prefix portal\n"),
        ("false", "deny\n"),
    ] {
        let scratch = Scratch::new("input-cache", &format!("crates-step-{portal}"));
        let sum = pack_tiny(&scratch);
        workspace(&scratch, &sum);
        scratch.write("app/portal/package-lock.json", "{}\n");
        scratch.write_bytes(
            &format!("cache/sha256/{sum}"),
            &fs::read(scratch.path("tiny-1.0.0.crate")).expect("the crate is packed"),
        );
        let (commit, tree) = commit_app(&scratch);
        let output = command(&scratch, bash())
            .arg("-c")
            .arg(format!(
                "set -euo pipefail\nsource \"$PROVISION\"\ncache=\"$SCRATCH/cache\"\n\
                 restore_npm() {{ echo npm; }}\nrestore_deny() {{ echo deny; }}\n\
                 npm() {{ echo \"$1 $2 $3\"; }}\nportal={portal}\n\
                 provision_packages {commit} {tree} crates\n"
            ))
            .env("PROVISION", root().join(SCRIPT))
            .env("SCRATCH", &scratch.0)
            .env("RUSTUP_TOOLCHAIN", channel())
            .output()
            .expect("bash runs");
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert_eq!(text(&output.stdout), installed);
    }
}

/// Serves a sparse registry holding `tiny 1.0.0` on a loopback port, and returns its address.
fn serve_sparse(scratch: &Scratch, sum: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = format!(
        "127.0.0.1:{}",
        listener.local_addr().expect("a port").port()
    );
    let config = format!("{{\"dl\":\"http://{address}/crates/{{crate}}/{{version}}/download\"}}");
    let entry = format!(
        "{{\"name\":\"tiny\",\"vers\":\"1.0.0\",\"deps\":[],\"cksum\":\"{sum}\",\
         \"features\":{{}},\"yanked\":false}}\n"
    );
    let packed = fs::read(scratch.path("tiny-1.0.0.crate")).expect("the crate is packed");
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            let path = line.split(' ').nth(1).unwrap_or_default();
            let body = match path {
                "/config.json" => Some(config.as_bytes()),
                "/ti/ny/tiny" => Some(entry.as_bytes()),
                "/crates/tiny/1.0.0/download" => Some(packed.as_slice()),
                _ => None,
            };
            let status = if body.is_some() {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let body = body.unwrap_or_default();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body);
        }
    });
    address
}

/// The one source kind the acceptance check accepts, a sparse registry that replaces crates.io,
/// leaves crates that real Cargo resolves offline after `provision.sh crates` removes the
/// settings, as the build image's acceptance commands need, even when the image already holds
/// another registry's cache.
#[test]
fn a_sparse_registrys_crates_stay_usable_offline_after_provisioning() {
    let scratch = Scratch::new("input-cache", "sparse");
    let sum = pack_tiny(&scratch);
    workspace(&scratch, &sum);
    let address = serve_sparse(&scratch, &sum);
    scratch.write(
        "home/.cargo/config.toml",
        &format!(
            "[source.crates-io]\nreplace-with = \"mirror\"\n\n[source.mirror]\n\
             registry = \"sparse+http://{address}/\"\n"
        ),
    );
    // The toolchain image may already hold another registry's cache, named to sort first.
    for kind in ["index", "cache"] {
        scratch.write(
            &format!("home/.cargo/registry/{kind}/0.0.0.0-0000000000000000/unrelated"),
            "another registry's cache\n",
        );
    }
    let output = provision_crates(&scratch);
    assert!(output.status.success(), "{}", text(&output.stderr));
    assert!(!scratch.path("home/.cargo/config.toml").exists());
    let resolved = command(&scratch, env!("CARGO"))
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .env("RUSTUP_TOOLCHAIN", channel())
        .output()
        .expect("cargo runs");
    assert!(resolved.status.success(), "{}", text(&resolved.stderr));
}

/// A vendored directory source can't survive the settings' removal, so `provision.sh crates`
/// refuses it, pointing at the input cache, before cargo fetches anything.
#[test]
fn provisioning_refuses_a_directory_source_before_fetching() {
    let scratch = Scratch::new("input-cache", "directory");
    let sum = pack_tiny(&scratch);
    workspace(&scratch, &sum);
    fs::create_dir_all(scratch.path("vendor")).expect("the vendor folder");
    let unpacked = Command::new("tar")
        .current_dir(scratch.path("vendor"))
        .arg("xzf")
        .arg(scratch.path("tiny-1.0.0.crate"))
        .status()
        .expect("tar runs");
    assert!(unpacked.success());
    scratch.write(
        "vendor/tiny-1.0.0/.cargo-checksum.json",
        &format!("{{\"files\":{{}},\"package\":\"{sum}\"}}"),
    );
    scratch.write(
        "home/.cargo/config.toml",
        &format!(
            "[source.crates-io]\nreplace-with = \"mirror\"\n\n[source.mirror]\n\
             directory = \"{}\"\n",
            scratch
                .path("vendor")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    );
    let output = provision_crates(&scratch);
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("isn't a sparse registry"), "{stderr}");
    assert!(stderr.contains("input cache"), "{stderr}");
    assert!(scratch.path("home/.cargo/config.toml").exists(), "{stderr}");
}
