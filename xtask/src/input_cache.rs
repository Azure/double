//! Fills a local, content-addressed cache with the locked inputs of an isolated run: the crates
//! that `Cargo.lock` pins, the cargo-deny releases that `xtask/ci/prepare.sh` pins with the
//! advisory database cargo-deny reads, the packages that `portal/package-lock.json` pins, and the
//! system packages that `xtask/ci/prepare.sh` installs.
//!
//! Cargo, npm, Git, and Podman download with the settings of the account that runs the task, so
//! when those settings name a mirror, the crates, npm packages, and system packages come from it,
//! and the task asks no other registry for them. The `deny` part downloads the cargo-deny release
//! archives from GitHub with `curl`, whatever the account's mirror settings are. The task stores
//! each file as `<directory>/<algorithm>/<hex digest>` after checking the digest that the lockfile
//! or pin records. `cargo xtask ci --runtime podman` mounts the directory
//! that `DOUBLE_INPUT_CACHE` names into its provisioning container, where
//! `xtask/ci/provision.sh` installs from it without a registry.

use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{self, Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256, Sha512};

use crate::watcher::{Watcher, unique_folder, unique_suffix};
use crate::{cargo, workspace_root};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask input-cache [--manifest-path <Cargo.toml>] <directory> [crates] [deny] [npm] [system]";

const KINDS: [&str; 4] = ["crates", "deny", "npm", "system"];

/// The machines whose cargo-deny release `xtask/ci/provision.sh` installs from the cache, as
/// Rust's target names spell them, with the `xtask/ci/prepare.sh` variable that pins each release
/// archive's SHA-256.
const DENY_RELEASES: [(&str, &str); 2] = [
    ("x86_64", "CARGO_DENY_SHA256"),
    ("aarch64", "CARGO_DENY_AARCH64_SHA256"),
];

/// The advisory database that cargo-deny reads when `deny.toml` names none.
const ADVISORY_DB: &str = "https://github.com/rustsec/advisory-db";

/// Fills the cache with the kinds of input the arguments name, or with all four.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, a download fails, or a downloaded file
/// doesn't match its lockfile. The error names each package the configured source couldn't
/// supply.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<()> {
    let mut args = args.into_iter();
    let mut manifest = None;
    let mut directory = None;
    let mut kinds = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--manifest-path" {
            manifest = Some(PathBuf::from(args.next().ok_or(USAGE)?));
        } else if directory.is_none() {
            directory = Some(PathBuf::from(arg));
        } else {
            let kind = arg
                .to_str()
                .filter(|kind| KINDS.contains(kind))
                .ok_or(USAGE)?;
            kinds.push(kind.to_owned());
        }
    }
    let directory = directory.ok_or(USAGE)?;
    if kinds.is_empty() {
        kinds = KINDS.map(str::to_owned).to_vec();
    }
    let manifest = path::absolute(manifest.unwrap_or_else(|| workspace_root().join("Cargo.toml")))?;
    let root = manifest
        .parent()
        .ok_or("the manifest path has no parent directory")?;
    fs::create_dir_all(&directory)?;
    let directory = path::absolute(directory)?;
    for kind in kinds {
        match kind.as_str() {
            "crates" => crates(&manifest, &directory)?,
            "deny" => deny(root, &directory)?,
            "npm" => npm(&root.join("portal/package-lock.json"), &directory)?,
            _ => system(root, &directory)?,
        }
        writeln!(io::stdout(), "ok {kind}")?;
    }
    Ok(())
}

/// A registry crate that `Cargo.lock` pins.
struct Crate {
    name: String,
    version: String,
    checksum: String,
}

impl Crate {
    fn label(&self) -> String {
        format!("crate {} {}", self.name, self.version)
    }
}

fn locked_crates(lock: &Path) -> Result<Vec<Crate>> {
    let text = fs::read_to_string(lock)
        .map_err(|error| format!("cannot read {}: {error}", lock.display()))?;
    let lock: toml::Table = toml::from_str(&text)?;
    let field = |package: &toml::Table, key: &str| {
        package
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let mut crates = Vec::new();
    for package in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(package) = package.as_table() else {
            continue;
        };
        if let (Some(name), Some(version), Some(checksum)) = (
            field(package, "name"),
            field(package, "version"),
            field(package, "checksum"),
        ) {
            crates.push(Crate {
                name,
                version,
                checksum,
            });
        }
    }
    Ok(crates)
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn cargo_home() -> Result<PathBuf> {
    if let Some(home) = env::var_os("CARGO_HOME") {
        return Ok(home.into());
    }
    let home = env::var_os("HOME").ok_or("neither CARGO_HOME nor HOME is set")?;
    Ok(Path::new(&home).join(".cargo"))
}

/// Whether `text` names `name` as a whole word, as Cargo's errors quote a crate.
fn mentions(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    text.match_indices(name).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(word)
            && !text[at + name.len()..].chars().next().is_some_and(word)
    })
}

