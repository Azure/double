//! Gives the disk space that a WSL distribution or the Podman machine freed back to Windows, as
//! `cargo xtask wsl clean` and `cargo xtask podman clean`.
//!
//! A WSL 2 distribution keeps its files in a virtual disk, a VHDX file on the Windows drive, that
//! grows as the distribution writes files and doesn't shrink when it deletes them. Both tasks trim
//! the distribution's file system so the virtual disk drops the freed blocks, shut WSL down, and
//! have WSL compact the file. `cargo xtask podman clean` first removes the unused containers,
//! images, and volumes that carry an Azure Double label, or with `--all` everything Podman
//! doesn't use. On Windows, the Podman machine is a WSL distribution.

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{Command, Output, Stdio};

use crate::succeeded;

const WSL_USAGE: &str = "Usage: cargo xtask wsl clean <distribution> [--dry-run]";
const PODMAN_USAGE: &str = "Usage: cargo xtask podman clean [--all] [--dry-run]";

/// The label keys that Azure Double's tasks and checks put on the containers and volumes they
/// make. A container also carries its image's labels, so a container prune by an image label would
/// remove a stopped dev container that an editor made from the dev container image.
const RUN_LABELS: [&str; 2] = ["org.azure.double.acceptance", "org.azure.double.run"];

/// The label keys that Azure Double's tasks, checks, and dev container image put on the images they
/// make.
const IMAGE_LABELS: [&str; 5] = [
    "org.azure.double.acceptance",
    "org.azure.double.base",
    "org.azure.double.run",
    "org.azure.double.test",
    "org.azure.double.toolchain",
];

/// The arguments of `podman system prune` that remove every stopped container, every image and
/// volume that no container uses, and the build cache, whichever program made them.
const PRUNE_ALL: [&str; 5] = ["system", "prune", "--all", "--volumes", "--force"];

/// What `cargo xtask podman clean` removes, and whether it only prints its plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PodmanOptions {
    all: bool,
    dry_run: bool,
}

/// The programs the tasks run. Tests replace it so they run no program.
trait Host {
    /// Runs `program` with `args` and returns its standard output, or an error with its status
    /// and standard error when it fails.
    fn run(&mut self, program: &str, args: &[&str]) -> Result<String, Box<dyn Error>>;

    /// Whether the host runs Windows, where WSL keeps each distribution in a VHDX file.
    fn windows(&self) -> bool;
}

#[derive(Debug)]
struct System;

impl Host for System {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
        // Without WSL_UTF8, wsl.exe prints its own messages in UTF-16.
        let output = Command::new(program)
            .args(args)
            .env("WSL_UTF8", "1")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not start {program}: {error}"))?;
        outcome(output, &format!("{program} {}", args.join(" ")))
    }

    fn windows(&self) -> bool {
        cfg!(windows)
    }
}

/// Returns a command's standard output, or an error with its status and message. `wsl.exe` prints
/// its errors on standard output, so that output is the message when standard error is empty.
fn outcome(mut output: Output, command: &str) -> Result<String, Box<dyn Error>> {
    if !output.status.success() && output.stderr.is_empty() {
        output.stderr = std::mem::take(&mut output.stdout);
    }
    succeeded(output, command)
}

/// Trims a WSL distribution's file system, shuts WSL down, and compacts the distribution's virtual
/// disk.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong, and an error when the host isn't Windows or a
/// step fails.
pub fn wsl(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let (distribution, dry_run) = parse_wsl(args).ok_or(WSL_USAGE)?;
    clean_distribution(&mut System, &distribution, dry_run, &mut io::stdout())
}

/// Removes the unused containers, images, and volumes that carry an Azure Double label, or with
/// `--all` everything Podman doesn't use, and with a WSL machine compacts the machine's virtual
/// disk.
///
/// # Errors
///
/// Returns the usage when the arguments are wrong, and an error when a step fails.
pub fn podman(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let options = parse_podman(args).ok_or(PODMAN_USAGE)?;
    clean_podman(&mut System, options, &mut io::stdout())
}

