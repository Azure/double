//! Runs `cargo xtask image` and `cargo xtask input-cache` against a stand-in `podman` that records
//! each call, and checks what each task removes when a step fails or the task is interrupted.
//!
//! Each task runs in its own process group, which stands in for the terminal's foreground group
//! that Ctrl+C interrupts as a whole.

#![cfg(unix)]

#[path = "support/executable.rs"]
mod executable;
#[path = "support/scratch.rs"]
mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::Duration;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use scratch::Scratch;
use serde_json::json;
use sha2::{Digest, Sha256};

const XTASK: &str = env!("CARGO_BIN_EXE_xtask");
/// The release target for the architecture the stand-in `podman info` reports.
const TARGET: &str = "x86_64-unknown-linux-musl";
const BLOCK: usize = 512;

/// A task's command with the stand-in `podman`, whose text is `engine`, first on `PATH`.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its process's environment"
)]
fn task(scratch: &Scratch, engine: &str) -> Command {
    let bin = scratch.path("bin");
    fs::create_dir_all(&bin).expect("the stand-in directory");
    executable::write_executable(&bin.join("podman"), engine);
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").expect("PATH is set"),
    )))
    .expect("the paths join");
    let mut command = Command::new(XTASK);
    command.env("PATH", path);
    command
}

fn calls(scratch: &Scratch) -> String {
    fs::read_to_string(scratch.path("calls.log")).unwrap_or_default()
}

/// Waits up to 20 seconds for `done`.
fn wait_until(done: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    done()
}

fn wait_for_call(scratch: &Scratch, call: &str) -> bool {
    wait_until(|| calls(scratch).lines().any(|line| line == call))
}

/// Starts the task in its own process group.
fn start(command: &mut Command) -> Child {
    command.process_group(0).spawn().expect("xtask starts")
}

/// Interrupts the task's process group, as Ctrl+C does, and waits for the task to end.
fn interrupt(mut child: Child) {
    let group = format!("-{}", child.id());
    let kill = Command::new("kill")
        .args(["-INT", "--", &group])
        .status()
        .expect("kill starts");
    assert!(kill.success(), "{kill}");
    let status = child.wait().expect("the task ends");
    assert!(!status.success(), "{status}");
}

