//! The command line, including the form the first service-build workflow passes.
//!
//! The current form names the product image and the suite file. The first workflow passed the
//! evaluation file as `--image`, the word `required` as `--suite`, and `-` as `--report`; the
//! check reads that form as the evaluation's `package.image` and `package.suite`, every faulty
//! image the evaluation built, and the control run, with the report on standard output only.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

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
    /// Faulty fake images to run the suite against, by example name.
    pub faulty: Vec<(String, String)>,
}

/// Reads the arguments after the program name.
pub fn parse() -> Result<Args, String> {
    let mut found = BTreeMap::new();
    let mut control = false;
    let mut faulty = Vec::new();
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--control" {
            control = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        if flag == "--faulty" {
            let (name, image) = value
                .split_once('=')
                .filter(|(name, image)| !name.is_empty() && !image.is_empty())
                .ok_or_else(|| format!("--faulty takes NAME=IMAGE, not {value}"))?;
            faulty.push((name.to_owned(), image.to_owned()));
        } else if found.insert(flag.clone(), value).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    let mut take = |flag: &str| found.remove(flag).ok_or_else(|| format!("missing {flag}"));
    let image = take("--image")?;
    let suite = take("--suite")?;
    let report = take("--report")?;
    let timeout = take("--timeout").unwrap_or_else(|_| "600".into());
    if let Some(flag) = found.keys().next() {
        return Err(format!("unknown argument {flag}"));
    }
    let report = (report != "-").then(|| PathBuf::from(&report));
    if Path::new(&image).is_file() {
        return evaluation(Path::new(&image), &suite, report, timeout);
    }
    Ok(Args {
        image,
        suite: suite.into(),
        report,
        timeout,
        control,
        faulty,
    })
}

/// The arguments the first workflow's form names: the evaluation at `path` supplies the image,
/// the suite relative to the current directory, and the faulty images.
fn evaluation(
    path: &Path,
    suite: &str,
    report: Option<PathBuf>,
    timeout: String,
) -> Result<Args, String> {
    if suite != "required" {
        return Err(format!(
            "--image names the evaluation file {}, so --suite must be `required`, not {suite}",
            path.display()
        ));
    }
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
    let faulty = evaluation["faulty_examples"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, example)| {
            let image = example["image"].as_str()?;
            Some((name.clone(), image.to_owned()))
        })
        .collect();
    Ok(Args {
        image: image.to_owned(),
        suite: suite.into(),
        report,
        timeout,
        control: true,
        faulty,
    })
}