fn parse_wsl(mut args: impl Iterator<Item = OsString>) -> Option<(String, bool)> {
    if args.next()? != "clean" {
        return None;
    }
    let distribution = args.next()?.into_string().ok()?;
    if distribution.starts_with('-') {
        return None;
    }
    let dry_run = dry_run(args)?;
    Some((distribution, dry_run))
}

fn parse_podman(mut args: impl Iterator<Item = OsString>) -> Option<PodmanOptions> {
    if args.next()? != "clean" {
        return None;
    }
    let mut options = PodmanOptions {
        all: false,
        dry_run: false,
    };
    for arg in args {
        let flag = match arg.to_str()? {
            "--all" => &mut options.all,
            "--dry-run" => &mut options.dry_run,
            _ => return None,
        };
        if *flag {
            return None;
        }
        *flag = true;
    }
    Some(options)
}

/// Reads an optional `--dry-run` as the last argument.
fn dry_run(mut args: impl Iterator<Item = OsString>) -> Option<bool> {
    let dry_run = match args.next() {
        None => false,
        Some(arg) if arg == "--dry-run" => true,
        Some(_) => return None,
    };
    args.next().is_none().then_some(dry_run)
}

fn clean_distribution(
    host: &mut impl Host,
    distribution: &str,
    dry_run: bool,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    if !host.windows() {
        return Err(
            "cargo xtask wsl runs on Windows, where WSL keeps each distribution in a VHDX file."
                .into(),
        );
    }
    if dry_run {
        writeln!(
            out,
            "Would trim {distribution}, shut down WSL, and compact the virtual disk of {distribution}."
        )?;
        return Ok(());
    }
    trim(host, distribution, out)?;
    compact(host, distribution, out)
}

/// The `wsl` arguments that run `command` as root in `distribution`, without a shell.
fn as_root<'a>(distribution: &'a str, command: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["--distribution", distribution, "--user", "root", "--exec"];
    args.extend(command);
    args
}

/// Trims the distribution's file system, so its virtual disk drops the blocks it freed.
fn trim(
    host: &mut impl Host,
    distribution: &str,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let trimmed = host.run("wsl", &as_root(distribution, &["fstrim", "--verbose", "/"]))?;
    write!(out, "{trimmed}")?;
    Ok(())
}

/// Shuts WSL down and compacts the distribution's virtual disk.
fn compact(
    host: &mut impl Host,
    distribution: &str,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    // WSL keeps a stopped distribution's virtual disk open until its virtual machine stops, so
    // compaction fails after `wsl --terminate` while any distribution, or the idle timeout, keeps
    // the machine running.
    host.run("wsl", &["--shutdown"])?;
    writeln!(out, "Shut down WSL.")?;
    host.run("wsl", &["--manage", distribution, "--compact"])?;
    writeln!(out, "Compacted the virtual disk of {distribution}.")?;
    Ok(())
}

fn clean_podman(
    host: &mut impl Host,
    options: PodmanOptions,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let machine = if host.windows() {
        wsl_machine(host)?
    } else {
        None
    };
    let commands = prune_commands(options.all);
    if options.dry_run {
        for command in &commands {
            writeln!(out, "Would run podman {}.", command.join(" "))?;
        }
        if let Some((name, distribution)) = &machine {
            writeln!(
                out,
                "Would stop the Podman machine {name}, shut down WSL, which stops every WSL distribution, compact the virtual disk of {distribution}, and start the machine."
            )?;
        }
        return Ok(());
    }
    // A failed prune, such as one that an interrupted build's container blocks, doesn't stop the
    // other prunes or the compaction, so the task still frees what it can.
    let failed = prune(host, &commands, options.all, out)?;
    let prune_result = if failed == 0 {
        Ok(())
    } else {
        Err(format!("{failed} of {} prunes failed.", commands.len()).into())
    };
    let Some((name, distribution)) = machine else {
        return prune_result;
    };
    trim(host, &distribution, out)?;
    host.run("podman", &["machine", "stop", &name])?;
    writeln!(out, "Stopped the Podman machine {name}.")?;
    let compacted = compact(host, &distribution, out);
    // The machine starts again even when compaction fails, so Podman works as before.
    let started = host.run("podman", &["machine", "start", &name]);
    if started.is_ok() {
        writeln!(out, "Started the Podman machine {name}.")?;
    }
    let errors = [prune_result, compacted, started.map(drop)]
        .into_iter()
        .filter_map(Result::err)
        .map(|error| error.to_string())
        .collect::<Vec<_>>();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n").into())
    }
}