/// Downloads the locked crates with `cargo fetch`, which uses the account's Cargo settings, and
/// copies each one from Cargo's download cache into the input cache.
fn crates(manifest: &Path, directory: &Path) -> Result<()> {
    let lock = manifest.with_file_name("Cargo.lock");
    let crates = locked_crates(&lock)?;
    let fetch = Command::new(cargo())
        .args(["fetch", "--locked", "--manifest-path"])
        .arg(manifest)
        .output()?;
    let downloads = cargo_home()?.join("registry/cache");
    let mut missing = Vec::new();
    for locked in &crates {
        let blob = directory.join("sha256").join(&locked.checksum);
        if blob.is_file() {
            continue;
        }
        match downloaded(&downloads, locked)? {
            Some(bytes) => store(&blob, &bytes)?,
            None => missing.push(locked),
        }
    }
    if !fetch.status.success() {
        let log = String::from_utf8_lossy(&fetch.stderr);
        let named: Vec<String> = missing
            .iter()
            .filter(|locked| mentions(&log, &locked.name))
            .map(|locked| locked.label())
            .collect();
        let named = if named.is_empty() {
            "the crate that Cargo's error names".to_owned()
        } else {
            named.join(", ")
        };
        return Err(format!(
            "{log}\nThe configured Cargo source couldn't supply {named}, which {} pins. \
             A mirror may not have a new release yet, or may refuse the crate. \
             Nothing was downloaded from another registry.",
            lock.display()
        )
        .into());
    }
    if let Some(first) = missing.first() {
        return Err(format!(
            "{} isn't in Cargo's download cache, {}, after cargo fetch. The Cargo source must be \
             a registry that Cargo downloads crates from.",
            first.label(),
            downloads.display()
        )
        .into());
    }
    Ok(())
}

