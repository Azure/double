//! Tests for the input cache: `cargo xtask input-cache`, which fills it, and the functions of
//! `xtask/ci/provision.sh` that install from it.
//!
//! Each test builds a workspace in a scratch folder whose one dependency, `tiny 1.0.0`, exists
//! only as a `.crate` file the test packs. Cargo runs with its home in the scratch folder, so no
//! test reads the account's Cargo settings or uses a network.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

use sha2::{Digest, Sha256};

const SCRIPT: &str = "xtask/ci/provision.sh";

/// A folder this test run created, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir();
        for attempt in 0.. {
            let dir = base.join(format!("input-cache-{name}-{}-{attempt}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create {}: {error}", dir.display()),
            }
        }
        unreachable!("some attempt finds a free name")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().expect("a file has a folder")).expect("folder");
        fs::write(&file, text).expect("the file is written");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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

/// Sources the script, points it at the cache in the scratch folder, and runs `body` in the
/// workspace.
fn provision(scratch: &Scratch, body: &str) -> Output {
    command(scratch, "bash")
        .arg("-c")
        .arg(format!(
            "set -euo pipefail\nsource \"$PROVISION\"\ncache=\"$SCRATCH/cache\"\n{body}\n"
        ))
        .env("PROVISION", root().join(SCRIPT))
        .env("SCRATCH", &scratch.0)
        .output()
        .expect("bash runs")
}

#[test]
fn cargo_builds_offline_from_the_crates_the_cache_restores() {
    let scratch = Scratch::new("restore");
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

#[test]
fn restoring_names_the_crate_the_cache_lacks() {
    let scratch = Scratch::new("restore-missing");
    workspace(&scratch, &"0".repeat(64));
    fs::create_dir_all(scratch.path("cache/sha256")).expect("the cache folder");
    let output = provision(&scratch, "restore_crates");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("The input cache lacks crate tiny 1.0.0. Fill it with cargo xtask input-cache <directory> crates"),
        "{stderr}"
    );
}

#[test]
fn filling_names_the_crate_the_configured_source_lacks_and_asks_no_other_registry() {
    let scratch = Scratch::new("fill-missing");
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

/// The SHA-512 of `present tarball`, in the base64 of an npm integrity and in hex.
const PRESENT_SHA512: &str =
    "43cy9YuC5SW5hZjuoNQgKGaxeK+AUTLZk70pPRZ3ujmw8mQAPwB2QCRUoewZaoaDhlTp7SqmjizuuuFtmeJ2lQ==";
const PRESENT_HEX: &str = "e37732f58b82e525b98598eea0d4202866b178af805132d993bd293d1677ba39b0f264003f0076402454a1ec196a86838654e9ed2aa68e2ceebae16d99e27695";

/// The cache restores the npm packages that install on Linux and names each one it lacks.
#[test]
fn restoring_npm_packages_names_the_package_the_cache_lacks() {
    let scratch = Scratch::new("npm");
    scratch.write(&format!("cache/sha512/{PRESENT_HEX}"), "present tarball");
    // Sixty-four bytes of 1 and of 2, which no cached package has.
    let absent = format!("sha512-{}AQ==", "AQEB".repeat(21));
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
                "node_modules/absent": { "version": "2.0.0", "integrity": absent },
                "node_modules/other-os": {
                    "version": "3.0.0",
                    "os": ["darwin"],
                    "integrity": other,
                },
            },
        })
        .to_string(),
    );
    let output = provision(&scratch, "restore_npm");
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("The input cache lacks npm package absent@2.0.0. Fill it"),
        "{stderr}"
    );

    scratch.write(
        &format!("cache/sha512/{}", "01".repeat(64)),
        "absent tarball",
    );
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