/// The `podman` arguments of each prune: one `podman system prune` with `all`, and otherwise a
/// container, image, and volume prune for each Azure Double label of that kind, since Podman
/// removes only what matches every label filter it's given.
fn prune_commands(all: bool) -> Vec<Vec<String>> {
    if all {
        return vec![PRUNE_ALL.map(str::to_owned).to_vec()];
    }
    let kinds: [(&[&str], &[&str]); 3] = [
        (&["container", "prune"], &RUN_LABELS),
        (&["image", "prune", "--all"], &IMAGE_LABELS),
        (&["volume", "prune"], &RUN_LABELS),
    ];
    kinds
        .iter()
        .flat_map(|(kind, labels)| {
            labels.iter().map(move |label| {
                let mut args = kind.iter().map(|&arg| arg.to_owned()).collect::<Vec<_>>();
                args.extend(["--force".to_owned(), "--filter".to_owned()]);
                args.push(format!("label={label}"));
                args
            })
        })
        .collect()
}

/// Runs each prune and prints what it removed: the space that `podman system prune` reports, or
/// the number of containers, images, and volumes that the labelled prunes list. Prints each prune
/// that fails, goes on, and returns how many failed.
fn prune(
    host: &mut impl Host,
    commands: &[Vec<String>],
    all: bool,
    out: &mut impl Write,
) -> Result<usize, Box<dyn Error>> {
    let mut removed = [0_usize; 3];
    let mut failed = 0;
    for args in commands {
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let printed = match host.run("podman", &args) {
            Ok(printed) => printed,
            Err(error) => {
                failed += 1;
                writeln!(out, "Could not prune: {}", error.to_string().trim_end())?;
                continue;
            }
        };
        if all {
            for line in printed
                .lines()
                .filter(|line| line.starts_with("Total reclaimed space"))
            {
                writeln!(out, "{line}")?;
            }
        } else {
            let kind = match args[0] {
                "container" => 0,
                "image" => 1,
                _ => 2,
            };
            removed[kind] += printed
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count();
        }
    }
    if !all {
        let [containers, images, volumes] = removed;
        writeln!(
            out,
            "Removed with an Azure Double label: {}, {}, {}.",
            count(containers, "container"),
            count(images, "image"),
            count(volumes, "volume")
        )?;
    }
    Ok(failed)
}

/// `number` and `noun`, with an `s` unless `number` is 1.
fn count(number: usize, noun: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{plural}")
}

