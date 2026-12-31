//! Builds the container image file of a release as `cargo xtask image`. The task reads the static
//! Linux archive for the architecture of Podman's machine from a directory that `cargo xtask
//! package` wrote, builds the image that `container/Containerfile` describes around its
//! executable, saves it with `podman save --format docker-archive`, gives the saved image the
//! release name, compresses it with gzip, and adds the file and its line to the directory's
//! `SHA256SUMS`.

use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use flate2::{Compression, GzBuilder};

use crate::artifact_check::{self, ENGINE};
use crate::package::{self, SUMS};
use crate::watcher::{Watcher, unique_folder, unique_suffix};
use crate::{release, workspace_root};

const USAGE: &str = "Usage: cargo xtask image [--dir <directory>]";

/// Builds the image file for the release in `--dir`, or in `target/package` by default.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, Podman can't build or save the image, the
/// archive doesn't match `SHA256SUMS` or isn't this version's, the directory already holds the
/// image file, or a file can't be written.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let dir = parse(args)?;
    let arch = artifact_check::engine_arch(ENGINE)?;
    let target = release::STATIC_TARGETS
        .into_iter()
        .find(|target| target.starts_with(&format!("{arch}-")))
        .ok_or_else(|| format!("No static Linux target is for {arch}."))?;
    let metadata = package::metadata()?;
    let dir = dir.unwrap_or_else(|| package::default_out_dir(&metadata));
    let version = &metadata.version;
    let executable = checked_executable(&dir, version, target)?;
    let name = package::image_name(version, target);
    let tag = package::image_tag(version);
    let context = unique_folder(&metadata.target_dir.join("image"), arch)?;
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

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<PathBuf>, String> {
    let mut args = args.into_iter();
    match (args.next(), args.next(), args.next()) {
        (None, ..) => Ok(None),
        (Some(flag), Some(dir), None) if flag == "--dir" => Ok(Some(PathBuf::from(dir))),
        _ => Err(USAGE.into()),
    }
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

/// A new name for one run to build under.
fn build_name() -> String {
    format!("localhost/azure-double-build:{}", unique_suffix())
}

/// Builds the image in the empty folder `context`, around `executable`, for the architecture of
/// `target`, and returns its docker-archive, which names it `tag`. Podman's storage is shared with
/// other runs, so there the image only has this run's build name, and the archive gets `tag` after
/// the save. The build copies the executable into an empty image and runs nothing, so it needs no
/// network.
fn build_and_save(
    context: &Path,
    executable: &[u8],
    target: &str,
    tag: &str,
) -> Result<Vec<u8>, Box<dyn Error>> {
    fs::write(context.join("azure-double"), executable)?;
    let containerfile = workspace_root().join("container/Containerfile");
    let platform = format!("linux/{}", package::image_arch(target));
    let saved = context.join("image.tar");
    let (Some(containerfile), Some(context_path), Some(saved_path)) =
        (containerfile.to_str(), context.to_str(), saved.to_str())
    else {
        return Err("the image's paths are not UTF-8".into());
    };
    let build = build_name();
    engine(&[
        "build",
        "--network",
        "none",
        "--platform",
        &platform,
        "--file",
        containerfile,
        "--tag",
        &build,
        context_path,
    ])?;
    // A kill from here on would leave the image. The watcher removes it then, by the name that is
    // this run's own. It starts only now: a failed build made no image.
    let remove = ["rmi", "--no-prune", &build];
    let watcher = Watcher::start(&[ENGINE, remove[0], remove[1], remove[2]].map(OsStr::new));
    let saved_result = engine(&[
        "save",
        "--format",
        "docker-archive",
        "--output",
        saved_path,
        &build,
    ]);
    // `rmi` with a name and without `--force` removes only that name when the image has another,
    // and `--no-prune` keeps the layers the image shares with other images.
    let removed = engine(&remove);
    watcher.release();
    saved_result?;
    removed?;
    package::rename_image(&fs::read(&saved)?, tag)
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
    use crate::scratch::Scratch;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_the_directory() {
        assert_eq!(parse(args(&[])), Ok(None));
        assert_eq!(
            parse(args(&["--dir", "out"])),
            Ok(Some(PathBuf::from("out")))
        );
        for wrong in [
            &["--dir"][..],
            &["--out", "x"],
            &["--dir", "a", "--dir", "b"],
        ] {
            assert_eq!(parse(args(wrong)), Err(USAGE.to_owned()), "{wrong:?}");
        }
    }

    #[test]
    fn each_build_name_is_new_in_one_process() {
        let names = [build_name(), build_name()];
        assert_ne!(names[0], names[1]);
        let prefix = format!("localhost/azure-double-build:{}-", std::process::id());
        for name in names {
            assert!(name.starts_with(&prefix), "{name}");
        }
    }

    #[test]
    fn refuses_an_archive_that_sha256sums_does_not_list_or_an_image_already_there() {
        let scratch = Scratch::new("xtask", "image");
        let dir = scratch.0.clone();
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
    }
}
