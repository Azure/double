//! Builds the container image file of a release as `cargo xtask image`. The task reads the static
//! Linux archive for the architecture of Podman's machine from a directory that `cargo xtask
//! package` wrote, builds the image that `container/Containerfile` describes around its
//! executable, saves it with `podman save --format docker-archive`, compresses it with gzip, and
//! adds the file and its line to the directory's `SHA256SUMS`.

use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use flate2::{Compression, GzBuilder};

use crate::artifact_check::{self, ENGINE};
use crate::package::{self, SUMS};
use crate::{release, workspace_root};

const USAGE: &str = "Usage: cargo xtask image [--dir <directory>] | --prepare";
pub(crate) const AZURE_CLI_VERSION: &str = "2.94.1";
const PYTHON_VERSION: &str = "3.14.11-9.azl4";
const RUNTIME_RECIPE: &str = include_str!("../../container/Runtime.Containerfile");
/// Where the runtime keeps the license texts that the Azure CLI archive lacks, one folder for each
/// package.
const BUNDLED_LICENSE_DIR: &str = "/usr/share/licenses/azure-cli-bundled";
/// The license texts of the Python packages that the archive ships without one, as `(package,
/// text)`. The runtime copies them in and its tag covers them.
const BUNDLED_LICENSES: [(&str, &str); 2] = [
    (
        "antlr4-python3-runtime",
        include_str!("../../container/licenses/antlr4-python3-runtime/LICENSE.txt"),
    ),
    (
        "wcwidth",
        include_str!("../../container/licenses/wcwidth/LICENSE.txt"),
    ),
];
/// Lists every package of the archive with its license state, then the bundled license files that
/// the image's own user can read, then the archive's notices, each part after a `---` line. The task reads the result with
/// [`unlicensed_packages`].
const LICENSE_REPORT: &str = "for d in $(find /opt/azure-cli -type d -name '*.dist-info'); do \
    if ls \"$d\" | grep -qiE '^(licen[sc]e|copying|notice)'; then s=licensed; else s=unlicensed; fi; \
    echo \"$s $(basename \"$d\" .dist-info)\"; done; \
    echo ---; for f in /usr/share/licenses/azure-cli-bundled/*/*; do [ -s \"$f\" ] && echo \"$f\"; done; \
    echo ---; cat /opt/azure-cli/ThirdPartyNotices.txt /opt/azure-cli/NOTICE.txt";

#[derive(Debug, PartialEq, Eq)]
enum Task {
    Build(Option<PathBuf>),
    Prepare,
}

/// Builds the image file for the release in `--dir`, or in `target/package` by default.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, Podman can't build or save the image, the
/// archive doesn't match `SHA256SUMS` or isn't this version's, the directory already holds the
/// image file, Podman already has an image with the image's tag, or a file can't be written.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let task = parse(args)?;
    let arch = artifact_check::engine_arch(ENGINE)?;
    let target = release::STATIC_TARGETS
        .into_iter()
        .find(|target| target.starts_with(&format!("{arch}-")))
        .ok_or_else(|| format!("No static Linux target is for {arch}."))?;
    let metadata = package::metadata()?;
    if task == Task::Prepare {
        let runtime = prepare_runtime(&metadata.target_dir, target)?;
        writeln!(io::stdout().lock(), "{runtime}")?;
        return Ok(());
    }
    let Task::Build(dir) = task else {
        return Err(USAGE.into());
    };
    let dir = dir.unwrap_or_else(|| package::default_out_dir(&metadata));
    let version = &metadata.version;
    let executable = checked_executable(&dir, version, target)?;
    let name = package::image_name(version, target);
    let tag = package::image_tag(version);
    if artifact_check::image_exists(ENGINE, &tag)? {
        return Err(format!(
            "Podman already has {tag}. Remove it with `podman rmi {tag}`, so the task can build \
             the image under that name."
        )
        .into());
    }
    let context = metadata
        .target_dir
        .join("image")
        .join(format!("{arch}-{}", std::process::id()));
    let saved = build_and_save(&context, &executable, target, &tag);
    let _ = fs::remove_dir_all(&context);
    let tar = saved?;
    let mut gzip = GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::default());
    gzip.write_all(&tar)?;
    let bytes = gzip.finish()?;
    let id = package::check_image(&name, &bytes, version, target, &executable)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(&name))
        .map_err(|error| format!("could not create {name}: {error}"))?;
    file.write_all(&bytes)?;
    let line = format!("{}  {name}\n", package::sha256_hex(&bytes));
    let sums = fs::read_to_string(dir.join(SUMS))? + &line;
    fs::write(dir.join(SUMS), sums)?;
    let mut stdout = io::stdout().lock();
    write!(stdout, "{line}")?;
    writeln!(stdout, "image {tag} {id}")?;
    writeln!(stdout, "{}", dir.display())?;
    Ok(())
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Task, String> {
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (None, ..) => Ok(Task::Build(None)),
        (Some(flag), None, None) if flag == "--prepare" => Ok(Task::Prepare),
        (Some(flag), Some(dir), None) if flag == "--dir" => {
            Ok(Task::Build(Some(PathBuf::from(dir))))
        }
        _ => Err(USAGE.into()),
    }
}

