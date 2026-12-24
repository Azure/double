//! Provisions from an input cache in containers of the pinned image, the way an isolated run does,
//! with real system packages and a real npm tarball.
//!
//! A container with a network fills the cache the way `cargo xtask input-cache` does: it downloads
//! Node.js's system packages from the image's own repositories, and packs `is-number` from npm with
//! a lockfile that pins it. Containers with no network then install from the cache with
//! `xtask/ci/provision.sh`. The test needs Podman, and the pinned image in `DOUBLE_TEST_IMAGE`.
#[path = "support/scratch.rs"]
mod scratch;
use scratch::Scratch;

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

use sha2::{Digest, Sha256, Sha512};

/// The system packages the test installs, which the pinned image doesn't have.
const PACKAGES: &str = "nodejs24 nodejs24-npm";

/// A container this test created, removed when dropped.
struct Container(String);

impl Container {
    /// Creates a container of the pinned image that runs `script` as root, with `xtask/ci` at
    /// `/ci`.
    fn new(role: &str, network: bool, script: &str) -> Self {
        let name = format!("double-input-cache-{}-{role}", process::id());
        let mut command = Command::new("podman");
        command.args(["create", "--name", &name, "--user", "root"]);
        if !network {
            command.args(["--network", "none"]);
        }
        let created = command
            .arg(image())
            .args(["bash", "-c", script])
            .output()
            .expect("podman runs");
        assert!(created.status.success(), "{}", text(&created.stderr));
        let container = Self(name);
        container.copy_in(&root().join("xtask/ci"), "/ci");
        container
    }

    fn copy_in(&self, from: &Path, to: &str) {
        let copied = Command::new("podman")
            .arg("cp")
            .arg(from)
            .arg(format!("{}:{to}", self.0))
            .output()
            .expect("podman runs");
        assert!(copied.status.success(), "{}", text(&copied.stderr));
    }

    fn copy_out(&self, from: &str, to: &Path) {
        let copied = Command::new("podman")
            .arg("cp")
            .arg(format!("{}:{from}", self.0))
            .arg(to)
            .output()
            .expect("podman runs");
        assert!(copied.status.success(), "{}", text(&copied.stderr));
    }

    fn start(&self) -> Output {
        Command::new("podman")
            .args(["start", "--attach", &self.0])
            .output()
            .expect("podman runs")
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = Command::new("podman")
            .args(["rm", "--force", "--time", "0", &self.0])
            .output();
    }
}

/// An image this test committed, removed when dropped.
struct Image(String);

