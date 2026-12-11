//! Invoke only exact-name engine operations, checking the ownership label before removal.

use std::process::Command;

use serde_json::Value;

use super::{Resource, Result};

const LABEL: &str = "org.azure.double.run";

fn invoke(runtime: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(runtime).args(args).output()?;
    if !out.status.success() {
        return Err(format!("{runtime}: {}", String::from_utf8_lossy(&out.stderr).trim()).into());
    }
    Ok(())
}

pub(super) fn create(runtime: &str, id: &str, r: &Resource) -> Result<()> {
    invoke(
        runtime,
        &[
            &r.kind,
            "create",
            "--label",
            &format!("{LABEL}={id}"),
            &r.name,
        ],
    )?;
    // Some engines return success for a volume that already exists.
    if !owned(runtime, id, r)? {
        return Err("created resource not found".into());
    }
    Ok(())
}

pub(super) fn owned(runtime: &str, id: &str, r: &Resource) -> Result<bool> {
    let out = Command::new(runtime)
        .args([&r.kind, "inspect", &r.name])
        .output()?;
    if !out.status.success() {
        let message = String::from_utf8_lossy(&out.stderr);
        let lower = message.trim().to_ascii_lowercase();
        if lower.contains(&r.name)
            && (lower.contains(&format!("no such {}", r.kind))
                || lower.ends_with("network not found")
                || lower.ends_with("image not known")
                || lower
                    == format!(
                        "error response from daemon: {} {} not found",
                        r.kind, r.name
                    ))
        {
            return Ok(false);
        }
        return Err(format!("{runtime}: {message}").into());
    }
    let data: Value = serde_json::from_slice(&out.stdout)?;
    let labels = if runtime == "podman" && r.kind == "network" {
        &data[0]["labels"]
    } else if matches!(r.kind.as_str(), "image" | "container") {
        &data[0]["Config"]["Labels"]
    } else {
        &data[0]["Labels"]
    };
    if labels[LABEL] != id {
        return Err(format!(
            "refusing to remove or adopt {}: ownership label mismatch",
            r.name
        )
        .into());
    }
    Ok(true)
}

pub(super) fn remove(runtime: &str, id: &str, r: &Resource) -> Result<()> {
    if owned(runtime, id, r)? {
        let mut args = vec![r.kind.as_str(), "rm"];
        match r.kind.as_str() {
            "image" => args.push("--no-prune"),
            "container" => args.push("--force"),
            _ => (),
        }
        args.push(&r.name);
        invoke(runtime, &args)?;
    }
    Ok(())
}
