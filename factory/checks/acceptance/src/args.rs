//! The command line.
//!
//! `--image` and `--suite` name the product image and the suite file. `--evaluation` names a
//! check-and-repair evaluation file instead, and the check reads the image and suite from its
//! `package.image` and `package.suite` and turns on the control run. `--replay` names a file of
//! demonstrations to replay on the image instead of running the suite's clients. `--build-image`
//! runs the check's own cargo commands in the pinned build image instead of with the host's cargo.
//! With it, `--disable-selinux-labels` runs the run harness's containers without `SELinux`
//! labelling.
//!
//! `ACCEPTANCE_TOOLS_IMAGE` names, by digest, the tools image the operator approves for a suite
//! with addresses, whose setup container runs that image with `NET_ADMIN`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::suite::TOOLS_VARIABLE;

/// What the command line asks for.
pub struct Args {
    /// The packaged product's image.
    pub image: String,
    /// The suite file.
    pub suite: PathBuf,
    /// Where the report is written, or nothing for standard output only.
    pub report: Option<PathBuf>,
    /// The longest a runner may take, in seconds.
    pub timeout: String,
    /// Whether to run the suite against a control product that answers nothing.
    pub control: bool,
    /// The demonstrations to replay on the product instead of running the suite's clients.
    pub replay: Option<PathBuf>,
    /// The tools image the operator approves for address setup, from `ACCEPTANCE_TOOLS_IMAGE`.
    pub tools: Option<String>,
    /// Whether the check's cargo commands run in the pinned build image.
    pub build_image: bool,
    /// Whether the run harness's containers run without `SELinux` labelling.
    pub disable_selinux_labels: bool,
}

/// Reads the arguments after the program name.
#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
pub fn parse() -> Result<Args, String> {
    let tools = env::var(TOOLS_VARIABLE).ok().filter(|t| !t.is_empty());
    let mut found = BTreeMap::new();
    let mut control = false;
    let mut build_image = false;
    let mut disable_selinux_labels = false;
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--control" {
            control = true;
            continue;
        }
        if flag == "--build-image" {
            build_image = true;
            continue;
        }
        if flag == "--disable-selinux-labels" {
            disable_selinux_labels = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if found.insert(flag.clone(), value).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    if disable_selinux_labels && !build_image {
        return Err("--disable-selinux-labels needs --build-image".into());
    }
    let evaluated = found.remove("--evaluation");
    let replay = found.remove("--replay").map(PathBuf::from);
    if replay.is_some() && (control || evaluated.is_some()) {
        return Err("--replay runs no clients, so leave out --control and --evaluation".into());
    }
    let mut take = |flag: &str| found.remove(flag).ok_or_else(|| format!("missing {flag}"));
    let report = take("--report")?;
    let report = (report != "-").then(|| PathBuf::from(&report));
    let timeout = take("--timeout").unwrap_or_else(|_| "600".into());
    if !timeout.parse::<u64>().is_ok_and(|seconds| seconds > 0) {
        return Err(format!(
            "--timeout takes a whole number of seconds above zero, not {timeout}"
        ));
    }
    if let Some(path) = evaluated {
        if let Some(flag) = found.keys().next() {
            return Err(format!(
                "--evaluation supplies the image and suite, so leave out {flag}"
            ));
        }
        let mut args = evaluation(Path::new(&path), report, timeout, tools)?;
        args.build_image = build_image;
        args.disable_selinux_labels = disable_selinux_labels;
        return Ok(args);
    }
    let mut take = |flag: &str| found.remove(flag).ok_or_else(|| format!("missing {flag}"));
    let image = take("--image")?;
    let suite = take("--suite")?;
    if let Some(flag) = found.keys().next() {
        return Err(format!("unknown argument {flag}"));
    }
    if Path::new(&image).is_file() {
        return Err(format!(
            "--image takes a product image, and {image} is a file; pass an evaluation file with \
             --evaluation"
        ));
    }
    Ok(Args {
        image,
        suite: suite.into(),
        report,
        timeout,
        control,
        replay,
        tools,
        build_image,
        disable_selinux_labels,
    })
}

/// The arguments `--evaluation` names: the evaluation at `path` supplies the image and the suite
/// relative to the current directory, and the control run is on.
fn evaluation(
    path: &Path,
    report: Option<PathBuf>,
    timeout: String,
    tools: Option<String>,
) -> Result<Args, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let evaluation: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not an evaluation: {e}", path.display()))?;
    let package = &evaluation["package"];
    let image = package["image"].as_str().unwrap_or_default();
    if image.is_empty() {
        return Err(format!("{} records no package.image", path.display()));
    }
    let suite = package["suite"].as_str().unwrap_or_default();
    if suite.is_empty() {
        return Err(format!(
            "{} records no package.suite, so no suite names the required scenarios. Rerun \
             check-and-repair with the current prompt: it writes the suite and specification \
             pack under tests/acceptance/<service>/ and records the suite as package.suite",
            path.display()
        ));
    }
    Ok(Args {
        image: image.to_owned(),
        suite: suite.into(),
        report,
        timeout,
        control: true,
        replay: None,
        tools,
        build_image: false,
        disable_selinux_labels: false,
    })
}