/// The name of the default Podman machine and of its WSL distribution, when the machine runs on
/// WSL.
fn wsl_machine(host: &mut impl Host) -> Result<Option<(String, String)>, Box<dyn Error>> {
    let info = host.run(
        "podman",
        &[
            "machine",
            "info",
            "--format",
            "{{.Host.VMType}}\t{{.Host.DefaultMachine}}",
        ],
    )?;
    let Some(("wsl", name)) = info.trim().split_once('\t') else {
        return Ok(None);
    };
    if name.is_empty() {
        return Ok(None);
    }
    // Podman names a machine's distribution after the machine, with `podman-` in front unless the
    // name already starts with `podman`, as `WithPodmanPrefix` in
    // https://github.com/containers/podman/blob/v5.8.2/pkg/machine/env/dir.go#L142-L147 does.
    let distribution = if name.starts_with("podman") {
        name.to_owned()
    } else {
        format!("podman-{name}")
    };
    Ok(Some((name.to_owned(), distribution)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host that records each command and answers from a list of `(command, result)` pairs,
    /// where the command is the program and its arguments joined by spaces.
    struct Fake {
        windows: bool,
        answers: Vec<(String, Result<String, String>)>,
        calls: Vec<String>,
    }

    impl Fake {
        fn new(windows: bool, answers: &[(&str, Result<&str, &str>)]) -> Self {
            Self {
                windows,
                answers: answers
                    .iter()
                    .map(|(call, answer)| {
                        let answer = answer.map(str::to_owned).map_err(str::to_owned);
                        ((*call).to_owned(), answer)
                    })
                    .collect(),
                calls: Vec::new(),
            }
        }
    }

    impl Host for Fake {
        fn run(&mut self, program: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
            let call = format!("{program} {}", args.join(" "));
            self.calls.push(call.clone());
            let answer = self
                .answers
                .iter()
                .find(|(known, _)| *known == call)
                .map_or(Ok(String::new()), |(_, answer)| answer.clone());
            answer.map_err(Into::into)
        }

        fn windows(&self) -> bool {
            self.windows
        }
    }

    const TRIM: &str = "wsl --distribution dev --user root --exec fstrim --verbose /";
    const INFO: &str = "podman machine info --format {{.Host.VMType}}\t{{.Host.DefaultMachine}}";

    fn args(args: &[&str]) -> impl Iterator<Item = OsString> {
        args.iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn wsl_clean(host: &mut Fake, dry_run: bool) -> (Result<(), String>, String) {
        let mut out = Vec::new();
        let result = clean_distribution(host, "dev", dry_run, &mut out).map_err(|e| e.to_string());
        (result, String::from_utf8(out).unwrap())
    }

    fn podman_clean(host: &mut Fake, all: bool, dry_run: bool) -> (Result<(), String>, String) {
        let mut out = Vec::new();
        let options = PodmanOptions { all, dry_run };
        let result = clean_podman(host, options, &mut out).map_err(|e| e.to_string());
        (result, String::from_utf8(out).unwrap())
    }

    /// The labelled prunes, in the order the task runs them.
    fn labelled_prunes() -> Vec<String> {
        [
            ("container prune", &RUN_LABELS[..]),
            ("image prune --all", &IMAGE_LABELS[..]),
            ("volume prune", &RUN_LABELS[..]),
        ]
        .iter()
        .flat_map(|(kind, labels)| {
            labels
                .iter()
                .map(move |label| format!("podman {kind} --force --filter label={label}"))
        })
        .collect()
    }

    #[test]
    fn the_arguments_parse_or_give_the_usage() {
        assert_eq!(
            parse_wsl(args(&["clean", "dev"])),
            Some(("dev".into(), false))
        );
        assert_eq!(
            parse_wsl(args(&["clean", "dev", "--dry-run"])),
            Some(("dev".into(), true))
        );
        assert_eq!(parse_wsl(args(&["clean"])), None);
        assert_eq!(parse_wsl(args(&["clean", "--dry-run"])), None);
        assert_eq!(parse_wsl(args(&["clean", "dev", "--force"])), None);
        assert_eq!(parse_wsl(args(&["prune", "dev"])), None);
        let options = |all, dry_run| Some(PodmanOptions { all, dry_run });
        assert_eq!(parse_podman(args(&["clean"])), options(false, false));
        assert_eq!(
            parse_podman(args(&["clean", "--dry-run"])),
            options(false, true)
        );
        assert_eq!(
            parse_podman(args(&["clean", "--all"])),
            options(true, false)
        );
        assert_eq!(
            parse_podman(args(&["clean", "--dry-run", "--all"])),
            options(true, true)
        );
        assert_eq!(parse_podman(args(&["clean", "--all", "--all"])), None);
        assert_eq!(parse_podman(args(&["clean", "--dry-run", "more"])), None);
        assert_eq!(parse_podman(args(&[])), None);
    }

    #[test]
    fn a_failed_wsl_command_reports_what_it_printed() {
        #[cfg(unix)]
        use std::os::unix::process::ExitStatusExt;
        #[cfg(windows)]
        use std::os::windows::process::ExitStatusExt;
        let output = Output {
            status: ExitStatusExt::from_raw(1),
            stdout: b"Error code: Wsl/Service/ERROR_SHARING_VIOLATION\n".to_vec(),
            stderr: Vec::new(),
        };
        let error = outcome(output, "wsl --manage dev --compact")
            .unwrap_err()
            .to_string();
        assert!(
            error.starts_with("wsl --manage dev --compact failed"),
            "{error}"
        );
        assert!(error.contains("ERROR_SHARING_VIOLATION"), "{error}");
    }
    #[test]
    fn wsl_clean_trims_stops_and_compacts() {
        let mut host = Fake::new(
            true,
            &[(TRIM, Ok("/: 90 GiB (96636764160 bytes) trimmed\n"))],
        );
        let (result, out) = wsl_clean(&mut host, false);
        assert_eq!(result, Ok(()));
        assert_eq!(
            host.calls,
            [TRIM, "wsl --shutdown", "wsl --manage dev --compact"]
        );
        assert_eq!(
            out,
            "/: 90 GiB (96636764160 bytes) trimmed\n\
             Shut down WSL.\n\
             Compacted the virtual disk of dev.\n"
        );
    }

    #[test]
    fn wsl_dry_run_changes_nothing() {
        let mut host = Fake::new(true, &[]);
        let (result, out) = wsl_clean(&mut host, true);
        assert_eq!(result, Ok(()));
        assert_eq!(host.calls, Vec::<String>::new());
        assert_eq!(
            out,
            "Would trim dev, shut down WSL, and compact the virtual disk of dev.\n"
        );
    }

    #[test]
    fn wsl_clean_stops_at_a_failed_step() {
        let mut host = Fake::new(true, &[(TRIM, Err("fstrim failed"))]);
        let (result, _) = wsl_clean(&mut host, false);
        assert_eq!(result, Err("fstrim failed".into()));
        assert_eq!(host.calls, [TRIM]);
    }
    #[test]
    fn wsl_clean_needs_windows() {
        let mut host = Fake::new(false, &[]);
        let (result, _) = wsl_clean(&mut host, false);
        assert!(result.unwrap_err().contains("runs on Windows"));
        assert_eq!(host.calls, Vec::<String>::new());
    }

    #[test]
    fn podman_clean_removes_only_what_carries_an_azure_double_label() {
        let mut host = Fake::new(
            false,
            &[
                (
                    "podman container prune --force --filter label=org.azure.double.run",
                    Ok("0123abcd\n4567ef01\n"),
                ),
                (
                    "podman image prune --all --force --filter label=org.azure.double.base",
                    Ok("89ab\n"),
                ),
                (
                    "podman volume prune --force --filter label=org.azure.double.acceptance",
                    Ok("double-1-cache\n"),
                ),
            ],
        );
        let (result, out) = podman_clean(&mut host, false, false);
        assert_eq!(result, Ok(()));
        assert_eq!(host.calls, labelled_prunes());
        assert_eq!(
            out,
            "Removed with an Azure Double label: 2 containers, 1 image, 1 volume.\n"
        );
    }

    #[test]
    fn no_container_prune_filters_on_an_image_label() {
        let container_prunes = prune_commands(false)
            .into_iter()
            .filter(|args| args[0] == "container")
            .map(|args| args.join(" "))
            .collect::<Vec<_>>();
        assert_eq!(
            container_prunes,
            [
                "container prune --force --filter label=org.azure.double.acceptance",
                "container prune --force --filter label=org.azure.double.run",
            ]
        );
    }

    #[test]
    fn podman_clean_all_prunes_everything_and_compacts_a_wsl_machine() {
        let mut host = Fake::new(
            true,
            &[
                (INFO, Ok("wsl\tmachine-default\n")),
                (
                    "podman system prune --all --volumes --force",
                    Ok("0123abcd\nTotal reclaimed space: 61.5GB\n"),
                ),
            ],
        );
        let (result, out) = podman_clean(&mut host, true, false);
        assert_eq!(result, Ok(()));
        assert_eq!(
            host.calls,
            [
                INFO,
                "podman system prune --all --volumes --force",
                "wsl --distribution podman-machine-default --user root --exec fstrim --verbose /",
                "podman machine stop machine-default",
                "wsl --shutdown",
                "wsl --manage podman-machine-default --compact",
                "podman machine start machine-default",
            ]
        );
        assert_eq!(
            out,
            "Total reclaimed space: 61.5GB\n\
             Stopped the Podman machine machine-default.\n\
             Shut down WSL.\n\
             Compacted the virtual disk of podman-machine-default.\n\
             Started the Podman machine machine-default.\n"
        );
    }

    #[test]
    fn a_failed_prune_doesnt_stop_the_others_or_the_compaction() {
        let blocked = "podman image prune --all --force --filter label=org.azure.double.base";
        let mut host = Fake::new(
            true,
            &[
                (INFO, Ok("wsl\tpodman-machine-default\n")),
                (blocked, Err("image is in use by a container")),
            ],
        );
        let (result, out) = podman_clean(&mut host, false, false);
        assert_eq!(
            result,
            Err(format!("1 of {} prunes failed.", labelled_prunes().len()))
        );
        let mut expected = vec![INFO.to_owned()];
        expected.extend(labelled_prunes());
        expected.extend(
            [
                "wsl --distribution podman-machine-default --user root --exec fstrim --verbose /",
                "podman machine stop podman-machine-default",
                "wsl --shutdown",
                "wsl --manage podman-machine-default --compact",
                "podman machine start podman-machine-default",
            ]
            .map(str::to_owned),
        );
        assert_eq!(host.calls, expected);
        assert!(
            out.starts_with("Could not prune: image is in use by a container\n"),
            "{out}"
        );
        assert!(
            out.ends_with("Started the Podman machine podman-machine-default.\n"),
            "{out}"
        );
    }

    #[test]
    fn podman_clean_starts_the_machine_when_compaction_fails() {
        let mut host = Fake::new(
            true,
            &[
                (INFO, Ok("wsl\tpodman-machine-default\n")),
                (
                    "wsl --manage podman-machine-default --compact",
                    Err("compaction failed"),
                ),
            ],
        );
        let (result, out) = podman_clean(&mut host, false, false);
        assert_eq!(result, Err("compaction failed".into()));
        assert_eq!(
            host.calls.last().map(String::as_str),
            Some("podman machine start podman-machine-default")
        );
        assert!(out.ends_with("Started the Podman machine podman-machine-default.\n"));
    }

    #[test]
    fn podman_clean_reports_both_errors_when_the_machine_doesnt_start_either() {
        let mut host = Fake::new(
            true,
            &[
                (INFO, Ok("wsl\tpodman-machine-default\n")),
                (
                    "wsl --manage podman-machine-default --compact",
                    Err("compaction failed"),
                ),
                (
                    "podman machine start podman-machine-default",
                    Err("start failed"),
                ),
            ],
        );
        let (result, out) = podman_clean(&mut host, false, false);
        assert_eq!(result, Err("compaction failed\nstart failed".into()));
        assert!(!out.contains("Started"));
    }

    #[test]
    fn podman_clean_only_prunes_without_a_wsl_machine() {
        for (windows, info) in [
            (false, None),
            (true, Some("hyperv\tpodman-machine-default\n")),
        ] {
            let answers = info
                .map(|info| (INFO, Ok(info)))
                .into_iter()
                .collect::<Vec<_>>();
            let mut host = Fake::new(windows, &answers);
            let (result, _) = podman_clean(&mut host, true, false);
            assert_eq!(result, Ok(()));
            assert_eq!(
                host.calls.last().map(String::as_str),
                Some("podman system prune --all --volumes --force")
            );
        }
    }

    #[test]
    fn podman_dry_run_prints_each_command_and_changes_nothing() {
        let mut host = Fake::new(true, &[(INFO, Ok("wsl\tpodman-machine-default\n"))]);
        let (result, out) = podman_clean(&mut host, false, true);
        assert_eq!(result, Ok(()));
        assert_eq!(host.calls, [INFO]);
        let mut expected = labelled_prunes()
            .iter()
            .map(|call| format!("Would run {call}."))
            .collect::<Vec<_>>()
            .join("\n");
        expected.push('\n');
        expected.push_str("Would stop the Podman machine podman-machine-default, shut down WSL, which stops every WSL distribution, compact the virtual disk of podman-machine-default, and start the machine.\n");
        assert_eq!(out, expected);
    }
}
