//! Runs the portal's screenshot scripts, on this machine or in the portal check image.

use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

/// Takes pictures with the scripts.
pub(super) trait Generator {
    /// Builds what the scripts need. The error says what is missing.
    fn prepare(&mut self) -> Result<(), String>;
    /// Runs one script, named from the repository's root.
    fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>>;
}

/// Opens and closes the browser that the portal's checks use.
const BROWSER_CHECK: &str = "\
import { chromium } from \"playwright-core\";
import { launchBrowser } from \"./browser.mjs\";
await (await launchBrowser(chromium, { headless: true, timeout: 60000 })).close();
";

/// How many times a script is checked on, five times a second, before it's stopped: ten minutes.
const CHECKS: u32 = 3000;

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn variable(name: &str) -> Option<std::ffi::OsString> {
    env::var_os(name)
}

fn succeed(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command
        .status()
        .map_err(|error| format!("could not start {what}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what} failed with {status}"))
    }
}

/// This machine, with Node.js, the portal's npm packages, and Microsoft Edge.
pub(super) struct Host {
    root: PathBuf,
    executable: PathBuf,
}

impl Host {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            executable: PathBuf::new(),
        }
    }
}

impl Generator for Host {
    fn prepare(&mut self) -> Result<(), String> {
        let portal = self.root.join("portal");
        succeed(
            Command::new("node").arg("--version").current_dir(&portal),
            "Node.js (`node --version`)",
        )?;
        if !portal.join("node_modules/playwright-core").is_dir() {
            return Err(
                "the portal's npm packages are missing: run `npm ci` in the portal folder"
                    .to_owned(),
            );
        }
        succeed(
            Command::new("node")
                .args(["--input-type=module", "--eval", BROWSER_CHECK])
                .current_dir(&portal),
            "the browser (install Microsoft Edge, or set PORTAL_BROWSER to a Chromium browser)",
        )?;
        succeed(
            Command::new("node").arg("build.mjs").current_dir(&portal),
            "the portal's build (`npm run build`)",
        )?;
        let cargo = variable("CARGO").unwrap_or_else(|| "cargo".into());
        succeed(
            Command::new(cargo)
                .args(["build", "--locked", "--package", "azure-double"])
                .current_dir(&self.root),
            "building azure-double",
        )?;
        let target =
            variable("CARGO_TARGET_DIR").map_or_else(|| self.root.join("target"), PathBuf::from);
        self.executable = self
            .root
            .join(target)
            .join(format!("debug/azure-double{}", env::consts::EXE_SUFFIX));
        Ok(())
    }

    fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
        let relative = script.strip_prefix("portal/").unwrap_or(script);
        let mut child = Command::new("node")
            .arg(relative)
            .current_dir(self.root.join("portal"))
            .env("AZURE_DOUBLE", &self.executable)
            .spawn()?;
        for _ in 0..CHECKS {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("{script} failed with {status}").into())
                };
            }
            thread::sleep(Duration::from_millis(200));
        }
        child.kill()?;
        child.wait()?;
        Err(format!("{script} didn't finish in ten minutes").into())
    }
}

/// The portal check image, built with Podman, which runs each script with no network.
pub(super) struct Container {
    root: PathBuf,
}

const TOOLCHAIN: &str = "localhost/double-screenshots-toolchain";
const IMAGE: &str = "localhost/double-screenshots";
const NAME: &str = "double-screenshots";

impl Container {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    fn podman<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, args: I) -> Result<(), String> {
        succeed(
            Command::new("podman").args(args).current_dir(&self.root),
            "Podman",
        )
    }
}

impl Generator for Container {
    fn prepare(&mut self) -> Result<(), String> {
        let toolchain = fs::read_to_string(self.root.join("rust-toolchain.toml"))
            .map_err(|error| format!("can't read rust-toolchain.toml: {error}"))?;
        let channel = crate::toolchain_channel(&toolchain).map_err(|error| error.to_string())?;
        let base = format!("AZURE_LINUX_IMAGE={}", crate::azure_linux_image());
        let rust = format!("RUST_TOOLCHAIN={channel}");
        let from = format!("RUST_IMAGE={TOOLCHAIN}");
        self.podman([
            "build",
            "--build-arg",
            &base,
            "--build-arg",
            &rust,
            "--build-arg",
            "INSTALL_CARGO_DENY=false",
            "--file",
            ".devcontainer/Containerfile",
            "--tag",
            TOOLCHAIN,
            ".devcontainer",
        ])?;
        self.podman([
            "build",
            "--ignorefile",
            "portal/test.containerignore",
            "--build-arg",
            &base,
            "--build-arg",
            &from,
            "--file",
            "portal/Containerfile.test",
            "--tag",
            IMAGE,
            ".",
        ])
    }

    fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
        let relative = script.strip_prefix("portal/").unwrap_or(script);
        // The image's executable embeds the committed build, so a stale one would be pictured.
        // The pictures are removed first, so that only the ones the script writes come back.
        let steps = format!(
            "cp -r dist \"$HOME/committed\" && npm run build && \
             {{ diff -r \"$HOME/committed\" dist >/dev/null || \
             {{ echo 'portal/dist is stale: run npm run build in portal' >&2; exit 1; }}; }} && \
             rm -f ../docs/images/*.png ../docs/images/*.gif ../docs/services/*/images/* && \
             node {relative}"
        );
        // A container that an interrupted run left behind.
        self.podman(["rm", "--force", "--ignore", NAME])?;
        let result = self
            .podman([
                "run",
                "--name",
                NAME,
                "--pull=never",
                "--network",
                "none",
                "--user",
                "dev",
                IMAGE,
                "sh",
                "-ec",
                &steps,
            ])
            .and_then(|()| {
                let copy = self.root.join("target/screenshots");
                if copy.exists() {
                    fs::remove_dir_all(&copy).map_err(|error| error.to_string())?;
                }
                let docs = copy.join("docs");
                fs::create_dir_all(&docs).map_err(|error| error.to_string())?;
                let from = format!("{NAME}:/home/dev/docs/.");
                self.podman([OsStr::new("cp"), OsStr::new(&from), docs.as_os_str()])?;
                for (path, bytes) in super::pictures(&copy).map_err(|error| error.to_string())? {
                    fs::write(self.root.join(path), bytes).map_err(|error| error.to_string())?;
                }
                Ok(())
            });
        self.podman(["rm", "--force", "--ignore", NAME])?;
        Ok(result?)
    }
}