fn failed(output: &Output) -> String {
    assert!(!output.status.success(), "the task fails");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Appends one ustar entry, as `cargo xtask package` writes it.
fn append(tar: &mut Vec<u8>, path: &str, mode: u32, kind: u8, data: &[u8]) {
    let mut header = [0_u8; BLOCK];
    let (prefix, name) = if path.len() <= 100 {
        ("", path)
    } else {
        let at = path
            .trim_end_matches('/')
            .rfind('/')
            .expect("a long path has a directory");
        (&path[..at], &path[at + 1..])
    };
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    let mut octal = |field: std::ops::Range<usize>, value: usize| {
        let digits = format!("{value:0width$o}\0", width = field.len() - 1);
        header[field].copy_from_slice(digits.as_bytes());
    };
    octal(100..108, usize::try_from(mode).expect("a mode"));
    octal(108..116, 0);
    octal(116..124, 0);
    octal(124..136, data.len());
    octal(136..148, 0);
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
}

/// The headers of a static x86-64 executable: an ELF header and one program header, for a
/// loadable segment of the whole file that holds code. `mark`, in the header's padding, tells one
/// executable from another.
fn executable(mark: u8) -> Vec<u8> {
    let mut bytes = vec![0; 0x40 + 56];
    bytes[..6].copy_from_slice(b"\x7fELF\x02\x01");
    bytes[15] = mark;
    bytes[16..18].copy_from_slice(&2_u16.to_le_bytes());
    bytes[18..20].copy_from_slice(&0x3e_u16.to_le_bytes());
    bytes[0x20..0x28].copy_from_slice(&0x40_u64.to_le_bytes());
    bytes[0x36..0x38].copy_from_slice(&56_u16.to_le_bytes());
    bytes[0x38..0x3a].copy_from_slice(&1_u16.to_le_bytes());
    bytes[0x40..0x44].copy_from_slice(&1_u32.to_le_bytes());
    bytes[0x44..0x48].copy_from_slice(&5_u32.to_le_bytes());
    bytes[0x60..0x68].copy_from_slice(&(0x40_u64 + 56).to_le_bytes());
    bytes[0x68..0x70].copy_from_slice(&(0x40_u64 + 56).to_le_bytes());
    bytes
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Writes the smallest directory `cargo xtask image --dir` accepts, the archive for [`TARGET`]
/// around `executable` and its `SHA256SUMS` line, into the folder `name`. Returns the directory
/// and the version.
fn release(scratch: &Scratch, name: &str, executable: &[u8]) -> (PathBuf, String) {
    let output = Command::new(XTASK)
        .arg("version")
        .output()
        .expect("xtask starts");
    assert!(output.status.success(), "cargo xtask version succeeds");
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stem = format!("azure-double-{version}-{TARGET}");
    let mut tar = Vec::new();
    for directory in [
        "",
        "bin/",
        "share/",
        "share/doc/",
        "share/doc/azure-double/",
    ] {
        append(&mut tar, &format!("{stem}/{directory}"), 0o755, b'5', &[]);
    }
    for (path, mode, data) in [
        ("bin/azure-double", 0o755, executable.to_vec()),
        ("share/doc/azure-double/LICENSE", 0o644, b"l".to_vec()),
        (
            "share/doc/azure-double/THIRD-PARTY-NOTICES.txt",
            0o644,
            b"n".to_vec(),
        ),
    ] {
        append(&mut tar, &format!("{stem}/{path}"), mode, b'0', &data);
    }
    tar.resize(tar.len() + 2 * BLOCK, 0);
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&tar).expect("the archive is compressed");
    let bytes = gzip.finish().expect("the archive is compressed");
    let dir = scratch.path(name);
    fs::create_dir_all(&dir).expect("the release directory");
    let archive = format!("{stem}.tar.gz");
    fs::write(dir.join(&archive), &bytes).expect("the archive is written");
    let digest = sha256_hex(&bytes);
    fs::write(dir.join("SHA256SUMS"), format!("{digest}  {archive}\n")).expect("the sums");
    (dir, version)
}

/// The release name of the image of `version`.
fn release_name(version: &str) -> String {
    format!("localhost/azure-double:{}", version.replace('+', "-"))
}

/// The docker-archive that Podman saves, under `name`, for the image around `executable`.
fn docker_archive(executable: &[u8], name: &str) -> Vec<u8> {
    let mut layer = Vec::new();
    for directory in ["usr/", "usr/local/", "usr/local/bin/"] {
        append(&mut layer, directory, 0o755, b'5', &[]);
    }
    append(
        &mut layer,
        "usr/local/bin/azure-double",
        0o755,
        b'0',
        executable,
    );
    layer.resize(layer.len() + 2 * BLOCK, 0);
    let layer_id = sha256_hex(&layer);
    let config = json!({
        "architecture": "amd64",
        "os": "linux",
        "config": {"User": "65532:65532", "Entrypoint": ["/usr/local/bin/azure-double"]},
        "rootfs": {"type": "layers", "diff_ids": [format!("sha256:{layer_id}")]},
    })
    .to_string();
    let config_name = format!("{}.json", sha256_hex(config.as_bytes()));
    let layer_name = format!("{layer_id}.tar");
    let manifest = json!([{
        "Config": config_name,
        "RepoTags": [name],
        "Layers": [layer_name],
    }])
    .to_string();
    let (repository, tag) = name.rsplit_once(':').expect("a tagged name");
    let repositories = json!({repository: {tag: layer_id}}).to_string();
    let mut tar = Vec::new();
    for (path, data) in [
        (layer_name.as_str(), layer.as_slice()),
        (config_name.as_str(), config.as_bytes()),
        ("repositories", repositories.as_bytes()),
        ("manifest.json", manifest.as_bytes()),
    ] {
        append(&mut tar, path, 0o444, b'0', data);
    }
    tar.resize(tar.len() + 2 * BLOCK, 0);
    tar
}

/// The build name in the `podman save` call of the task with process ID `process`, once it runs.
fn saved_build_name(scratch: &Scratch, process: u32) -> Option<String> {
    let prefix = format!("localhost/azure-double-build:{process}-");
    calls(scratch)
        .lines()
        .filter(|line| line.starts_with("save "))
        .filter_map(|line| line.split_whitespace().last())
        .find(|name| name.starts_with(&prefix))
        .map(str::to_owned)
}

/// The file that stands for the image name `name`. It holds the ID of the image with that name.
fn name_file(scratch: &Scratch, name: &str) -> PathBuf {
    scratch.path("names").join(name.replace(['/', ':'], "_"))
}

/// One `cargo xtask image` run: its command, its release directory, and its version.
struct ImageRun {
    command: Command,
    dir: PathBuf,
    version: String,
}

/// The `cargo xtask image` command against a stand-in `podman`, for a release of its own in the
/// folder `name` around the executable with `mark`. Runs in one `scratch` share Podman's storage.
///
/// The stand-in keeps each image name as a file that holds the image's ID, which is `mark`.
/// `podman build` first runs `build`, then gives the image the name after `--tag`. `podman save`
/// waits while the file `hold` exists, then writes the image's archive. `podman rmi` removes one
/// name. Any other call that reads or changes images fails. Cargo's target directory is in
/// `scratch`.
fn image(scratch: &Scratch, name: &str, mark: u8, build: &str) -> ImageRun {
    let executable = executable(mark);
    let (dir, version) = release(scratch, name, &executable);
    let s = scratch.0.display();
    for folder in ["names", "archives"] {
        fs::create_dir_all(scratch.path(folder)).expect("Podman's storage");
    }
    fs::write(
        scratch.path("archives").join(mark.to_string()),
        docker_archive(&executable, "localhost/azure-double-build:1"),
    )
    .expect("the image's archive");
    let engine = format!(
        r#"#!/bin/sh
echo "$*" >> '{s}/calls.log'
file() {{ echo "{s}/names/$(echo "$1" | tr /: __)"; }}
case "$1" in
  info) echo amd64 ;;
  build)
    {build}
    while [ "$1" != --tag ]; do shift; done
    echo "$TEST_IMAGE_ID" > "$(file "$2")" ;;
  save)
    while [ -f '{s}/hold' ]; do sleep 0.1; done
    cp "{s}/archives/$(cat "$(file "$6")")" "$5" ;;
  rmi) rm "$(file "$3")" ;;
  *) exit 2 ;;
