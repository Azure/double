//! Exact-name engine operations, with ownership checked before removal.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU16;
use std::process::{Command, Output};

use serde_json::Value;

use super::{Kind, Resource, Result, Runtime};

/// The label that marks an engine resource with the ID of the run that created it.
pub(crate) const LABEL: &str = "org.azure.double.run";
/// Starts of a published container, counting the first one.
const PUBLISH_ATTEMPTS: usize = 3;

fn output(runtime: Runtime, args: &[&str]) -> Result<Output> {
    let exe = runtime.name();
    Command::new(exe)
        .args(args)
        .output()
        .map_err(|e| format!("start {exe}: {e}").into())
}

fn require_success(runtime: Runtime, out: Output) -> Result<Vec<u8>> {
    if !out.status.success() {
        return Err(format!(
            "{} ({}): {}",
            runtime.name(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )
        .into());
    }
    Ok(out.stdout)
}

fn invoke(runtime: Runtime, args: &[&str]) -> Result<Vec<u8>> {
    require_success(runtime, output(runtime, args)?)
}

pub(super) fn create(runtime: Runtime, id: &str, r: &Resource) -> Result<()> {
    let label = format!("{LABEL}={id}");
    let mut args = vec![r.kind.name(), "create", "--label", &label];
    // Containers on an internal network can't reach addresses outside it.
    if r.kind == Kind::Network {
        args.push("--internal");
    }
    args.push(&r.name);
    invoke(runtime, &args)?;
    if !owned(runtime, id, r)? {
        return Err("created resource not found".into());
    }
    Ok(())
}

pub(super) fn owned(runtime: Runtime, id: &str, r: &Resource) -> Result<bool> {
    let kind = r.kind.name();
    let out = output(runtime, &[kind, "exists", &r.name])?;
    if out.status.code() == Some(1) {
        return Ok(false);
    }
    require_success(runtime, out)?;
    let data: Value = serde_json::from_slice(&invoke(runtime, &[kind, "inspect", &r.name])?)?;
    let labels = match r.kind {
        Kind::Network => &data[0]["labels"],
        Kind::Image | Kind::Container => &data[0]["Config"]["Labels"],
        _ => &data[0]["Labels"],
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

pub(super) fn publish(
    runtime: Runtime,
    id: &str,
    r: &Resource,
    network: &str,
    container: NonZeroU16,
    image: &str,
    command: &[String],
) -> Result<NonZeroU16> {
    let label = format!("{LABEL}={id}");
    let publish = format!("127.0.0.1::{container}/tcp");
    let mut args = vec![
        "run",
        "--detach",
        "--pull=never",
        "--label",
        &label,
        "--name",
        &r.name,
        "--network",
        network,
        "--publish",
        &publish,
        "--",
        image,
    ];
    args.extend(command.iter().map(String::as_str));
    for attempt in 1..=PUBLISH_ATTEMPTS {
        let out = output(runtime, &args)?;
        // Podman picks a free host port when it creates the container and
        // binds it when the container starts. Another socket can take the port
        // in between. Podman reports that with the generic start status, so
        // the system error text is the only signal.
        if attempt < PUBLISH_ATTEMPTS
            && out.status.code() == Some(126)
            && String::from_utf8_lossy(&out.stderr).contains("address already in use")
        {
            remove(runtime, id, r)?;
            continue;
        }
        require_success(runtime, out)?;
        break;
    }
    let bytes = invoke(runtime, &["port", &r.name, &format!("{container}/tcp")])?;
    let addr: SocketAddrV4 = std::str::from_utf8(&bytes)?.trim().parse()?;
    if *addr.ip() != Ipv4Addr::LOCALHOST {
        return Err("engine did not publish to IPv4 loopback".into());
    }
    NonZeroU16::new(addr.port()).ok_or_else(|| "engine returned an unassigned port".into())
}

fn removal_argv(runtime: Runtime, kind: Kind, name: &str) -> Result<(Runtime, Vec<&str>)> {
    let mut args = vec![kind.name(), "rm"];
    match kind {
        Kind::Container => args.push("--force"),
        Kind::Image => args.push("--no-prune"),
        Kind::Network | Kind::Volume => (),
        Kind::Directory => return Err("a directory is not an engine resource".into()),
    }
    args.push(name);
    Ok((runtime, args))
}

pub(super) fn remove(runtime: Runtime, id: &str, r: &Resource) -> Result<()> {
    if owned(runtime, id, r)? {
        let (program, argv) = removal_argv(runtime, r.kind, &r.name)?;
        invoke(program, &argv)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_targets_one_exact_recorded_name() {
        let name = "double-0123456789abcdef-client";
        for (kind, expected) in [
            (Kind::Container, &["container", "rm", "--force", name][..]),
            (Kind::Network, &["network", "rm", name][..]),
            (Kind::Volume, &["volume", "rm", name][..]),
            (Kind::Image, &["image", "rm", "--no-prune", name][..]),
        ] {
            let (program, args) = removal_argv(Runtime::Podman, kind, name).unwrap();
            assert_eq!(program.name(), "podman");
            assert_eq!(args, expected, "{}", kind.name());
        }
    }
}
