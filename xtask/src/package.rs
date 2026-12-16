//! Builds a release of `azure-double` as `cargo xtask package`: an installer script, a `tar.gz`
//! archive with the same files, and a `SHA256SUMS` file that lists both.
//!
//! Both artifacts install the same three files under a prefix such as `/usr/local`:
//! `bin/azure-double`, and `share/doc/azure-double/LICENSE` and `THIRD-PARTY-NOTICES.txt`. The
//! installer needs only a POSIX shell and the coreutils that a minimal Linux image has, so it
//! works where `tar` and `gzip` aren't installed.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use flate2::{Compression, GzBuilder};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{cargo, notices, release, workspace_root};

/// The package whose executable a release ships.
pub const PACKAGE: &str = release::PACKAGES[0];
/// The target a release builds for.
pub const TARGET: &str = release::TARGETS[0];
/// The checksum file beside the artifacts.
pub const SUMS: &str = "SHA256SUMS";

const USAGE: &str = "Usage: cargo xtask package [--out-dir <directory>]";
const BLOCK: usize = 512;

/// The product version and the directory Cargo builds into, as `cargo metadata` reports them.
#[derive(Debug)]
pub struct Metadata {
    pub version: String,
    pub target_dir: PathBuf,
}

/// Reads the version of [`PACKAGE`] and the target directory from `cargo metadata`.
///
/// # Errors
///
/// Returns an error when `cargo metadata` fails or doesn't list the package.
pub fn metadata() -> Result<Metadata, Box<dyn Error>> {
    let output = Command::new(cargo())
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
        .current_dir(workspace_root())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("could not start cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!("cargo metadata failed: {}", output.status).into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let version = metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|package| package["name"] == PACKAGE))
        .and_then(|package| package["version"].as_str())
        .ok_or_else(|| format!("cargo metadata does not list the {PACKAGE} package"))?;
    let target_dir = metadata["target_directory"]
        .as_str()
        .ok_or("cargo metadata does not report a target directory")?;
    Ok(Metadata {
        version: version.to_owned(),
        target_dir: PathBuf::from(target_dir),
    })
}

/// The name both artifacts start with, such as `azure-double-0.1.0-x86_64-unknown-linux-gnu`.
pub fn stem(version: &str) -> String {
    format!("{PACKAGE}-{version}-{TARGET}")
}

/// The installer's file name.
pub fn installer_name(version: &str) -> String {
    format!("{}-install.sh", stem(version))
}

/// The archive's file name.
pub fn archive_name(version: &str) -> String {
    format!("{}.tar.gz", stem(version))
}

/// Where the task writes the artifacts without `--out-dir`.
pub fn default_out_dir(metadata: &Metadata) -> PathBuf {
    metadata.target_dir.join("package")
}

/// The lowercase hexadecimal SHA-256 of `bytes`, as `sha256sum` prints it.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// One installed file: its path under the prefix, its mode, and its bytes.
struct File {
    path: &'static str,
    mode: u32,
    bytes: Vec<u8>,
}

/// Builds the release and writes the installer, the archive, and `SHA256SUMS`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, the locked dependencies can't be fetched,
/// the notices are stale or can't be generated, the build fails, or a file can't be written.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let out_dir = match (args.next(), args.next(), args.next()) {
        (None, ..) => None,
        (Some(flag), Some(dir), None) if flag == "--out-dir" => Some(PathBuf::from(dir)),
        _ => return Err(USAGE.into()),
    };
    let metadata = metadata()?;
    // The notices reader runs `cargo metadata` and `cargo tree` `--offline`, so a checkout
    // whose Cargo cache doesn't yet hold the workspace's dependencies needs them fetched first.
    // Fetching before the notices, rather than relying on the build to fetch them later, keeps
    // the notices reader's `--offline` contract true on a fresh machine too.
    fetch()?;
    // The notices come next, so stale notices stop the task before the build.
    let notices = notices::checked(&workspace_root().join("Cargo.toml"))?;
    let binary = build(&["--target", TARGET])?;
    let files = [
        File {
            path: "bin/azure-double",
            mode: 0o755,
            bytes: fs::read(&binary)
                .map_err(|error| format!("could not read {}: {error}", binary.display()))?,
        },
        File {
            path: "share/doc/azure-double/LICENSE",
            mode: 0o644,
            // A Windows checkout can hold CRLF line endings; the release ships LF.
            bytes: fs::read_to_string(workspace_root().join("LICENSE.TXT"))
                .map_err(|error| format!("could not read LICENSE.TXT: {error}"))?
                .replace("\r\n", "\n")
                .into_bytes(),
        },
        File {
            path: "share/doc/azure-double/THIRD-PARTY-NOTICES.txt",
            mode: 0o644,
            bytes: notices.text.into_bytes(),
        },
    ];

    let out_dir = out_dir.unwrap_or_else(|| default_out_dir(&metadata));
    fs::create_dir_all(&out_dir)?;
    let version = &metadata.version;
    let artifacts = [
        (installer_name(version), installer(version, &files)?),
        (archive_name(version), archive(version, &files)?),
    ];
    let mut sums = String::new();
    for (name, bytes) in &artifacts {
        fs::write(out_dir.join(name), bytes)
            .map_err(|error| format!("could not write {name}: {error}"))?;
        writeln!(sums, "{}  {name}", sha256_hex(bytes))?;
    }
    fs::write(out_dir.join(SUMS), &sums)?;

    let mut stdout = io::stdout().lock();
    stdout.write_all(sums.as_bytes())?;
    writeln!(stdout, "{}", out_dir.display())?;
    Ok(())
}

