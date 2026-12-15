//! Runs the commands of a guide, such as the [getting-started guide](../../docs/getting-started.md),
//! the way a reader runs them, and checks that each command prints what the guide shows.
//!
//! A fenced block whose info string has the word `runnable` after its language holds one
//! command, without a `$ ` prompt, so a reader can copy the block as it is. A line that ends with
//! `\` continues the command on the next line. A `console output` block right after it holds the
//! output that the guide shows. A `...` line in it stands for any number of lines, and `[..]`
//! within a line stands for any text, such as a time that differs on every run. A command without
//! an output block must print nothing. One more word chooses where the command runs:
//!
//! - No word: on the *machine*, a container of the pinned Azure Linux 4 core image with no
//!   network, as the `dev` account in one Bash login shell that starts in `/home/dev/double`, the
//!   folder where a reader keeps the repository. Variables and the working directory carry over
//!   from one command to the next, as in a terminal.
//! - `build`: on this computer, in the workspace root, in one Bash shell, without
//!   `CARGO_TARGET_DIR`, so Cargo writes to `target` as it does for a reader.
//! - `azure-cli`: in a container of the pinned Azure CLI image that shares the machine's loopback
//!   network, so `127.0.0.1` reaches the same listeners.
//! - `background`: on the machine, for one command that keeps running, such as
//!   `azure-double start`. Its output block is required. The check waits until the command has
//!   printed that output, then runs the next blocks, as a reader does in a second terminal.
//!   Before the next `background` block, and after the last block, it sends SIGINT, as Ctrl+C
//!   does, and expects exit status 0.
//!
//! `copy=<directory>` on a `build` block copies each file in that directory, relative to the
//! workspace root, to the same directory under the machine's `/home/dev/double` after the
//! command runs. A block with `file=<name>`, and no other word, is written to that file in the
//! machine's `/home/dev/double`.
//!
//! A block with the word `windows`, such as `powershell windows`, holds a command for Windows.
//! The check doesn't run it, and reports that it skipped it. It may have an output block.
//!
//! The check doesn't act on a block with only a language, and such a block has no output block.
//! Any other word in a block's info string must be one of the words above, and a block with words
//! after its language must have `runnable`, `file=`, or `windows`, so a misspelled word stops the
//! check instead of skipping a block.
//!
//! A block may be indented, as in a numbered step. The check then reads each line of the block
//! without the fence's indentation, as Markdown does. A guide without a `runnable` block fails,
//! so a guide whose blocks the check can't read can't pass without running anything.
//!
//! Every command must exit with status 0. The check stops at the first command that fails, since
//! later steps build on earlier ones. A command that runs past its time limit fails, and its shell
//! stops together with every process the shell started, so a build left behind doesn't keep
//! running.

mod blocks;
mod shell;

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::thread;
use std::time::Duration;

use crate::run::Run;
use crate::workspace_root;
use blocks::{Command, Place, Step, matches, parse};
use shell::{Container, Shell};

const USAGE: &str = "Usage: cargo xtask guide-check [<guide>]";
/// The guide the task checks when no path is given, relative to the workspace root.
const GUIDE: &str = "docs/getting-started.md";
/// Azure Linux 4 core, tag `4-2026120601`, the image `.github/workflows/ci.yml` pins.
const MACHINE_IMAGE: &str = "mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5";
/// Azure CLI 2.94.1, the release that the CLI guide cites for `az cloud register`.
const AZURE_CLI_IMAGE: &str = "mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a";
const HOME: &str = "/home/dev";
/// The folder where a reader keeps the repository, and where the machine's commands run.
const REPOSITORY: &str = "/home/dev/double";
/// A build compiles the release, so it may take minutes.
const BUILD_LIMIT: Duration = Duration::from_mins(30);
const COMMAND_LIMIT: Duration = Duration::from_secs(60);
/// A background command must print its output within `READY_POLLS` polls, `POLL` apart.
const READY_POLLS: u32 = 150;
const POLL: Duration = Duration::from_millis(200);

/// Runs the guide given as the only argument, or `docs/getting-started.md`.
///
/// # Errors
///
/// Returns an error when the arguments are invalid, the guide can't be read or parsed, a
/// container can't start, a command fails or prints other output than the guide shows, or
/// cleanup fails.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    let mut args = args.into_iter();
    let guide = args.next().unwrap_or_else(|| GUIDE.into());
    if args.next().is_some() || guide.to_string_lossy().starts_with('-') {
        return Err(USAGE.into());
    }
    let shown = guide.to_string_lossy().into_owned();
    let path = workspace_root().join(&guide);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let steps = parse(&text).map_err(|error| format!("{shown}:{error}"))?;

    let run = Run::start()?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "run {}", run.id)?;
    writeln!(stdout, "guide {shown}")?;
    writeln!(stdout, "image {MACHINE_IMAGE}")?;
    if steps.iter().any(|step| {
        matches!(
            step,
            Step::Run {
                place: Place::AzureCli,
                ..
            }
        )
    }) {
        writeln!(stdout, "image {AZURE_CLI_IMAGE}")?;
    }
    stdout.flush()?;
    let result = walk(&run, &shown, &steps, &mut stdout);
    drop(stdout);
    let cleanup = run.cleanup();
    result?;
    cleanup
}

fn indent(text: &str) -> String {
    text.lines().fold(String::new(), |indented, line| {
        indented + "    " + line + "\n"
    })
}

