//! Provision from the committed checkout, then run the ordinary CI command offline.

use std::env;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::ci;

use super::{Kind, Manifest, Resource, Result, Runtime, begin, cleanup, create, created, engine};

const BASE: &str = include_str!("../../ci/azure-linux-image");
const LABEL: &str = "org.azure.double.run";

fn checked(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{} failed: {status}", command.get_program().display()).into());
    }
    Ok(())
}

fn revision(root: &Path, rev: &str) -> Result<String> {
    Ok(crate::succeeded(
        Command::new("git")
            .current_dir(root)
            .args(["rev-parse", rev])
            .output()?,
        "git rev-parse",
    )?
    .trim()
    .to_owned())
}

fn copy(runtime: Runtime, source: &OsStr, dest: &str) -> Result<()> {
    checked(Command::new(runtime.name()).arg("cp").arg(source).arg(dest))
}

fn execute(runtime: Runtime, args: &[&str]) -> Result<()> {
    checked(Command::new(runtime.name()).args(args))
}

/// Records an engine resource as pending before the run creates it.
fn reserve(root: &Path, run: &Manifest, kind: Kind, role: &str) -> Result<Resource> {
    Ok(begin(root, run.runtime, &run.id, kind, role)?.0)
}

fn mark_created(root: &Path, run: &Manifest, resource: &Resource) -> Result<()> {
    Manifest::update(root, &run.id, run.runtime, |latest| {
        created(latest, resource, None);
        Ok(())
    })?;
    Ok(())
}

fn inspect(run: &Manifest, resource: &Resource) -> Result<()> {
    if !engine::owned(run.runtime, &run.id, resource)? {
        return Err(format!("missing recorded container: {}", resource.name).into());
    }
    let format = format!(
        "{{{{.Id}}}} {{{{.Name}}}} {{{{.Created}}}} {{{{index .Config.Labels \"{LABEL}\"}}}} {{{{.HostConfig.NetworkMode}}}}"
    );
    let info = crate::succeeded(
        Command::new(run.runtime.name())
            .args(["container", "inspect", "--format", &format, &resource.name])
            .output()?,
        "container inspect",
    )?;
    writeln!(io::stdout(), "Run inspection: {}", info.trim())?;
    Ok(())
}

fn checkout(root: &Path, run: &Manifest, commit: &str, tree: &str) -> Result<PathBuf> {
    let scratch = create(root, run.runtime, &run.id, Kind::Directory, "checkout")?;
    let clone = run.dir.join(scratch.name);
    checked(
        Command::new("git")
            .args([
                "-c",
                "core.autocrlf=false",
                "clone",
                "--no-local",
                "--depth",
                "1",
                "--no-tags",
            ])
            .arg(root)
            .arg(&clone),
    )?;
    checked(
        Command::new("git")
            .current_dir(&clone)
            .args(["remote", "remove", "origin"]),
    )?;
    if revision(&clone, "HEAD")? != commit || revision(&clone, "HEAD^{tree}")? != tree {
        return Err("checkout does not match the requested HEAD and tree".into());
    }
    Ok(clone)
}