fn client_archive(target: &str) -> (&'static str, &'static str) {
    if package::image_arch(target) == "arm64" {
        (
            "arm64",
            "fc644ddb7a5539c710985d4beb22942b9acfab866799107ab41db6935ffb2fb2",
        )
    } else {
        (
            "x86_64",
            "f3b8624cf39ad26ce85d5c80a34d791992af42431878145caee1de6fb08fa933",
        )
    }
}

fn runtime_tag(target: &str) -> String {
    let (_, digest) = client_archive(target);
    tag_for(
        package::image_arch(target),
        crate::azure_linux_image(),
        digest,
        RUNTIME_RECIPE,
        &BUNDLED_LICENSES,
    )
}

/// The runtime's tag: it changes with the base image, the archive's SHA-256, the Python package,
/// the recipe, and each bundled license text, so a prepared runtime always matches its inputs.
fn tag_for(
    arch: &str,
    base: &str,
    digest: &str,
    recipe: &str,
    licenses: &[(&str, &str)],
) -> String {
    let mut identity = format!("{base}\n{AZURE_CLI_VERSION}\n{digest}\n{PYTHON_VERSION}\n{recipe}");
    for (package, text) in licenses {
        let _ = write!(identity, "\n{package}\n{text}");
    }
    format!(
        "localhost/azure-double-azure-cli:{arch}-{}",
        package::sha256_hex(identity.as_bytes())
    )
}

/// Checks the downloaded archive against its pinned SHA-256.
fn verify_archive(bytes: &[u8], digest: &str) -> Result<(), String> {
    if package::sha256_hex(bytes) == digest {
        Ok(())
    } else {
        Err("The Azure CLI archive does not match its pinned SHA-256.".into())
    }
}

/// The packages in a [`LICENSE_REPORT`] that carry no license text: no license file of their own,
/// no bundled folder, and no mention in the archive's notices. A package named `azure-*` is the
/// CLI's own and falls under the archive's `LICENSE`.
fn unlicensed_packages(report: &str) -> Result<Vec<String>, String> {
    let mut parts = report.split("\n---\n");
    let packages = parts.next().unwrap_or_default();
    let bundled = parts.next().unwrap_or_default().to_lowercase();
    let notices = parts
        .next()
        .unwrap_or_default()
        .to_lowercase()
        .replace('_', "-");
    if !packages
        .lines()
        .any(|line| line.starts_with("licensed ") || line.starts_with("unlicensed "))
    {
        return Err("The Azure CLI runtime lists no Python packages.".into());
    }
    let mut missing = Vec::new();
    for line in packages.lines() {
        let Some(("unlicensed", directory)) = line.split_once(' ') else {
            continue;
        };
        let name = directory
            .rsplit_once('-')
            .map_or(directory, |(name, _)| name)
            .to_lowercase()
            .replace('_', "-");
        let named = |text: &str| {
            text.match_indices(&name).any(|(at, _)| {
                let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-');
                !word(text[..at].chars().next_back())
                    && !word(text[at + name.len()..].chars().next())
            })
        };
        if !name.starts_with("azure-") && !named(&bundled.replace('\n', " ")) && !named(&notices) {
            missing.push(directory.to_owned());
        }
    }
    missing.sort();
    Ok(missing)
}

