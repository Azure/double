//! Builds a release with `cargo xtask package`, as a maintainer runs it.
//!
//! The tests need an x86-64 Linux host with `tar` and `sha256sum`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_xtask");
const TARGET: &str = "x86_64-unknown-linux-gnu";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace contains xtask")
        .to_path_buf()
}

/// A directory owned by one test in one test process. Dropping it removes only that directory.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = workspace()
            .join("target/xtask-artifact-tests")
            .join(format!("{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the scratch directory is created");
        Self(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn utf8(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

/// The target directory of the nested release builds. A separate directory keeps them off the
/// test run's own lock.
fn build_dir() -> PathBuf {
    workspace().join("target/xtask-artifact-build")
}

fn xtask(args: &[&str]) -> Output {
    Command::new(XTASK)
        .args(args)
        .env("CARGO_TARGET_DIR", build_dir())
        .current_dir(workspace())
        .output()
        .expect("xtask starts")
}

fn run(program: &str, args: &[&str], dir: &Path) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|error| panic!("could not start {program}; put it on PATH: {error}"))
}

fn succeeded(output: &Output, what: &str) -> String {
    assert!(
        output.status.success(),
        "{what} failed with {}:\n{}{}",
        output.status,
        text(&output.stdout),
        text(&output.stderr)
    );
    text(&output.stdout)
}

/// The files a release writes, by name.
struct Release {
    dir: PathBuf,
    version: String,
}

impl Release {
    fn stem(&self) -> String {
        format!("azure-double-{}-{TARGET}", self.version)
    }

    fn installer(&self) -> String {
        format!("{}-install.sh", self.stem())
    }

    fn archive(&self) -> String {
        format!("{}.tar.gz", self.stem())
    }
}

/// Runs `cargo xtask package --out-dir <out>` and reads the version from the files it wrote.
fn package(out: &Path) -> Release {
    let stdout = succeeded(&xtask(&["package", "--out-dir", utf8(out)]), "package");
    assert_eq!(
        stdout.lines().last(),
        Some(utf8(out)),
        "package reports its output directory last"
    );
    let version = fs::read_dir(out)
        .expect("the output directory exists")
        .filter_map(|entry| entry.expect("an entry").file_name().into_string().ok())
        .find_map(|name| {
            name.strip_prefix("azure-double-")?
                .strip_suffix(&format!("-{TARGET}.tar.gz"))
                .map(str::to_owned)
        })
        .expect("package wrote an archive");
    Release {
        dir: out.to_path_buf(),
        version,
    }
}

fn names(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .expect("the directory exists")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn lf(path: &Path) -> String {
    fs::read_to_string(path)
        .expect("the file is UTF-8")
        .replace("\r\n", "\n")
}

#[test]
fn archive_contents() {
    let scratch = Scratch::new("contents");
    let release = package(&scratch.path("out"));
    let (installer, archive, stem) = (release.installer(), release.archive(), release.stem());
    assert_eq!(
        names(&release.dir),
        BTreeSet::from([installer.clone(), archive.clone(), "SHA256SUMS".to_owned()])
    );

    let check = run(
        "sha256sum",
        &["--check", "--strict", "SHA256SUMS"],
        &release.dir,
    );
    assert_eq!(
        succeeded(&check, "sha256sum --check"),
        format!("{installer}: OK\n{archive}: OK\n")
    );

    let listing = succeeded(&run("tar", &["-tvzf", &archive], &release.dir), "tar -tvzf");
    let entries: Vec<(&str, &str, &str)> = listing
        .lines()
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields[0], fields[1], *fields.last().expect("a name"))
        })
        .collect();
    let doc = format!("{stem}/share/doc/azure-double");
    assert_eq!(
        entries,
        [
            ("drwxr-xr-x", "root/root", format!("{stem}/").as_str()),
            ("drwxr-xr-x", "root/root", format!("{stem}/bin/").as_str()),
            ("drwxr-xr-x", "root/root", format!("{stem}/share/").as_str()),
            (
                "drwxr-xr-x",
                "root/root",
                format!("{stem}/share/doc/").as_str()
            ),
            ("drwxr-xr-x", "root/root", format!("{doc}/").as_str()),
            (
                "-rwxr-xr-x",
                "root/root",
                format!("{stem}/bin/azure-double").as_str()
            ),
            ("-rw-r--r--", "root/root", format!("{doc}/LICENSE").as_str()),
            (
                "-rw-r--r--",
                "root/root",
                format!("{doc}/THIRD-PARTY-NOTICES.txt").as_str()
            ),
        ]
    );

    // The archive unpacks into a prefix, as the install section of docs/cli.md shows.
    let prefix = scratch.path("prefix");
    fs::create_dir(&prefix).expect("the prefix is created");
    succeeded(
        &run(
            "tar",
            &[
                "-xzf",
                utf8(&release.dir.join(&archive)),
                "-C",
                utf8(&prefix),
                "--strip-components=1",
            ],
            &scratch.0,
        ),
        "tar -xzf",
    );
    let version = run(
        utf8(&prefix.join("bin/azure-double")),
        &["--version"],
        &prefix,
    );
    assert_eq!(
        succeeded(&version, "azure-double --version"),
        format!("azure-double {}\n", release.version)
    );
    let docs = prefix.join("share/doc/azure-double");
    let license = fs::read(docs.join("LICENSE")).expect("the license is unpacked");
    assert!(
        !license.contains(&b'\r'),
        "LICENSE ships with CR line endings"
    );
    assert_eq!(text(&license), lf(&workspace().join("LICENSE.TXT")));
    assert_eq!(
        lf(&docs.join("THIRD-PARTY-NOTICES.txt")),
        lf(&workspace().join("THIRD-PARTY-NOTICES.txt")),
        "the archive ships the committed notices"
    );

    let again = package(&scratch.path("again"));
    for name in [installer, archive, "SHA256SUMS".to_owned()] {
        assert!(
            fs::read(release.dir.join(&name)).expect("the first build")
                == fs::read(again.dir.join(&name)).expect("the second build"),
            "two packages of the same build differ in {name}"
        );
    }
}