/// Fetches the workspace's locked dependencies, so the notices reader's `cargo metadata` and
/// `cargo tree --offline` and the release build find every crate already in the Cargo cache.
fn fetch() -> Result<(), Box<dyn Error>> {
    let status = Command::new(cargo())
        .args(["fetch", "--locked", "--manifest-path"])
        .arg(workspace_root().join("Cargo.toml"))
        .current_dir(workspace_root())
        .status()
        .map_err(|error| format!("could not start cargo fetch: {error}"))?;
    if !status.success() {
        return Err(format!("cargo fetch failed: {status}").into());
    }
    Ok(())
}

/// Builds the release executable with the extra `cargo build` arguments, such as a
/// `--target`, and returns the path Cargo reports for it.
pub(crate) fn build(extra: &[&str]) -> Result<PathBuf, Box<dyn Error>> {
    let mut command = Command::new(cargo());
    command
        .args(["build", "--release", "--locked", "--package", PACKAGE])
        .args(extra);
    built(command, PACKAGE)
}

/// Runs a Cargo command that builds the target named `target`, and returns the path Cargo
/// reports for its executable. The Cargo process has ended when this returns.
pub(crate) fn built(mut command: Command, target: &str) -> Result<PathBuf, Box<dyn Error>> {
    let mut child = command
        .args(["--message-format", "json-render-diagnostics"])
        .current_dir(workspace_root())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start cargo to build {target}: {error}"))?;
    let stdout = child.stdout.take().ok_or("cargo has no standard output")?;
    let mut executable = None;
    let mut unread: Option<Box<dyn Error>> = None;
    for line in BufReader::new(stdout).lines() {
        let message = match line
            .map_err(Box::<dyn Error>::from)
            .and_then(|line| Ok(serde_json::from_str::<Value>(&line)?))
        {
            Ok(message) => message,
            Err(error) => {
                unread = Some(error);
                break;
            }
        };
        if message["reason"] == "compiler-artifact"
            && message["target"]["name"] == target
            && let Some(path) = message["executable"].as_str()
        {
            executable = Some(PathBuf::from(path));
        }
    }
    if let Some(error) = unread {
        // Cargo may still run, so end it before reporting the line that couldn't be read.
        let _ = child.kill();
        let _ = child.wait();
        return Err(
            format!("could not read cargo's messages while building {target}: {error}").into(),
        );
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("cargo build of {target} failed: {status}").into());
    }
    executable.ok_or_else(|| format!("cargo build reported no {target} executable").into())
}

/// The installer: a shell script followed by each file's bytes. The script copies each file
/// out of itself with `tail` and `head`, at offsets written into the script.
fn installer(version: &str, files: &[File]) -> Result<Vec<u8>, Box<dyn Error>> {
    // An offset's digit count changes the script's length, which moves every offset, so render
    // until the length stops changing.
    let mut length = 0;
    loop {
        let script = installer_script(version, files, length)?;
        if script.len() == length {
            let mut bytes = script.into_bytes();
            for file in files {
                bytes.extend_from_slice(&file.bytes);
            }
            return Ok(bytes);
        }
        length = script.len();
    }
}