fn mismatch(shown: &[String], printed: &str) -> String {
    format!(
        "the guide shows\n{}but the command printed\n{}",
        indent(&shown.join("\n")),
        indent(printed)
    )
}

fn failed(guide: &str, command: &Command, reason: &str) -> String {
    format!(
        "FAILED {guide}:{} $ {}: {reason}",
        command.line,
        command.title()
    )
}

/// Runs every step in order. Stops at the first failure.
fn walk(
    run: &Run,
    guide: &str,
    steps: &[Step],
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let machine = Container::start(run, "machine", MACHINE_IMAGE, "none")?;
    machine.add_dev()?;
    let mut terminal = machine.login()?;
    let mut build = None;
    let mut azure_cli = None;
    let mut background: Option<&Command> = None;
    for step in steps {
        match step {
            Step::File {
                line,
                name,
                contents,
            } => {
                machine.write(name, contents.as_bytes())?;
                writeln!(out, "ok {guide}:{line} file {name}")?;
            }
            Step::Background(command) => {
                if let Some(running) = background.take() {
                    stop(&mut terminal, running).map_err(|error| failed(guide, running, &error))?;
                    writeln!(out, "ok {guide}:{} stopped with status 0", running.line)?;
                }
                start(&mut terminal, command).map_err(|error| failed(guide, command, &error))?;
                writeln!(
                    out,
                    "ok {guide}:{} $ {} (running)",
                    command.line,
                    command.title()
                )?;
                background = Some(command);
            }
            Step::Run {
                place,
                command,
                copy,
            } => {
                let (shell, limit) = match place {
                    Place::Machine => (&mut terminal, COMMAND_LIMIT),
                    Place::Build => {
                        if build.is_none() {
                            build = Some(Shell::build()?);
                        }
                        (build.as_mut().ok_or("no build shell")?, BUILD_LIMIT)
                    }
                    Place::AzureCli => {
                        if azure_cli.is_none() {
                            let container = Container::start(
                                run,
                                "azure-cli",
                                AZURE_CLI_IMAGE,
                                &format!("container:{}", machine.name),
                            )?;
                            azure_cli = Some(container.root()?);
                        }
                        (
                            azure_cli.as_mut().ok_or("no Azure CLI shell")?,
                            COMMAND_LIMIT,
                        )
                    }
                };
                check(shell, command, limit).map_err(|error| failed(guide, command, &error))?;
                writeln!(out, "ok {guide}:{} $ {}", command.line, command.title())?;
                if let Some(directory) = copy {
                    let names = machine.copy(directory)?;
                    writeln!(out, "ok copy {directory}: {}", names.join(" "))?;
                }
            }
            Step::Windows { line } => {
                writeln!(out, "skip {guide}:{line} windows")?;
            }
        }
        out.flush()?;
    }
    if let Some(running) = background {
        stop(&mut terminal, running).map_err(|error| failed(guide, running, &error))?;
        writeln!(out, "ok {guide}:{} stopped with status 0", running.line)?;
    }
    Ok(())
}

/// Runs `command` and checks that it exits with status 0 and prints what the guide shows.
fn check(shell: &mut Shell, command: &Command, limit: Duration) -> Result<(), String> {
    let (printed, status) = shell.run(&command.text, limit)?;
    if status != 0 {
        return Err(format!(
            "it exited with status {status}; it printed\n{}",
            indent(&printed)
        ));
    }
    if !matches(&command.output, &printed) {
        return Err(mismatch(&command.output, &printed));
    }
    Ok(())
}

/// Starts a background command and waits until it prints what the guide shows.
fn start(terminal: &mut Shell, command: &Command) -> Result<(), String> {
    let log = format!("/tmp/guide-{}.log", command.line);
    terminal.run(
        &format!("{} >{log} 2>&1 &\n__guide_background=$!", command.text),
        COMMAND_LIMIT,
    )?;
    for _ in 0..READY_POLLS {
        let (printed, _) = terminal.run(&format!("cat {log}"), COMMAND_LIMIT)?;
        if matches(&command.output, &printed) {
            return Ok(());
        }
        let (_, alive) = terminal.run(r#"kill -0 "$__guide_background""#, COMMAND_LIMIT)?;
        if alive != 0 {
            let (_, status) = terminal.run(r#"wait "$__guide_background""#, COMMAND_LIMIT)?;
            return Err(format!(
                "it exited with status {status} before it printed what the guide shows: {}",
                mismatch(&command.output, &printed)
            ));
        }
        thread::sleep(POLL);
    }
    let (printed, _) = terminal.run(&format!("cat {log}"), COMMAND_LIMIT)?;
    Err(format!(
        "it didn't print what the guide shows within {} seconds: {}",
        (POLL * READY_POLLS).as_secs(),
        mismatch(&command.output, &printed)
    ))
}

/// Stops a background command with SIGINT, as Ctrl+C does, and expects exit status 0.
fn stop(terminal: &mut Shell, command: &Command) -> Result<(), String> {
    let (_, status) = terminal.run(
        r#"kill -INT "$__guide_background" && wait "$__guide_background""#,
        COMMAND_LIMIT,
    )?;
    if status == 0 {
        Ok(())
    } else {
        let (printed, _) = terminal.run(
            &format!("cat /tmp/guide-{}.log", command.line),
            COMMAND_LIMIT,
        )?;
        Err(format!(
            "after SIGINT, it exited with status {status}, where Ctrl+C stops it with status 0; it printed\n{}",
            indent(&printed)
        ))
    }
}