esac
"#
    );
    let mut command = task(scratch, &engine);
    command
        .env("CARGO_TARGET_DIR", scratch.path("target"))
        .env("TEST_IMAGE_ID", mark.to_string())
        .arg("image")
        .arg("--dir")
        .arg(&dir);
    ImageRun {
        command,
        dir,
        version,
    }
}

/// Makes each `podman save` wait until [`let_saves_end`].
fn hold_saves(scratch: &Scratch) {
    fs::write(scratch.path("hold"), "").expect("the hold");
}

fn let_saves_end(scratch: &Scratch) {
    fs::remove_file(scratch.path("hold")).expect("the hold goes");
}

/// Starts the run and waits until its `podman save` runs, so the image has the run's build name.
/// Returns the task and that name.
fn start_until_save(scratch: &Scratch, run: &mut ImageRun) -> (Child, String) {
    let child = start(&mut run.command);
    let saves = || saved_build_name(scratch, child.id());
    assert!(wait_until(|| saves().is_some()), "{}", calls(scratch));
    let build = saves().expect("the build name");
    assert!(name_file(scratch, &build).exists(), "the image has {build}");
    (child, build)
}

/// Asserts that the run wrote its image file, which names the image only by its release name.
fn assert_wrote_the_image(run: &ImageRun) {
    let file = run
        .dir
        .join(format!("azure-double-{}-linux-amd64.tar.gz", run.version));
    let mut tar = Vec::new();
    GzDecoder::new(fs::File::open(&file).expect("the image file"))
        .read_to_end(&mut tar)
        .expect("the image file is read");
    let text = String::from_utf8_lossy(&tar);
    let name = release_name(&run.version);
    let (repository, tag) = name.rsplit_once(':').expect("a tagged name");
    assert!(
        text.contains(&format!(r#""RepoTags":["{name}"]"#)),
        "manifest.json has {name}"
    );
    assert!(
        text.contains(&format!(r#"{{"{repository}":{{"{tag}":"#)),
        "repositories has {name}"
    );
    assert!(!text.contains("azure-double-build"), "the build name stays");
}

/// Asserts that no call to Podman names the image's release name, so none can take or remove it.
fn assert_release_name_unused(scratch: &Scratch, run: &ImageRun) {
    let name = release_name(&run.version);
    let calls = calls(scratch);
    assert!(!calls.contains(&name), "{calls}");
}

#[test]
fn a_failed_build_removes_no_image() {
    let scratch = Scratch::new("xtask-kill-cleanup", "image-build");
    let mut run = image(&scratch, "release", 1, "exit 125");
    let stderr = failed(&run.command.output().expect("xtask starts"));
    assert!(stderr.contains("podman build"), "{stderr}");
    let calls = calls(&scratch);
    assert!(
        calls.lines().any(|line| line.starts_with("build ")),
        "{calls}"
    );
    assert!(
        !calls.lines().any(|line| line.starts_with("rmi")),
        "{calls}"
    );
}

#[test]
fn an_interrupt_after_the_build_removes_the_image() {
    let scratch = Scratch::new("xtask-kill-cleanup", "image-interrupt");
    let mut run = image(&scratch, "release", 1, "");
    hold_saves(&scratch);
    let (child, build) = start_until_save(&scratch, &mut run);
    let prefix = format!("x86_64-{}-", child.id());
    let contexts = entries(&scratch.path("target/image"));
    assert!(
        matches!(&*contexts, [context] if context.starts_with(&prefix)),
        "{contexts:?}"
    );
    interrupt(child);
    assert!(
        wait_for_call(&scratch, &format!("rmi --no-prune {build}")),
        "{}",
        calls(&scratch)
    );
    assert!(
        wait_until(|| !name_file(&scratch, &build).exists()),
        "{build} goes"
    );
    assert_release_name_unused(&scratch, &run);
}

#[test]
fn overlapping_runs_of_one_version_each_save_their_own_image() {
    let scratch = Scratch::new("xtask-kill-cleanup", "image-overlap");
    let mut first = image(&scratch, "first", 1, "");
    let mut second = image(&scratch, "second", 2, "");
    assert_eq!(first.version, second.version);
    // Someone loaded a release image of this version before.
    let loaded = name_file(&scratch, &release_name(&first.version));
    fs::write(&loaded, "3\n").expect("the loaded image's name");
    hold_saves(&scratch);
    let children = [&mut first, &mut second].map(|run| start_until_save(&scratch, run));
    let_saves_end(&scratch);
    for (mut child, build) in children {
        // The task checks that the archive holds its own release's executable.
        assert!(child.wait().expect("the task ends").success());
        assert!(!name_file(&scratch, &build).exists(), "{build} goes");
    }
    for run in [&first, &second] {
        assert_wrote_the_image(run);
        assert_release_name_unused(&scratch, run);
    }
    assert_eq!(
        fs::read_to_string(&loaded).expect("the loaded image keeps its name"),
        "3\n"
    );
}

#[test]
fn an_interrupt_leaves_the_other_names_of_the_same_image() {
    let scratch = Scratch::new("xtask-kill-cleanup", "image-shared");
    // Both runs build the image with ID 1, and someone loaded that image before.
    let mut stopped = image(&scratch, "stopped", 1, "");
    let mut other = image(&scratch, "other", 1, "");
    let loaded = name_file(&scratch, &release_name(&stopped.version));
    fs::write(&loaded, "1\n").expect("the loaded image's name");
    hold_saves(&scratch);
    let (stopped_child, stopped_build) = start_until_save(&scratch, &mut stopped);
    let (mut other_child, other_build) = start_until_save(&scratch, &mut other);
    let [stopped_build, other_build] =
        [stopped_build, other_build].map(|name| name_file(&scratch, &name));
    interrupt(stopped_child);
    assert!(
        wait_until(|| !stopped_build.exists()),
        "the stopped run's name goes"
    );
    assert!(other_build.exists(), "the other run's name stays");
    let_saves_end(&scratch);
    assert!(other_child.wait().expect("the task ends").success());
    assert!(!other_build.exists(), "the other run removes its own name");
    assert_wrote_the_image(&other);
    assert_release_name_unused(&scratch, &other);
    assert_eq!(
        fs::read_to_string(&loaded).expect("the loaded image keeps its name"),
        "1\n"
    );
}

/// A stopped run with the same process ID left its context folder, with a saved image in it, which
/// Podman refuses to write to.
#[test]
fn a_context_folder_that_another_run_left_stays() {
    let scratch = Scratch::new("xtask-kill-cleanup", "image-context");
    let s = scratch.0.display();
    let left = format!("'{s}/target/image/x86_64-'$PPID");
    let mut run = image(
        &scratch,
        "release",
        1,
        &format!("mkdir -p {left}; echo a > {left}/image.tar"),
    );
    let child = start(&mut run.command);
    let process = child.id();
    let output = child.wait_with_output().expect("the task ends");
    assert!(output.status.success(), "{}", calls(&scratch));
    assert_wrote_the_image(&run);
    let folders = scratch.path("target/image");
    assert_eq!(entries(&folders), [format!("x86_64-{process}")]);
    let file = folders.join(format!("x86_64-{process}/image.tar"));
    assert_eq!(fs::read_to_string(file).expect("the file stays"), "a\n");
}

/// The `cargo xtask input-cache <cache> system` command for a workspace that holds only the image
/// pin, against a stand-in `podman`.
///
/// The stand-in keeps each container as a file in `containers`, named for the container's ID, that
/// holds the container's name. `podman create` first runs `create`, where `$PPID` is the task's
/// process ID, then makes the container and prints its ID. Copying the downloads out creates their
/// folder and never ends. `podman rm` takes an ID or a name, as Podman does.
fn input_cache(scratch: &Scratch, create: &str) -> (Command, PathBuf) {
    let root = scratch.path("root");
    fs::create_dir_all(root.join("xtask/ci")).expect("the workspace");
    fs::create_dir_all(scratch.path("containers")).expect("Podman's storage");
    fs::write(
        root.join("xtask/ci/azure-linux-image"),
        "registry.invalid/image@sha256:0\n",
    )
    .expect("the image pin");
    let cache = scratch.path("cache");
    let s = scratch.0.display();
    let engine = format!(
        r#"#!/bin/sh
echo "$*" >> '{s}/calls.log'
cd '{s}/containers' || exit 2
case "$1" in
  create)
    {create}
    id=$(printf %064x $$)
    echo "$3" > "$id"
    echo "$id" ;;
  cp) case "$2" in *:/out) mkdir -p "$3"; sleep 60 ;; esac ;;
  start) ;;
  rm) for id in *; do
      if [ "$id" = "$3" ] || [ "$(cat "$id")" = "$3" ]; then rm "$id"; fi
    done ;;
  *) exit 2 ;;