/// Reads the crate from Cargo's download cache when a copy there has the locked checksum.
fn downloaded(downloads: &Path, locked: &Crate) -> Result<Option<Vec<u8>>> {
    let Ok(registries) = fs::read_dir(downloads) else {
        return Ok(None);
    };
    let file = format!("{}-{}.crate", locked.name, locked.version);
    for registry in registries {
        let Ok(bytes) = fs::read(registry?.path().join(&file)) else {
            continue;
        };
        if hex(&Sha256::digest(&bytes)) == locked.checksum {
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

/// A package that `package-lock.json` pins, with the integrity the lockfile records for it.
struct Package {
    name: String,
    version: String,
    algorithm: String,
    digest: Vec<u8>,
}

/// The name of npm's architecture for this machine, as package manifests list it in `cpu`.
fn npm_cpu() -> &'static str {
    match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// Whether npm installs a package with these `os`, `cpu`, or `libc` limits on Linux with the
/// GNU C library on this machine. A value that starts with `!` excludes a platform.
fn installs(limit: Option<&serde_json::Value>, value: &str) -> bool {
    let Some(list) = limit.and_then(serde_json::Value::as_array) else {
        return true;
    };
    let list: Vec<&str> = list.iter().filter_map(serde_json::Value::as_str).collect();
    if list
        .iter()
        .any(|entry| entry.strip_prefix('!') == Some(value))
    {
        return false;
    }
    let allowed: Vec<&&str> = list
        .iter()
        .filter(|entry| !entry.starts_with('!'))
        .collect();
    allowed.is_empty() || allowed.iter().any(|entry| **entry == value)
}

fn locked_packages(lock: &Path) -> Result<Vec<Package>> {
    let text = fs::read_to_string(lock)
        .map_err(|error| format!("cannot read {}: {error}", lock.display()))?;
    let lock: serde_json::Value = serde_json::from_str(&text)?;
    let mut packages = Vec::new();
    let entries = lock
        .get("packages")
        .and_then(serde_json::Value::as_object)
        .ok_or("package-lock.json has no packages")?;
    for (key, entry) in entries {
        let text = |field: &str| entry.get(field).and_then(serde_json::Value::as_str);
        let (Some(integrity), Some(version)) = (text("integrity"), text("version")) else {
            continue;
        };
        if entry.get("link").is_some() || entry.get("inBundle").is_some() {
            continue;
        }
        if !installs(entry.get("os"), "linux")
            || !installs(entry.get("cpu"), npm_cpu())
            || !installs(entry.get("libc"), "glibc")
        {
            continue;
        }
        let name = text("name")
            .or_else(|| key.rsplit("node_modules/").next())
            .ok_or("a package-lock.json entry has no name")?;
        let first = integrity.split_whitespace().next().unwrap_or_default();
        let (algorithm, encoded) = first
            .split_once('-')
            .ok_or_else(|| format!("{name}@{version} has no integrity algorithm"))?;
        packages.push(Package {
            name: name.to_owned(),
            version: version.to_owned(),
            algorithm: algorithm.to_owned(),
            digest: base64(encoded)
                .ok_or_else(|| format!("{name}@{version} has an integrity that isn't base64"))?,
        });
    }
    Ok(packages)
}

/// Downloads each locked package with `npm pack`, which uses the account's npm settings,
/// including `registry` and `replace-registry-host`, and stores the tarball by its locked digest.
fn npm(lock: &Path, directory: &Path) -> Result<()> {
    let packages = locked_packages(lock)?;
    let scratch = unique_folder(directory, ".npm-pack")?;
    let result = packages
        .iter()
        .try_for_each(|package| pack(package, directory, &scratch));
    fs::remove_dir_all(&scratch)?;
    result
}

fn pack(package: &Package, directory: &Path, scratch: &Path) -> Result<()> {
    let blob = directory
        .join(&package.algorithm)
        .join(hex(&package.digest));
    if blob.is_file() {
        return Ok(());
    }
    let spec = format!("{}@{}", package.name, package.version);
    let packed = Command::new("npm")
        .args([
            "pack",
            &spec,
            "--json",
            "--ignore-scripts",
            "--pack-destination",
        ])
        .arg(scratch)
        .current_dir(scratch)
        .output()?;
    if !packed.status.success() {
        return Err(format!(
            "{}\nThe configured npm registry couldn't supply {spec}. A mirror may not have a new \
             release yet, or may refuse the package. Nothing was downloaded from another registry.",
            String::from_utf8_lossy(&packed.stderr)
        )
        .into());
    }
    let report: serde_json::Value = serde_json::from_slice(&packed.stdout)?;
    let field = |key: &str| report[0][key].as_str().map(str::to_owned);
    let file = field("filename").ok_or("npm pack named no file")?;
    let bytes = fs::read(scratch.join(&file))?;
    fs::remove_file(scratch.join(&file))?;
    let sha512 = Sha512::digest(&bytes).to_vec();
    // npm reports the SHA-1 it computed for the same file, which this check ties to the bytes
    // through the SHA-512 that both sides compute.
    let reported =
        field("integrity").and_then(|value| value.strip_prefix("sha512-").and_then(base64));
    let matches = match package.algorithm.as_str() {
        "sha512" => sha512 == package.digest,
        "sha1" => {
            reported.as_deref() == Some(sha512.as_slice())
                && field("shasum").as_deref() == Some(hex(&package.digest).as_str())
        }
        other => return Err(format!("{spec} uses integrity algorithm {other}").into()),
    };
    if !matches {
        return Err(format!(
            "{spec} from the configured npm registry doesn't match the integrity in \
             package-lock.json"
        )
        .into());
    }
    store(&blob, &bytes)
}

/// Downloads the cargo-deny release archive for each machine in [`DENY_RELEASES`] from GitHub, as
/// `xtask/ci/prepare.sh` does, checks it against the SHA-256 that script pins, and stores it under
/// that digest. It downloads an archive again when the cached copy doesn't match the digest. Then
/// stores the advisory database, as [`advisory_db`] describes.
fn deny(root: &Path, directory: &Path) -> Result<()> {
    let script = fs::read_to_string(root.join("xtask/ci/prepare.sh"))?;
    let pin = |name: &str| -> Result<String> {
        crate::dev_container::script_variable(&script, name)?
            .ok_or_else(|| format!("xtask/ci/prepare.sh doesn't set {name}").into())
    };
    let version = pin("CARGO_DENY_VERSION")?;
    let sums = DENY_RELEASES
        .iter()
        .map(|(_, variable)| pin(variable))
        .collect::<Result<Vec<_>>>()?;
    let scratch = unique_folder(directory, ".deny")?;
    let result = (|| {
        for ((machine, variable), sum) in DENY_RELEASES.iter().zip(&sums) {
            let blob = directory.join("sha256").join(sum);
            // `provision.sh` refuses a copy that doesn't match and asks for this fill.
            if fs::read(&blob).is_ok_and(|bytes| hex(&Sha256::digest(bytes)) == *sum) {
                continue;
            }
            let url = format!(
                "https://github.com/EmbarkStudios/cargo-deny/releases/download/{version}/\
                 cargo-deny-{version}-{machine}-unknown-linux-musl.tar.gz"
            );
            succeeds(
                Command::new("curl")
                    .args(["--proto", "=https", "--tlsv1.2", "--fail", "--silent"])
                    .args(["--show-error", "--location", "--retry", "5", "--output"])
                    .arg("release.tar.gz")
                    .arg(&url)
                    .current_dir(&scratch),
            )
            .map_err(|error| format!("{url} couldn't be downloaded: {error}"))?;
            let bytes = fs::read(scratch.join("release.tar.gz"))?;
            if hex(&Sha256::digest(&bytes)) != *sum {
                return Err(
                    format!("{url} doesn't match {variable} in xtask/ci/prepare.sh").into(),
                );
            }
            store(&blob, &bytes)?;
        }
        advisory_db(ADVISORY_DB, &scratch, directory)
    })();
    fs::remove_dir_all(&scratch)?;
    result
}

/// Clones the newest commit of the advisory database at `url` with Git, which uses the account's
/// settings, packs the clone with its Git folder into a gzip-compressed tar archive, stores the
/// archive under its SHA-256, and writes that digest to the cache's `advisory-db` file, which
/// `xtask/ci/provision.sh` reads. cargo-deny refuses a database whose newest commit is older than
/// its staleness limit, so the cache needs this part filled again before then.
fn advisory_db(url: &str, scratch: &Path, directory: &Path) -> Result<()> {
    // Relative paths, because Git for Windows' tar reads a drive letter as a remote host.
    succeeds(
        Command::new("git")
            .args([
                "-c",
                "core.autocrlf=false",
                "clone",
                "--quiet",
                "--depth",
                "1",
                url,
            ])
            .arg("advisory-db")
            .current_dir(scratch),
    )
    .map_err(|error| format!("the advisory database at {url} couldn't be cloned: {error}"))?;
    succeeds(
        Command::new("tar")
            .args(["-czf", "advisory-db.tar.gz", "-C", "advisory-db", "."])
            .current_dir(scratch),
    )?;
    let bytes = fs::read(scratch.join("advisory-db.tar.gz"))?;
    let digest = hex(&Sha256::digest(&bytes));
    store(&directory.join("sha256").join(&digest), &bytes)?;
    store(
        &directory.join("advisory-db"),
        format!("{digest}\n").as_bytes(),
    )
}

/// Runs `command` and fails with its exit status unless it succeeds.
fn succeeds(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        let program = command.get_program().display();
        return Err(format!("{program} failed: {status}").into());
    }
    Ok(())
}

/// Downloads the system packages, and the packages they need that the pinned image lacks, into a
/// folder of this run's own, stores them, and removes the folder.
fn system(root: &Path, directory: &Path) -> Result<()> {
    let scratch = unique_folder(directory, ".system")?;
    // A killed task would leave the folder.
    let watcher = Watcher::start(&[OsStr::new("rm"), OsStr::new("-rf"), scratch.as_os_str()]);
    let downloads = scratch.join("out");
    let result =
        download_system(root, &downloads).and_then(|()| store_system(&downloads, directory));
    let removed = fs::remove_dir_all(&scratch);
    watcher.release();
    result?;
    Ok(removed?)
}

/// Downloads the system packages into the new folder `downloads` from the pinned image's own
/// package repositories, in a container of that image. The task copies the scripts in and the
/// downloads out, so the engine can run on another machine.
fn download_system(root: &Path, downloads: &Path) -> Result<()> {
    let image = fs::read_to_string(root.join("xtask/ci/azure-linux-image"))?;
    // The name only tells a person what the container is for. Another container can take it once
    // this one is gone, so everything after `podman create` uses the ID.
    let created = Command::new("podman")
        .args(["create", "--name"])
        .arg(format!("double-input-cache-{}", unique_suffix()))
        .args([image.trim(), "bash", "/ci/provision.sh", "fill-system"])
        .stderr(Stdio::inherit())
        .output()?;
    if !created.status.success() {
        return Err(format!("podman create failed: {}", created.status).into());
    }
    let id = String::from_utf8(created.stdout)?;
    let id = id.trim();
    if id.is_empty() {
        return Err("podman create printed no container ID".into());
    }
    let podman = |args: &[&OsStr]| -> Result<()> {
        let status = Command::new("podman").args(args).status()?;
        if !status.success() {
            return Err(format!("podman {} failed: {status}", args[0].display()).into());
        }
        Ok(())
    };
    let os = OsStr::new;
    let remove = [os("rm"), os("--force"), os(id)];
    // A killed task would leave the container.
    let watcher = Watcher::start(&[os("podman"), remove[0], remove[1], remove[2]]);
    let result = (|| {
        podman(&[
            os("cp"),
            root.join("xtask/ci").as_os_str(),
            os(&format!("{id}:/ci")),
        ])?;
        podman(&[os("start"), os("--attach"), os(id)]).map_err(|error| {
            format!("the image's package repositories couldn't supply the system packages: {error}")
        })?;
        podman(&[os("cp"), os(&format!("{id}:/out")), downloads.as_os_str()])
    })();
    let removed = podman(&remove);
    watcher.release();
    result.and(removed)
}

/// Stores each package that `fill-system` downloaded by its SHA-256, and writes the index that
/// `provision.sh system` installs from, under the key that names the image, the machine, and the
/// package list.
fn store_system(downloads: &Path, directory: &Path) -> Result<()> {
    let key = fs::read_to_string(downloads.join("key"))?;
    let key = key.trim();
    if key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("fill-system wrote an invalid key: {key}").into());
    }
    let mut index = String::new();
    for entry in fs::read_dir(downloads.join("packages"))? {
        let path = entry?.path();
        // provision.sh installs the files that match *.rpm.
        let file = path
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|_| path.extension().is_some_and(|extension| extension == "rpm"))
            .ok_or_else(|| format!("fill-system downloaded {}", path.display()))?;
        let bytes = fs::read(&path)?;
        let digest = hex(&Sha256::digest(&bytes));
        store(&directory.join("sha256").join(&digest), &bytes)?;
        writeln!(index, "{digest} {file}")?;
    }
    store(&directory.join("system").join(key), index.as_bytes())
}

