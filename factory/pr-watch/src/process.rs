//! Runs the programs the watcher drives.
use std::{
    path::Path,
    process::{Command, Stdio},
};

/// Runs `program` with `args` in `dir`, or in the watcher's folder, with `env` added, and returns
/// its standard output. The program's standard error passes through to the watcher's.
pub(crate) fn run(
    program: &str,
    args: &[&str],
    dir: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    let (code, stdout) = output(program, args, dir, env)?;
    if code == Some(0) {
        return Ok(stdout);
    }
    Err(match code {
        Some(code) => format!("{program} {} failed with exit code {code}.", args.join(" ")),
        None => format!("{program} {} failed without an exit code.", args.join(" ")),
    })
}

/// Runs `program` like [`run`] and returns its exit code, if it has one, and its standard
/// output, whatever the code.
pub(crate) fn output(
    program: &str,
    args: &[&str],
    dir: Option<&Path>,
    env: &[(&str, &str)],
) -> Result<(Option<i32>, Vec<u8>), String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stderr(Stdio::inherit());
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let out = command
        .output()
        .map_err(|error| format!("cannot run {program}: {error}"))?;
    Ok((out.status.code(), out.stdout))
}

/// Runs `program` like [`run`] and returns its standard output as trimmed text.
pub(crate) fn text(program: &str, args: &[&str], dir: Option<&Path>) -> Result<String, String> {
    let out = run(program, args, dir, &[])?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}