esac
"#
    );
    let mut command = task(scratch, &engine);
    command
        .args(["input-cache", "--manifest-path"])
        .arg(root.join("Cargo.toml"))
        .arg(&cache)
        .arg("system");
    (command, cache)
}

/// The names in the folder `path`, in order.
fn entries(path: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(path)
        .expect("the folder is read")
        .map(|entry| entry.expect("an entry").file_name())
        .map(|name| name.into_string().expect("a UTF-8 name"))
        .collect();
    names.sort();
    names
}

/// Starts the task and waits until it copies the downloads out of its container, the only one.
/// Returns the task and the container's ID.
fn start_until_copy(scratch: &Scratch, command: &mut Command) -> (Child, String) {
    let child = start(command);
    let copies = || {
        calls(scratch)
            .lines()
            .any(|line| line.starts_with("cp ") && line.contains(":/out "))
    };
    assert!(wait_until(copies), "{}", calls(scratch));
    let [id] = &*entries(&scratch.path("containers")) else {
        panic!("one container: {}", calls(scratch));
    };
    (child, id.clone())
}

#[test]
fn a_failed_create_removes_no_container() {
    let scratch = Scratch::new("xtask-kill-cleanup", "cache-create");
    let (mut command, cache) = input_cache(&scratch, "exit 125");
    let other = scratch.path("containers").join("other");
    fs::write(&other, "another run's container").expect("the container");
    let stderr = failed(&command.output().expect("xtask starts"));
    assert!(stderr.contains("podman create failed"), "{stderr}");
    let calls = calls(&scratch);
    assert!(
        calls.lines().any(|line| line.starts_with("create --name ")),
        "{calls}"
    );
    assert!(!calls.lines().any(|line| line.starts_with("rm")), "{calls}");
    assert!(other.exists(), "the container stays");
    assert_eq!(entries(&cache), [""; 0], "the run's folder goes");
}