/// Writes a cache file under a temporary name and renames it, so a reader sees the whole file or
/// none.
fn store(blob: &Path, bytes: &[u8]) -> Result<()> {
    let folder = blob.parent().ok_or("a cache file has no folder")?;
    fs::create_dir_all(folder)?;
    let partial = folder.join(format!(".partial-{}", unique_suffix()));
    fs::write(&partial, bytes)?;
    fs::rename(&partial, blob)?;
    Ok(())
}

/// The bytes as lowercase hexadecimal digits.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Decodes standard base64 with padding, as npm writes integrity values.
fn base64(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let text = text.trim_end_matches('=');
    let mut bytes = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for symbol in text.bytes() {
        let value = ALPHABET.iter().position(|&letter| letter == symbol)?;
        buffer = (buffer << 6) | u32::try_from(value).ok()?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::{installs, mentions};

    #[test]
    fn a_crate_is_mentioned_only_as_a_whole_name() {
        let log = "failed to select a version for the requirement `serde = \"=1.0.1\"`";
        assert!(mentions(log, "serde"));
        assert!(!mentions(log, "serde_json"));
        assert!(!mentions(
            "no matching package named `serde_json` found",
            "serde"
        ));
    }

    #[test]
    fn npm_platform_limits_follow_the_lockfile() {
        let list = |values: &[&str]| Some(serde_json::json!(values));
        assert!(installs(None, "linux"));
        assert!(installs(list(&["linux", "darwin"]).as_ref(), "linux"));
        assert!(!installs(list(&["darwin"]).as_ref(), "linux"));
        assert!(!installs(list(&["!linux"]).as_ref(), "linux"));
        assert!(installs(list(&["!win32"]).as_ref(), "linux"));
    }
}