/// Fails when a package of the runtime's Azure CLI ships without a license text.
fn check_licenses(tag: &str) -> Result<(), Box<dyn Error>> {
    let output = Command::new(ENGINE)
        .args([
            "run",
            "--rm",
            "--network",
            "none",
            "--user",
            "65532:65532",
            "--entrypoint",
            "sh",
            tag,
            "-c",
            LICENSE_REPORT,
        ])
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "Could not list the licenses of {tag}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let missing = unlicensed_packages(&String::from_utf8_lossy(&output.stdout))?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "These packages of the Azure CLI have no license file, and neither the archive's notices \
         nor {BUNDLED_LICENSE_DIR} name them: {}. Add their license texts under container/licenses \
         and to BUNDLED_LICENSES in xtask/src/image.rs.",
        missing.join(", ")
    )
    .into())
}

fn checked_runtime(target: &str) -> Result<String, Box<dyn Error>> {
    let tag = runtime_tag(target);
    if !artifact_check::image_exists(ENGINE, &tag)? {
        return Err(
            "The Azure CLI runtime image is missing. Run `cargo xtask image --prepare` with \
                 network access before building the release image offline."
                .into(),
        );
    }
    let output = Command::new(ENGINE)
        .args([
            "image",
            "inspect",
            "--format",
            "{{.Architecture}} {{.Os}} {{index .Labels \"org.azure.double.runtime\"}}",
            &tag,
        ])
        .stdin(Stdio::null())
        .output()?;
    let expected = format!("{} linux {tag}\n", package::image_arch(target));
    if !output.status.success() || output.stdout != expected.as_bytes() {
        return Err(format!(
            "The prepared image {tag} has another architecture or runtime label: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        )
        .into());
    }
    check_licenses(&tag)?;
    Ok(tag)
}

/// Downloads the released client and builds its runtime only for this explicit online task.
fn prepare_runtime(target_dir: &Path, target: &str) -> Result<String, Box<dyn Error>> {
    let tag = runtime_tag(target);
    if artifact_check::image_exists(ENGINE, &tag)? {
        return checked_runtime(target);
    }
    let context = target_dir.join("image").join(format!(
        "runtime-{}-{}",
        package::image_arch(target),
        std::process::id()
    ));
    fs::create_dir_all(&context)?;
    let prepared = (|| -> Result<(), Box<dyn Error>> {
        let archive = context.join("azure-cli.tar.gz");
        let (arch, digest) = client_archive(target);
        let url = format!(
            "https://github.com/Azure/azure-cli/releases/download/azure-cli-{AZURE_CLI_VERSION}/\
                 azure-cli-{AZURE_CLI_VERSION}-linux-{arch}.tar.gz"
        );
        let output = Command::new("curl")
            .args([
                "--disable",
                "--fail",
                "--location",
                "--proto",
                "=https",
                "--output",
            ])
            .arg(&archive)
            .arg(url)
            .stdin(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "Could not download Azure CLI: {}",
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        verify_archive(&fs::read(&archive)?, digest)?;
        fs::write(context.join("Containerfile"), RUNTIME_RECIPE)?;
        for (package, text) in BUNDLED_LICENSES {
            let folder = context.join("licenses").join(package);
            fs::create_dir_all(&folder)?;
            fs::write(folder.join("LICENSE.txt"), text)?;
        }
        let base = format!("AZURE_LINUX_IMAGE={}", crate::azure_linux_image());
        let python = format!("PYTHON_VERSION={PYTHON_VERSION}");
        let runtime = format!("RUNTIME_IMAGE={tag}");
        let context_path = context.to_str().ok_or("the runtime's path is not UTF-8")?;
        engine(&[
            "build",
            "--platform",
            &format!("linux/{}", package::image_arch(target)),
            "--build-arg",
            &base,
            "--build-arg",
            &python,
            "--build-arg",
            &runtime,
            "--tag",
            &tag,
            context_path,
        ])
        .map_err(Into::into)
    })();
    let _ = fs::remove_dir_all(&context);
    prepared?;
    checked_runtime(target)
}

/// The executable in the archive of `version` for `target` in `dir`, after checking the archive
/// against the directory's `SHA256SUMS`, and that the directory holds no image file yet.
fn checked_executable(dir: &Path, version: &str, target: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let sums = fs::read_to_string(dir.join(SUMS))
        .map_err(|error| format!("could not read {}: {error}", dir.join(SUMS).display()))?;
    let name = package::image_name(version, target);
    if dir.join(&name).exists()
        || sums
            .lines()
            .any(|line| line.ends_with(&format!("  {name}")))
    {
        return Err(format!("{} already holds {name}.", dir.display()).into());
    }
    let archive = package::archive_name(version, target);
    let bytes = fs::read(dir.join(&archive))
        .map_err(|error| format!("could not read {}: {error}", dir.join(&archive).display()))?;
    let line = format!("{}  {archive}", package::sha256_hex(&bytes));
    if !sums.lines().any(|listed| listed == line) {
        return Err(format!("{archive} doesn't have the SHA-256 that {SUMS} lists for it.").into());
    }
    Ok(package::check_archive(&archive, &bytes, version, target)?.executable)
}

/// Builds the image in `context` with `tag`, around `executable`, for the architecture of
/// `target`, and returns the docker-archive that `podman save` writes for it. The build copies
/// the executable into the base image and runs nothing, so it needs no network.
fn build_and_save(
    context: &Path,
    executable: &[u8],
    target: &str,
    tag: &str,
) -> Result<Vec<u8>, Box<dyn Error>> {
    fs::create_dir_all(context)?;
    fs::write(context.join("azure-double"), executable)?;
    let containerfile = workspace_root().join("container/Containerfile");
    let platform = format!("linux/{}", package::image_arch(target));
    let base = format!("AZURE_DOUBLE_RUNTIME={}", checked_runtime(target)?);
    let saved = context.join("image.tar");
    let (Some(containerfile), Some(context_path), Some(saved_path)) =
        (containerfile.to_str(), context.to_str(), saved.to_str())
    else {
        return Err("the image's paths are not UTF-8".into());
    };
    engine(&[
        "build",
        "--pull=never",
        "--network",
        "none",
        "--platform",
        &platform,
        "--build-arg",
        &base,
        "--file",
        containerfile,
        "--tag",
        tag,
        context_path,
    ])?;
    // The build created the name, which didn't exist before, so the task removes it whether or
    // not the save works. `rmi` without `--force` untags an image that has other names, and
    // `--no-prune` keeps the layers it shares with other images.
    let saved_result = engine(&[
        "save",
        "--format",
        "docker-archive",
        "--output",
        saved_path,
        tag,
    ]);
    let removed = engine(&["rmi", "--no-prune", tag]);
    saved_result?;
    removed?;
    Ok(fs::read(&saved)?)
}

/// Runs Podman with `args`, its output on standard error, and fails naming the command.
fn engine(args: &[&str]) -> Result<(), String> {
    let status = Command::new(ENGINE)
        .args(args)
        .stdin(Stdio::null())
        .stdout(io::stderr())
        .status()
        .map_err(|error| format!("could not start {ENGINE}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{ENGINE} {} failed: {status}", args.join(" ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn accepts_only_the_archive_with_the_pinned_sha256() {
        let bytes = b"an archive";
        let digest = package::sha256_hex(bytes);
        assert_eq!(verify_archive(bytes, &digest), Ok(()));
        assert_eq!(
            verify_archive(b"an archivf", &digest),
            Err("The Azure CLI archive does not match its pinned SHA-256.".to_owned())
        );
        assert!(verify_archive(bytes, &"0".repeat(64)).is_err());
    }

    #[test]
    fn the_runtime_tag_follows_each_of_its_inputs() {
        let tag = |base: &str, digest: &str, recipe: &str, text: &str| {
            tag_for("arm64", base, digest, recipe, &[("wcwidth", text)])
        };
        let first = tag("base", "digest", "recipe", "text");
        assert_eq!(first, tag("base", "digest", "recipe", "text"));
        assert!(first.starts_with("localhost/azure-double-azure-cli:arm64-"));
        for changed in [
            tag("other", "digest", "recipe", "text"),
            tag("base", "other", "recipe", "text"),
            tag("base", "digest", "other", "text"),
            tag("base", "digest", "recipe", "other"),
            tag_for("arm64", "base", "digest", "recipe", &[]),
        ] {
            assert_ne!(first, changed);
        }
        assert_ne!(
            first,
            tag_for("amd64", "base", "digest", "recipe", &[("wcwidth", "text")])
        );
    }

    #[test]
    fn names_the_packages_that_have_no_license_text_anywhere() {
        let report = "licensed PyGithub-1.55\n\
            unlicensed azure_mgmt_billing-6.0.0\n\
            unlicensed isodate-0.6.1\n\
            unlicensed antlr4_python3_runtime-4.13.1\n\
            unlicensed wcwidth-0.1.7\n\
            unlicensed six-1.16.0\n\
            ---\n/usr/share/licenses/azure-cli-bundled/wcwidth/LICENSE.txt\n\
            ---\nThis software includes IsoDate 0.6.1 and a few sixth-party notes.\n";
        assert_eq!(
            unlicensed_packages(report),
            Ok(vec![
                "antlr4_python3_runtime-4.13.1".to_owned(),
                "six-1.16.0".to_owned()
            ])
        );
        assert_eq!(
            unlicensed_packages("---\n\n---\nnotices\n"),
            Err("The Azure CLI runtime lists no Python packages.".to_owned())
        );
        assert_eq!(
            unlicensed_packages("licensed a-1\n---\n\n---\n"),
            Ok(Vec::new())
        );
    }

    #[test]
    fn bundles_a_license_text_for_each_folder_under_container_licenses() {
        let mut folders: Vec<String> = fs::read_dir(workspace_root().join("container/licenses"))
            .expect("container/licenses exists")
            .map(|entry| {
                let entry = entry.expect("an entry");
                assert!(
                    entry.path().join("LICENSE.txt").is_file(),
                    "{:?} holds no LICENSE.txt",
                    entry.file_name()
                );
                entry.file_name().to_string_lossy().into_owned()
            })
            .collect();
        folders.sort();
        let mut listed: Vec<&str> = BUNDLED_LICENSES.iter().map(|(name, _)| *name).collect();
        listed.sort_unstable();
        assert_eq!(folders, listed);
    }

    #[test]
    fn parses_the_directory() {
        assert_eq!(parse(args(&[])), Ok(Task::Build(None)));
        assert_eq!(parse(args(&["--prepare"])), Ok(Task::Prepare));
        assert_eq!(
            parse(args(&["--dir", "out"])),
            Ok(Task::Build(Some(PathBuf::from("out"))))
        );
        for wrong in [
            &["--dir"][..],
            &["--out", "x"],
            &["--dir", "a", "--dir", "b"],
            &["--prepare", "--dir", "out"],
            &["--prepare", "extra"],
        ] {
            assert_eq!(parse(args(wrong)), Err(USAGE.to_owned()), "{wrong:?}");
        }
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn refuses_an_archive_that_sha256sums_does_not_list_or_an_image_already_there() {
        let dir = std::env::temp_dir().join(format!("xtask-image-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the directory is created");
        let target = release::STATIC_TARGET;
        let archive = package::archive_name("1.2.3", target);
        let executable = package::test_executable(target);
        let bytes = package::test_archive("1.2.3", target, &executable, b"l", b"n");
        fs::write(dir.join(&archive), &bytes).expect("the archive is written");
        fs::write(dir.join(SUMS), format!("{}  {archive}\n", "0".repeat(64))).expect("sums");
        let error = |dir: &Path| {
            checked_executable(dir, "1.2.3", target)
                .expect_err("the directory is refused")
                .to_string()
        };
        assert_eq!(
            error(&dir),
            format!("{archive} doesn't have the SHA-256 that {SUMS} lists for it.")
        );
        let line = format!("{}  {archive}\n", package::sha256_hex(&bytes));
        fs::write(dir.join(SUMS), &line).expect("sums");
        assert_eq!(
            checked_executable(&dir, "1.2.3", target).expect("the executable"),
            executable
        );
        let image = package::image_name("1.2.3", target);
        fs::write(dir.join(&image), "old").expect("an old image");
        assert_eq!(
            error(&dir),
            format!("{} already holds {image}.", dir.display())
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