#[test]
fn an_interrupt_removes_the_container_and_the_downloads() {
    let scratch = Scratch::new("xtask-kill-cleanup", "cache-interrupt");
    let (mut command, cache) = input_cache(&scratch, "");
    let (child, id) = start_until_copy(&scratch, &mut command);
    let prefix = format!(".system-{}-", child.id());
    let folders = entries(&cache);
    assert!(
        matches!(&*folders, [folder] if folder.starts_with(&prefix)),
        "{folders:?}"
    );
    interrupt(child);
    assert!(
        wait_for_call(&scratch, &format!("rm --force {id}")),
        "{}",
        calls(&scratch)
    );
    assert!(
        wait_until(|| entries(&scratch.path("containers")).is_empty()),
        "the container goes"
    );
    assert!(
        wait_until(|| entries(&cache).is_empty()),
        "the downloads go"
    );
}

/// Another run, in another container, shares the cache directory and has the same process ID. Its
/// folder is there before this run's container is. This run's container goes while the run still
/// works, and another container takes its name.
#[test]
fn an_interrupt_leaves_what_another_run_made() {
    let scratch = Scratch::new("xtask-kill-cleanup", "cache-shared");
    let s = scratch.0.display();
    let (mut command, cache) = input_cache(
        &scratch,
        &format!("mkdir -p '{s}/cache/.system-'$PPID; echo a > '{s}/cache/.system-'$PPID/download"),
    );
    let (child, id) = start_until_copy(&scratch, &mut command);
    let other = format!(".system-{}", child.id());
    let containers = scratch.path("containers");
    fs::rename(containers.join(&id), containers.join("replacement")).expect("the replacement");
    interrupt(child);
    assert!(
        wait_until(|| calls(&scratch).lines().any(|line| line.starts_with("rm "))),
        "{}",
        calls(&scratch)
    );
    assert!(
        wait_until(|| entries(&cache).len() < 2),
        "this run's folder goes: {:?}",
        entries(&cache)
    );
    // The watchers run their commands at about the same time, so give a wrong one time to act.
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(entries(&cache), [&*other], "the other folder stays");
    assert!(
        cache.join(other).join("download").exists(),
        "the other run's download stays"
    );
    assert_eq!(entries(&containers), ["replacement"]);
}