impl Drop for Image {
    fn drop(&mut self) {
        let _ = Command::new("podman")
            .args(["image", "rm", "--no-prune", &self.0])
            .output();
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn image() -> String {
    env::var("DOUBLE_TEST_IMAGE").expect("set DOUBLE_TEST_IMAGE to the pinned Azure Linux image")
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

fn checked(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}\n{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Sources the provisioning script with the test's package list.
fn script(body: &str) -> String {
    format!(
        "set -euo pipefail\nsource /ci/provision.sh\n\
         system_packages() {{ printf '%s\\n' {PACKAGES}; }}\n{body}\n"
    )
}

/// Downloads the system packages and packs the npm package into `scratch/out`, with a network.
fn fill(scratch: &Scratch) {
    let filler = Container::new(
        "fill",
        true,
        &script(
            "fill_system\n\
             tdnf install -y nodejs24-npm >/dev/null\n\
             mkdir -p /out/portal /out/npm\n\
             cd /out/portal\n\
             printf '{\"name\":\"portal\",\"private\":true,\"dependencies\":{\"is-number\":\"7.0.0\"}}' \
               > package.json\n\
             npm install --package-lock-only --no-audit --no-fund >/dev/null\n\
             cd /out/npm\n\
             npm pack is-number@7.0.0 >/dev/null",
        ),
    );
    checked(&filler.start());
    filler.copy_out("/out", &scratch.0);
}

/// Stores the downloads in `scratch/cache` as `cargo xtask input-cache` does: each file under its
/// digest, and the system packages in a list named by the key that fill-system printed. `corrupt`
/// changes a byte in the middle of the system package whose name starts with it, and lists the
/// changed file's digest, as a cache that was changed by hand would.
fn store(scratch: &Scratch, corrupt: Option<&str>) -> PathBuf {
    let cache = scratch.path(if corrupt.is_some() {
        "corrupt"
    } else {
        "cache"
    });
    for dir in ["sha256", "sha512", "system"] {
        fs::create_dir_all(cache.join(dir)).expect("the cache folder");
    }
    let out = scratch.path("out");
    let mut index = String::new();
    let mut changed = false;
    for entry in fs::read_dir(out.join("packages")).expect("the downloads") {
        let path = entry.expect("a download").path();
        let file = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 name")
            .to_owned();
        let mut bytes = fs::read(&path).expect("the package");
        if corrupt.is_some_and(|prefix| file.starts_with(prefix)) {
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            changed = true;
        }
        let sum = hex(&Sha256::digest(&bytes));
        fs::write(cache.join("sha256").join(&sum), &bytes).expect("the cached package");
        writeln!(index, "{sum} {file}").expect("a string takes the line");
    }
    assert!(
        corrupt.is_none() || changed,
        "no package starts with {corrupt:?}"
    );
    let key = fs::read_to_string(out.join("key")).expect("the key");
    fs::write(cache.join("system").join(key.trim()), index).expect("the list");

    let lock: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(out.join("portal/package-lock.json")).expect("the lockfile"),
    )
    .expect("the lockfile is JSON");
    let integrity = lock["packages"]["node_modules/is-number"]["integrity"]
        .as_str()
        .expect("the lockfile pins is-number");
    let digest = integrity.strip_prefix("sha512-").expect("a SHA-512");
    let tarball = fs::read(out.join("npm/is-number-7.0.0.tgz")).expect("the tarball");
    let sum = Sha512::digest(&tarball);
    fs::write(cache.join("sha512").join(hex(&sum)), &tarball).expect("the cached tarball");
    assert_eq!(
        base64(&sum),
        digest,
        "npm packed the tarball the lockfile pins"
    );
    cache
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |value, (index, byte)| {
                value | (u32::from(*byte) << (16 - 8 * index))
            });
        for index in 0..4 {
            if index <= chunk.len() {
                let six = usize::try_from((value >> (18 - 6 * index)) & 63).expect("six bits");
                text.push(char::from(ALPHABET[six]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Runs `body` as root in a container with no network, with `cache` at `/input-cache` and the
/// filled portal lockfile in `/portal`.
fn offline(scratch: &Scratch, role: &str, cache: &Path, body: &str) -> Output {
    let container = Container::new(role, false, &script(body));
    container.copy_in(cache, "/input-cache");
    container.copy_in(&scratch.path("out/portal"), "/portal");
    container.start()
}

#[test]
fn provisioning_installs_cached_system_and_npm_packages_with_no_network() {
    let scratch = Scratch::new("input-cache-engine", "scratch");
    fill(&scratch);

    let cache = store(&scratch, None);
    let installed = checked(&offline(
        &scratch,
        "restore",
        &cache,
        "restore_system\n\
         rpm -q --whatprovides nodejs24 nodejs24-npm >/dev/null\n\
         echo system packages installed\n\
         cd /\n\
         restore_npm\n\
         cd portal\n\
         npm ci --no-audit --no-fund\n\
         node -e 'console.log(`is-number ${require(\"is-number/package.json\").version}`)'",
    ));
    for line in ["system packages installed", "is-number 7.0.0"] {
        assert!(installed.lines().any(|seen| seen == line), "{installed}");
    }

    // The image's repositories resolve nodejs24-npm to the nodejs-npm package.
    let corrupt = store(&scratch, Some("nodejs-npm-"));
    let refused = offline(
        &scratch,
        "corrupt",
        &corrupt,
        "set +e\n\
         (set -e; restore_system)\n\
         status=$?\n\
         command -v node || echo node is not installed\n\
         exit $status",
    );
    let stdout = text(&refused.stdout);
    let stderr = text(&refused.stderr);
    assert!(!refused.status.success(), "{stdout}\n{stderr}");
    assert!(
        stderr.contains("The input cache's system package nodejs-npm-"),
        "{stderr}"
    );
    assert!(stdout.contains("node is not installed"), "{stdout}");
}

/// An empty folder mounted at `/input-cache` is an input cache, which lacks every package. The
/// image committed from that container keeps the folder, with nothing mounted, and provisioning
/// inside it has no cache.
#[test]
fn an_image_committed_with_an_input_cache_has_none() {
    let scratch = Scratch::new("input-cache-engine", "committed");
    let cache = scratch.path("empty");
    fs::create_dir_all(&cache).expect("the empty cache");
    let probe = script("has_cache && echo cache || echo no cache");

    let name = format!("double-input-cache-{}-committed", process::id());
    let mounted = Container(name.clone());
    let volume = format!("{}:/input-cache:ro", cache.display());
    let ran = Command::new("podman")
        .args([
            "run",
            "--name",
            &name,
            "--network",
            "none",
            "--user",
            "root",
        ])
        .args(["--volume", &volume, "--volume"])
        .arg(format!("{}:/ci:ro", root().join("xtask/ci").display()))
        .args(["--security-opt", "label=disable", &image()])
        .args(["bash", "-c", &probe])
        .output()
        .expect("podman runs");
    assert_eq!(checked(&ran), "cache\n");

    let saved = Image(format!("localhost/{name}"));
    checked(
        &Command::new("podman")
            .args(["commit", &mounted.0, &saved.0])
            .output()
            .expect("podman runs"),
    );
    let inside = Command::new("podman")
        .args(["run", "--rm", "--network", "none", "--user", "root"])
        .arg("--volume")
        .arg(format!("{}:/ci:ro", root().join("xtask/ci").display()))
        .args(["--security-opt", "label=disable", &saved.0])
        .args([
            "bash",
            "-c",
            &script("test -d /input-cache\nhas_cache && echo cache || echo no cache"),
        ])
        .output()
        .expect("podman runs");
    assert_eq!(checked(&inside), "no cache\n");
}
