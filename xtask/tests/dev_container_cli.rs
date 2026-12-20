//! Opens the dev containers through the Dev Containers CLI, as an editor does, and checks that
//! the build arguments their `initializeCommand` writes reach the image build.
//!
//! The CLI runs `devcontainer up` from the folder that holds each `.devcontainer` folder, in a
//! scratch Git checkout of the files the dev containers read, with pins that differ from the
//! repository's. A stand-in for Podman records the build command, the build argument file it
//! names, and the Containerfile it builds, then stops the build, so no image is built.
//!
//! The CLI writes the Containerfile it builds under the system temporary folder, in a folder
//! named after its version and the current millisecond, so tests that start together would share
//! it. Each test gives the CLI its own temporary folder through `TMPDIR`.
//!
//! `DOUBLE_TEST_DEVCONTAINER_CLI` names the `devcontainer` executable. The test fails without it.
//! `npm ci --prefix xtask/tests/dev-container-cli` installs the locked CLI, at
//! `xtask/tests/dev-container-cli/node_modules/.bin/devcontainer`.
#![cfg(unix)]

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

const CLI_VARIABLE: &str = "DOUBLE_TEST_DEVCONTAINER_CLI";
const IMAGE: &str = "example.invalid/azurelinux/core:4@sha256:0123456789abcdef";
const TOOLCHAIN: &str = "1.2.3";

/// The stand-in for Podman. `buildx version` succeeds, as it does for Podman, so the CLI builds
/// with `buildx build`. Every other command but `build` succeeds and prints nothing.
const ENGINE: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$RECORD/commands"
[ "$1" = buildx ] && shift
case $1 in
    build)
        previous=
        for argument in "$@"; do
            case $previous in
                --build-arg-file) cp "$argument" "$RECORD/build-args" ;;
                -f) cp "$argument" "$RECORD/Containerfile" ;;
            esac
            previous=$argument
        done
        echo "the stand-in engine stops at the build" >&2
        exit 1
        ;;
esac
exit 0
"#;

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
            let dir = base.join(format!(
                "dev-container-cli-{name}-{}-{attempt}",
                process::id()
            ));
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

#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn cli() -> PathBuf {
    std::env::var_os(CLI_VARIABLE).map_or_else(
        || {
            panic!(
                "{CLI_VARIABLE} is not set: run `npm ci --prefix xtask/tests/dev-container-cli` and \
                 set it to xtask/tests/dev-container-cli/node_modules/.bin/devcontainer"
            )
        },
        PathBuf::from,
    )
}

fn copy(checkout: &Path, file: &str) {
    let target = checkout.join(file);
    fs::create_dir_all(target.parent().expect("the file is in a folder"))
        .expect("the folder is created");
    fs::copy(root().join(file), &target)
        .unwrap_or_else(|error| panic!("cannot copy {file}: {error}"));
}

/// A Git checkout that holds the dev container's files and the pin reader, with test pins.
fn checkout(scratch: &Scratch, dev_container: &str) -> PathBuf {
    let checkout = scratch.path("checkout");
    for file in [
        "xtask/ci/build-args.sh",
        &format!("{dev_container}/devcontainer.json"),
        &format!("{dev_container}/Containerfile"),
    ] {
        copy(&checkout, file);
    }
    fs::write(
        checkout.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = \"{TOOLCHAIN}\"\n"),
    )
    .expect("the toolchain pin is written");
    fs::write(
        checkout.join("xtask/ci/azure-linux-image"),
        format!("{IMAGE}\n"),
    )
    .expect("the image pin is written");
    let output = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(&checkout)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "{}", text(&output.stderr));
    checkout
}

/// Opens the dev container in `dev_container`'s parent folder with the CLI, and checks the build
/// command the CLI ran.
fn opens(name: &str, dev_container: &str, context: &str) {
    let scratch = Scratch::new(name);
    let checkout = checkout(&scratch, dev_container);
    let record = scratch.path("record");
    fs::create_dir(&record).expect("the record folder is created");
    let engine = scratch.path("podman");
    fs::write(&engine, ENGINE).expect("the stand-in engine is written");
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o755))
        .expect("the stand-in engine is executable");
    let temporary = scratch.path("tmp");
    fs::create_dir(&temporary).expect("the CLI's temporary folder is created");
    let folder = checkout.join(
        Path::new(dev_container)
            .parent()
            .expect("the .devcontainer folder has a parent"),
    );

    let output = Command::new(cli())
        .args(["up", "--workspace-folder", "."])
        .arg("--docker-path")
        .arg(&engine)
        .env("RECORD", &record)
        .env("TMPDIR", &temporary)
        .current_dir(&folder)
        .output()
        .expect("the Dev Containers CLI runs");
    let log = format!("{}{}", text(&output.stdout), text(&output.stderr));
    assert!(
        !output.status.success(),
        "the stand-in build passed:\n{log}"
    );
    assert!(
        log.contains("the stand-in engine stops at the build"),
        "the CLI stopped before the build:\n{log}"
    );

    let commands = fs::read_to_string(record.join("commands")).expect("the engine ran");
    let build_command = commands
        .lines()
        .find(|command| command.starts_with("buildx build ") || command.starts_with("build "))
        .unwrap_or_else(|| panic!("no build command:\n{commands}"));
    assert!(
        build_command.contains(&format!(" -f {}/", temporary.display())),
        "the CLI wrote the Containerfile outside this test's temporary folder: {build_command}"
    );
    let generated = folder.join(".devcontainer/build-args");
    assert!(
        build_command.contains(&format!("--build-arg-file {} ", generated.display())),
        "{build_command}"
    );
    let context = if context.is_empty() {
        checkout.clone()
    } else {
        checkout.join(context)
    };
    assert!(
        build_command.ends_with(&format!(" {}", context.display())),
        "{build_command}"
    );
    assert_eq!(
        fs::read_to_string(record.join("build-args")).expect("the build read its argument file"),
        format!("AZURE_LINUX_IMAGE={IMAGE}\nRUST_TOOLCHAIN={TOOLCHAIN}\n")
    );
    let containerfile =
        fs::read_to_string(record.join("Containerfile")).expect("the build read a file");
    let recipe = fs::read_to_string(root().join(format!("{dev_container}/Containerfile")))
        .expect("the recipe reads");
    // The CLI names the final stage of the recipe, so only its FROM lines may differ.
    for line in recipe.lines().filter(|line| !line.starts_with("FROM ")) {
        assert!(
            containerfile.lines().any(|built| built == line),
            "the build did not use {dev_container}/Containerfile, which has {line:?}:\n{containerfile}"
        );
    }
}

#[test]
fn the_dev_container_builds_with_the_pins_its_initialize_command_reads() {
    opens("root", ".devcontainer", ".devcontainer");
}

#[test]
fn the_contoso_sample_builds_with_the_pins_its_initialize_command_reads() {
    opens("contoso", "samples/contoso-dotnet/.devcontainer", "");
}