fn installer_script(
    version: &str,
    files: &[File],
    script_length: usize,
) -> Result<String, Box<dyn Error>> {
    // Every file is first written beside its destination and its length checked, and only then
    // are all of them renamed over their destinations, so an interrupted or incomplete install
    // replaces nothing. `sh` has no pipefail, so the length check also catches a failed `tail`.
    // `tail -c +N` counts from 1.
    let mut copies = String::new();
    let mut moves = String::new();
    let mut staging = Vec::new();
    let mut start = script_length + 1;
    for (index, file) in files.iter().enumerate() {
        let length = file.bytes.len();
        let mode = file.mode;
        let path = file.path;
        let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
        let staged = format!("$prefix/{directory}/.{PACKAGE}.install.$$.{index}");
        writeln!(
            copies,
            "tail -c +{start} \"$0\" | head -c {length} > \"{staged}\"\n\
             [ \"$(wc -c < \"{staged}\")\" -eq {length} ] || incomplete\n\
             chmod {mode:o} \"{staged}\""
        )?;
        writeln!(moves, "mv -f \"{staged}\" \"$prefix/{path}\"")?;
        staging.push(format!("\"{staged}\""));
        start += length;
    }
    let staging = staging.join(" ");
    Ok(format!(
        r#"#!/bin/sh
# Installs {PACKAGE} {version} for {TARGET}. Run it with: sh {name}
# As root, it installs into /usr/local. As another user, it installs into ~/.local, when
# ~/.local/bin is on PATH, as it is in a login shell on Azure Linux.
set -eu
if [ ! -f "$0" ] || [ ! -r "$0" ]; then
  echo "{PACKAGE}: run this installer as: sh <file>" >&2
  exit 1
fi
incomplete() {{
  echo "{PACKAGE}: $0 is incomplete, so nothing was installed." >&2
  exit 1
}}
if [ "$(id -u)" -eq 0 ]; then
  prefix=/usr/local
else
  prefix="${{HOME:?HOME is not set}}/.local"
fi
case ":$PATH:" in
  *":$prefix/bin:"*) ;;
  *)
    echo "{PACKAGE}: $prefix/bin is not on PATH, so nothing was installed." >&2
    echo "Add $prefix/bin to PATH and run this installer again, or run it as root to install into /usr/local/bin." >&2
    exit 1
    ;;
esac
mkdir -p "$prefix/bin" "$prefix/share/doc/{PACKAGE}"
trap 'rm -f {staging}' EXIT
{copies}{moves}echo "Installed {PACKAGE} {version} in $prefix/bin/{PACKAGE}."
exit 0
"#,
        name = installer_name(version),
    ))
}

/// The archive: one directory named [`stem`] that holds the files under their prefix paths,
/// owned by root, with every entry time 0, so the same build always gives the same bytes.
fn archive(version: &str, files: &[File]) -> Result<Vec<u8>, Box<dyn Error>> {
    let stem = stem(version);
    let mut tar = Vec::new();
    // Each directory comes before its contents, once, in the order the files first need it.
    let mut directories = vec![format!("{stem}/")];
    for file in files {
        let ends = file.path.match_indices('/').map(|(at, _)| at + 1);
        for end in ends {
            let directory = format!("{stem}/{}", &file.path[..end]);
            if !directories.contains(&directory) {
                directories.push(directory);
            }
        }
    }
    for directory in &directories {
        append(&mut tar, directory, 0o755, b'5', &[])?;
    }
    for file in files {
        append(
            &mut tar,
            &format!("{stem}/{}", file.path),
            file.mode,
            b'0',
            &file.bytes,
        )?;
    }
    tar.resize(tar.len() + 2 * BLOCK, 0);
    let mut gzip = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::best());
    gzip.write_all(&tar)?;
    Ok(gzip.finish()?)
}

/// Appends one ustar entry owned by root, splitting a long path into the prefix and name fields.
fn append(
    tar: &mut Vec<u8>,
    path: &str,
    mode: u32,
    kind: u8,
    data: &[u8],
) -> Result<(), Box<dyn Error>> {
    let mut header = [0_u8; BLOCK];
    let (prefix, name) = match path.len() {
        0..=100 => ("", path),
        _ => path
            .trim_end_matches('/')
            .rfind('/')
            .map(|at| (&path[..at], &path[at + 1..]))
            .filter(|(prefix, name)| prefix.len() <= 155 && name.len() <= 100)
            .ok_or_else(|| format!("archive path {path} does not fit a ustar header"))?,
    };
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    octal(&mut header[100..108], u64::from(mode))?;
    octal(&mut header[108..116], 0)?;
    octal(&mut header[116..124], 0)?;
    octal(&mut header[124..136], u64::try_from(data.len())?)?;
    octal(&mut header[136..148], 0)?;
    header[148..156].fill(b' ');
    header[156] = kind;
    header[257..265].copy_from_slice(b"ustar\x0000");
    header[265..269].copy_from_slice(b"root");
    header[297..301].copy_from_slice(b"root");
    let checksum: u64 = header.iter().map(|&byte| u64::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{checksum:06o}\0 ").as_bytes());
    tar.extend_from_slice(&header);
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(BLOCK), 0);
    Ok(())
}

fn octal(field: &mut [u8], value: u64) -> Result<(), Box<dyn Error>> {
    let digits = format!("{value:0width$o}\0", width = field.len() - 1);
    if digits.len() != field.len() {
        return Err(format!("{value} does not fit in a tar header field").into());
    }
    field.copy_from_slice(digits.as_bytes());
    Ok(())
}