/// The volume that mounts the input cache that `DOUBLE_INPUT_CACHE` names, read-only, into the
/// provisioning container. The cache replaces the Cargo settings that `DOUBLE_CARGO_CONFIG`
/// copies in, so a run takes one or the other.
fn input_cache(cache: Option<&OsStr>, cargo_config: bool) -> Result<Option<String>> {
    let Some(cache) = cache else {
        return Ok(None);
    };
    if cargo_config {
        return Err("set DOUBLE_INPUT_CACHE or DOUBLE_CARGO_CONFIG, not both".into());
    }
    let path = cache
        .to_str()
        .filter(|path| Path::new(path).has_root())
        .ok_or_else(|| {
            format!(
                "DOUBLE_INPUT_CACHE names a directory by its full path on the engine's host, \
                 not {}",
                cache.display()
            )
        })?;
    Ok(Some(format!("{path}:/input-cache:ro")))
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn provision(root: &Path, run: &Manifest, commit: &str, tree: &str) -> Result<Resource> {
    let runtime = run.runtime;
    let cache = input_cache(
        env::var_os("DOUBLE_INPUT_CACHE").as_deref(),
        env::var_os("DOUBLE_CARGO_CONFIG").is_some(),
    )?;
    let base = BASE.trim();
    if !Command::new(runtime.name())
        .args(["image", "inspect", base])
        .output()?
        .status
        .success()
    {
        execute(runtime, &["pull", base])?;
    }
    let clone = checkout(root, run, commit, tree)?;
    let prep = reserve(root, run, Kind::Container, "provision")?;
    let name = &prep.name;
    let label = format!("{LABEL}={}", run.id);
    let mut args = vec![
        "run",
        "--pull=never",
        "--detach",
        "--name",
        name,
        "--label",
        &label,
    ];
    if let Some(volume) = &cache {
        args.extend(["--volume", volume]);
    }
    args.extend([base, "sleep", "infinity"]);
    execute(runtime, &args)?;
    mark_created(root, run, &prep)?;
    inspect(run, &prep)?;
    copy(runtime, clone.as_os_str(), &format!("{name}:/build"))?;
    execute(
        runtime,
        &[
            "exec",
            name,
            "bash",
            "/build/xtask/ci/provision.sh",
            "system",
        ],
    )?;
    if let Some(config) = env::var_os("DOUBLE_CARGO_CONFIG") {
        copy(
            runtime,
            &config,
            &format!("{name}:/home/dev/.cargo/config.toml"),
        )?;
        execute(
            runtime,
            &[
                "exec",
                name,
                "chown",
                "dev:dev",
                "/home/dev/.cargo/config.toml",
            ],
        )?;
    }
    execute(
        runtime,
        &[
            "exec",
            "--user",
            "dev",
            "--env",
            "HOME=/home/dev",
            "--workdir",
            "/build",
            name,
            "bash",
            "xtask/ci/provision.sh",
            "packages",
            commit,
            tree,
        ],
    )?;
    let image = reserve(root, run, Kind::Image, "prepared")?;
    execute(
        runtime,
        &[
            "commit",
            "--change",
            &format!("LABEL {label}"),
            name,
            &image.name,
        ],
    )?;
    mark_created(root, run, &image)?;
    engine::remove(runtime, &run.id, &prep)?;
    Ok(image)
}

/// How many compiler jobs Cargo runs at once in the acceptance container. One job uses the least
/// memory; a host with memory to spare sets `DOUBLE_CI_BUILD_JOBS`.
fn build_jobs(requested: Option<&str>) -> Result<u32> {
    match requested.map(str::parse) {
        None => Ok(1),
        Some(Ok(jobs)) if jobs > 0 => Ok(jobs),
        Some(_) => Err(format!(
            "DOUBLE_CI_BUILD_JOBS takes a whole number of jobs above zero, not {}",
            requested.unwrap_or_default()
        )
        .into()),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn check(root: &Path, run: &Manifest) -> Result<ExitCode> {
    let requested = env::var("DOUBLE_CI_BUILD_JOBS").ok();
    let jobs = format!("CARGO_BUILD_JOBS={}", build_jobs(requested.as_deref())?);
    let steps = ci::requested()?;
    let commit = revision(root, "HEAD")?;
    let tree = revision(root, "HEAD^{tree}")?;
    let image = provision(root, run, &commit, &tree)?;
    let container = reserve(root, run, Kind::Container, "accept")?;
    let name = &container.name;
    let runtime = run.runtime;
    let label = format!("{LABEL}={}", run.id);
    let mut args = vec![
        "run",
        "--detach",
        "--pull=never",
        "--network",
        "none",
        "--user",
        "dev",
        "--env",
        "HOME=/home/dev",
        "--env",
        "PATH=/home/dev/.cargo/bin:/usr/bin:/bin",
        "--env",
        "CARGO_NET_OFFLINE=true",
        "--env",
        &jobs,
        "--env",
        "CARGO_INCREMENTAL=0",
        "--env",
        "CARGO_PROFILE_DEV_DEBUG=0",
    ];
    args.extend([
        "--workdir",
        "/build",
        "--name",
        name,
        "--label",
        &label,
        &image.name,
        "bash",
        "-ec",
        "test \"$(git rev-parse HEAD)\" = \"$1\" && test \"$(git rev-parse 'HEAD^{tree}')\" = \"$2\" && exec cargo xtask ci \"${@:3}\"",
        "ci",
        &commit,
        &tree,
    ]);
    if let Some(steps) = &steps {
        args.extend([ci::STEPS_ARGUMENT, steps.as_str()]);
    }
    execute(runtime, &args)?;
    mark_created(root, run, &container)?;
    inspect(run, &container)?;
    execute(runtime, &["logs", "--follow", name])?;
    let status = crate::succeeded(
        Command::new(runtime.name()).args(["wait", name]).output()?,
        "container wait",
    )?;
    Ok(ExitCode::from(status.trim().parse::<u8>()?))
}

pub(crate) fn acceptance(runtime: &str) -> Result<ExitCode> {
    let runtime = Runtime::parse(runtime)?;
    // Step names are checked before the run starts, so a mistyped name creates nothing.
    ci::requested()?;
    let root = crate::workspace_root().canonicalize()?;
    let run = Manifest::start(&root, runtime)?;
    writeln!(io::stdout(), "Run ID: {}", run.id)?;
    let result = check(&root, &run);
    // `run` is the manifest's first version; the latest version records the resources.
    let cleaned = Manifest::load(&root, &run.id, runtime).and_then(|latest| cleanup(&latest));
    if let Err(error) = cleaned {
        writeln!(io::stderr(), "Cleanup failed for {}: {error}", run.id)?;
        if matches!(&result, Ok(code) if *code == ExitCode::SUCCESS) {
            return Err(error);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{build_jobs, input_cache};

    #[test]
    fn the_input_cache_mounts_read_only_and_only_when_named() {
        assert_eq!(input_cache(None, true).unwrap(), None);
        assert_eq!(
            input_cache(Some(OsStr::new("/srv/cache")), false)
                .unwrap()
                .as_deref(),
            Some("/srv/cache:/input-cache:ro")
        );
    }

    #[test]
    fn an_input_cache_with_cargo_settings_or_a_relative_path_is_refused() {
        let both = input_cache(Some(OsStr::new("/srv/cache")), true).unwrap_err();
        assert_eq!(
            both.to_string(),
            "set DOUBLE_INPUT_CACHE or DOUBLE_CARGO_CONFIG, not both"
        );
        for path in ["cache", "../cache"] {
            let error = input_cache(Some(OsStr::new(path)), false).unwrap_err();
            assert!(
                error.to_string().ends_with(&format!("not {path}")),
                "{error}"
            );
        }
    }

    #[test]
    fn the_container_builds_with_one_job_unless_the_host_asks_for_more() {
        assert_eq!(build_jobs(None).unwrap(), 1);
        assert_eq!(build_jobs(Some("4")).unwrap(), 4);
    }

    #[test]
    fn a_job_count_that_is_not_a_positive_number_is_refused() {
        for requested in ["0", "-1", "many", ""] {
            let error = build_jobs(Some(requested)).unwrap_err().to_string();
            assert_eq!(
                error,
                format!(
                    "DOUBLE_CI_BUILD_JOBS takes a whole number of jobs above zero, not {requested}"
                )
            );
        }
    }
}
