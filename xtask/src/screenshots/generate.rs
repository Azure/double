//! Runs the portal's screenshot scripts, on this machine or in the portal check image.

use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use super::records::PICTURE_EXTENSIONS;
use crate::run::{LABEL, Run};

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

/// The variable that names the file where the portal's launcher writes each executable it
/// started.
const STARTS: &str = "AZURE_DOUBLE_STARTS";

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn variable(name: &str) -> Option<OsString> {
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

/// The path of `script` from the portal folder, in a form that Node reads as a file.
fn from_portal(script: &str) -> String {
    format!("./{}", script.strip_prefix("portal/").unwrap_or(script))
}

/// This machine, with Node.js, the portal's npm packages, and Microsoft Edge.
pub(super) struct Host {
    root: PathBuf,
    pub(super) executable: PathBuf,
    /// The program that runs a script.
    pub(super) node: OsString,
}

impl Host {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            executable: PathBuf::new(),
            node: "node".into(),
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
        let starts = self
            .root
            .join(format!("target/screenshots/starts-{}", std::process::id()));
        fs::create_dir_all(starts.parent().unwrap_or(&self.root))?;
        super::remove(&starts)?;
        let mut child = Command::new(&self.node)
            .arg(from_portal(script))
            .current_dir(self.root.join("portal"))
            .env("AZURE_DOUBLE", &self.executable)
            .env(STARTS, &starts)
            // A developer's seed would put their own data in the pictures.
            .env_remove("AZURE_DOUBLE_SEED")
            .spawn()?;
        for _ in 0..CHECKS {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(format!("{script} failed with {status}").into());
                }
                let started = fs::read_to_string(&starts).unwrap_or_default();
                super::remove(&starts)?;
                return if started
                    .lines()
                    .any(|line| Path::new(line) == self.executable)
                {
                    Ok(())
                } else {
                    Err(format!(
                        "{script} didn't start {} with the portal's launcher, so its pictures \
                         don't come from the real azure-double",
                        self.executable.display()
                    )
                    .into())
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
    /// The run that owns this invocation's image, containers, and scratch directories.
    run: Option<Run>,
    image: String,
    scripts: u32,
}

/// The part of the container's program before it clears the pictures: it checks that the
/// committed build is current. The image has no `diff`, so Node compares the builds.
const BUILD_CHECK: &str = "\
digest() {
  node -e 'const fs = require(\"fs\"), hash = require(\"crypto\");
for (const name of fs.readdirSync(\"dist\", { recursive: true }).sort()) {
  const path = \"dist/\" + name;
  if (fs.statSync(path).isFile())
    console.log(name, hash.createHash(\"sha256\").update(fs.readFileSync(path)).digest(\"hex\"));
}'
}
committed=$(digest)
npm run build
[ \"$(digest)\" = \"$committed\" ] || \
  { echo 'portal/dist is stale: run npm run build in portal' >&2; exit 1; }
";

/// The part of the container's program after it clears the pictures: it runs the script and
/// checks that the script started the portal's launcher.
const CAPTURE: &str = "\
AZURE_DOUBLE_STARTS=\"$HOME/starts\" node \"$1\"
grep -qxF \"$AZURE_DOUBLE\" \"$HOME/starts\" || \
  { echo \"$1 didn't start azure-double with the portal's launcher\" >&2; exit 1; }
";

/// The container's program. The script's path is its argument `$1`, never a part of its source.
fn steps() -> String {
    let pictures = PICTURE_EXTENSIONS
        .map(|extension| format!("../docs/images/*.{extension}"))
        .join(" ");
    format!("{BUILD_CHECK}rm -f {pictures} ../docs/services/*/images/*\n{CAPTURE}")
}

/// The `podman run` arguments that run one script in the container `name` of the run `id`.
pub(super) fn run_args(id: &str, name: &str, image: &str, script: &str) -> Vec<String> {
    let label = format!("{LABEL}={id}");
    let script = from_portal(script);
    let steps = steps();
    [
        "run",
        "--label",
        &label,
        "--name",
        name,
        "--pull=never",
        "--network",
        "none",
        "--user",
        "dev",
        image,
        "sh",
        "-ec",
        &steps,
        "sh",
        &script,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// `path` without the prefix of a Windows verbatim path, which Podman doesn't read.
fn plain(path: &Path) -> PathBuf {
    path.to_str()
        .and_then(|path| path.strip_prefix(r"\\?\"))
        .map_or_else(|| path.to_owned(), PathBuf::from)
}

impl Container {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            run: None,
            image: String::new(),
            scripts: 0,
        }
    }

    fn podman<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, args: I) -> Result<(), String> {
        succeed(
            Command::new("podman").args(args).current_dir(&self.root),
            "Podman",
        )
    }

    fn build(&mut self) -> Result<(), Box<dyn Error>> {
        let toolchain = fs::read_to_string(self.root.join("rust-toolchain.toml"))
            .map_err(|error| format!("can't read rust-toolchain.toml: {error}"))?;
        let channel = crate::toolchain_channel(&toolchain)?;
        let base = format!("AZURE_LINUX_IMAGE={}", crate::azure_linux_image());
        let rust = format!("RUST_TOOLCHAIN={channel}");
        let run = Run::at(&self.root)?;
        let id = plain(&run.directory("build")?).join("toolchain");
        let label = format!("{LABEL}={}", run.id);
        self.image = run.reserve_image("portal")?;
        self.run = Some(run);
        // The toolchain has no tag, so no other run can replace it under this one.
        self.podman([
            OsStr::new("build"),
            "--build-arg".as_ref(),
            base.as_ref(),
            "--build-arg".as_ref(),
            rust.as_ref(),
            "--build-arg".as_ref(),
            "INSTALL_CARGO_DENY=false".as_ref(),
            "--file".as_ref(),
            ".devcontainer/Containerfile".as_ref(),
            "--iidfile".as_ref(),
            id.as_os_str(),
            ".devcontainer".as_ref(),
        ])?;
        let id = fs::read_to_string(&id)?;
        let from = format!("RUST_IMAGE={}", id.trim().trim_start_matches("sha256:"));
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
            "--label",
            &label,
            "--tag",
            &self.image,
            ".",
        ])?;
        Ok(())
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        if let Some(run) = &self.run
            && let Err(error) = run.cleanup()
        {
            // The pictures are already copied back, so a leftover resource only needs a message.
            let _ = writeln!(
                io::stderr(),
                "screenshots: {error}\nRemove what's left with `cargo xtask run --runtime podman \
                 cleanup {}`.",
                run.id
            );
        }
    }
}

impl Generator for Container {
    fn prepare(&mut self) -> Result<(), String> {
        self.build().map_err(|error| error.to_string())
    }

    fn run(&mut self, script: &str) -> Result<(), Box<dyn Error>> {
        let run = self.run.as_ref().ok_or("the image isn't built")?;
        self.scripts += 1;
        let name = run.reserve_container(&format!("script-{}", self.scripts))?;
        let copy = plain(&run.directory(&format!("copy-{}", self.scripts))?);
        // The image's executable embeds the committed build, so a stale one would be pictured.
        // The pictures are removed first, so that only the ones the script writes come back.
        self.podman(run_args(&run.id, &name, &self.image, script))?;
        let docs = copy.join("docs");
        fs::create_dir_all(&docs)?;
        let from = format!("{name}:/home/dev/docs/.");
        self.podman([OsStr::new("cp"), OsStr::new(&from), docs.as_os_str()])?;
        for (path, bytes) in super::pictures(&copy)? {
            if let Some(fault) = super::records::link_fault(&self.root, &path) {
                return Err(format!("{path} {fault}").into());
            }
            fs::write(self.root.join(path), bytes)?;
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests;
