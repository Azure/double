//! Runs the commands of a guide, such as the [getting-started guide](../../docs/getting-started.md),
//! the way a reader runs them, and checks that each command prints what the guide shows.
//!
//! A fenced block whose info string has the word `runnable` after its language holds commands.
//! Each line that starts with `$ ` is a command, and a command line that ends with `\` continues
//! on the next line. The lines up to the next command are the output that the guide shows, and a
//! `...` line among them stands for any number of lines. One more word chooses where the commands
//! run:
//!
//! - No word: on the *machine*, a container of the pinned Azure Linux 4 core image with no
//!   network, as the `dev` account in one Bash login shell. Variables and the working directory
//!   carry over from one command to the next, as in a terminal.
//! - `build`: on this computer, in the workspace root, in one Bash shell, without
//!   `CARGO_TARGET_DIR`, so Cargo writes to `target` as it does for a reader.
//! - `azure-cli`: in a container of the pinned Azure CLI image that shares the machine's loopback
//!   network, so `127.0.0.1` reaches the same listeners.
//! - `background`: on the machine, for one command that keeps running, such as
//!   `azure-double start`. The check waits until the command has printed the output that the
//!   guide shows, then runs the next blocks, as a reader does in a second terminal. Before the
//!   next `background` block, and after the last block, it sends SIGINT, as Ctrl+C does, and
//!   expects exit status 0.
//!
//! `copy=<directory>` on a `build` block copies each file in that directory, relative to the
//! workspace root, into the machine's home directory after the block's commands run. A block with
//! `file=<name>` in its info string, and no `runnable`, is written to that file in the machine's
//! home directory.
//!
//! The check doesn't act on a block with only a language. Any other word in a block's info string
//! must be one of the words above, and a block with words after its language must have `runnable`
//! or `file=`, so a misspelled word stops the check instead of skipping a block.
//!
//! A command must exit with status 0, unless the next command is `echo "exit $?"`, whose output
//! shows the status. The check stops at the first command that fails, since later steps build on
//! earlier ones.

use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::process::{self, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use crate::run::{LABEL, Run};
use crate::workspace_root;

const USAGE: &str = "Usage: cargo xtask guide-check [<guide>]";
/// The guide the task checks when no path is given, relative to the workspace root.
const GUIDE: &str = "docs/getting-started.md";
/// Azure Linux 4 core, tag `4-2026120601`, the image `.github/workflows/ci.yml` pins.
const MACHINE_IMAGE: &str = "mcr.microsoft.com/azurelinux/core:4-2026120601@sha256:a240a9f782f535099cbf4d60d0e5876914c225d17d5953928cd0b32e826644d5";
/// Azure CLI 2.94.1, the release that the CLI guide cites for `az cloud register`.
const AZURE_CLI_IMAGE: &str = "mcr.microsoft.com/azure-cli:2.94.1@sha256:32a819682322c5479caff119b47bf5d74ee2c745f779220b719046560c37903a";
const HOME: &str = "/home/dev";
/// A build compiles the release, so it may take minutes.
const BUILD_LIMIT: Duration = Duration::from_mins(30);
const COMMAND_LIMIT: Duration = Duration::from_secs(60);
/// A background command must print its output within `READY_POLLS` polls, `POLL` apart.
const READY_POLLS: u32 = 150;
const POLL: Duration = Duration::from_millis(200);
/// The command whose output shows the exit status of the command before it.
const STATUS_ECHO: &str = r#"echo "exit $?""#;

/// Where the commands of a block run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Build,
    Machine,
    AzureCli,
}

/// One command and the output the guide shows for it.
#[derive(Debug, PartialEq, Eq)]
struct Command {
    /// The guide line that holds the command's `$ `.
    line: usize,
    text: String,
    output: Vec<String>,
}

impl Command {
    fn title(&self) -> &str {
        self.text.lines().next().unwrap_or_default()
    }
}

/// One fenced block that the check acts on.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Commands {
        place: Place,
        commands: Vec<Command>,
        copy: Option<String>,
    },
    Background(Command),
    File {
        line: usize,
        name: String,
        contents: String,
    },
}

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
            Step::Commands {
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

/// Reads the steps from the guide's fenced blocks, in order.
fn parse(guide: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut lines = guide
        .lines()
        .enumerate()
        .map(|(index, text)| (index + 1, text));
    while let Some((line, text)) = lines.next() {
        let Some(info) = text.strip_prefix("```") else {
            continue;
        };
        let mut body = Vec::new();
        let mut closed = false;
        for (_, inner) in lines.by_ref() {
            if inner.starts_with("```") {
                closed = true;
                break;
            }
            body.push(inner);
        }
        if !closed {
            return Err(format!("{line}: the block has no closing fence"));
        }
        if let Some(step) = step(line, info, &body)? {
            steps.push(step);
        }
    }
    Ok(steps)
}

/// Reads one block. Returns `None` for a block with only a language, which the check doesn't act
/// on.
fn step(line: usize, info: &str, body: &[&str]) -> Result<Option<Step>, String> {
    let mut place = Place::Machine;
    let (mut runnable, mut background) = (false, false);
    let (mut copy, mut file) = (None, None);
    let mut unknown = None;
    // The first word is the language, such as `console`.
    for word in info.split_whitespace().skip(1) {
        match word {
            "runnable" => runnable = true,
            "build" => place = Place::Build,
            "azure-cli" => place = Place::AzureCli,
            "background" => background = true,
            _ => {
                if let Some(directory) = word.strip_prefix("copy=") {
                    copy = Some(directory);
                } else if let Some(name) = word.strip_prefix("file=") {
                    file = Some(name);
                } else {
                    unknown = unknown.or(Some(word));
                }
            }
        }
    }
    if let Some(name) = file {
        if runnable || background || copy.is_some() || place != Place::Machine || unknown.is_some()
        {
            return Err(format!("{line}: a file= block takes no other words"));
        }
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(format!(
                "{line}: file={name} is not a file name in the home directory"
            ));
        }
        let contents = body
            .iter()
            .fold(String::new(), |contents, text| contents + text + "\n");
        return Ok(Some(Step::File {
            line,
            name: name.to_owned(),
            contents,
        }));
    }
    if !runnable {
        // A word after the language means the author meant the check to act on the block, so a
        // misspelled `runnable` or `file=` must not skip it.
        return match info.split_whitespace().nth(1) {
            Some(word) => Err(format!(
                "{line}: the block has `{word}` but not `runnable` or `file=`"
            )),
            None => Ok(None),
        };
    }
    if let Some(word) = unknown {
        return Err(format!("{line}: unknown word `{word}` in a runnable block"));
    }
    let commands = commands(line, body)?;
    if background {
        if place != Place::Machine || copy.is_some() {
            return Err(format!(
                "{line}: a background block runs on the machine and copies nothing"
            ));
        }
        let [command] = <[Command; 1]>::try_from(commands).map_err(|commands: Vec<Command>| {
            format!(
                "{line}: a background block holds one command, not {}",
                commands.len()
            )
        })?;
        if command.output.is_empty() {
            return Err(format!(
                "{line}: a background block shows the output that tells the reader the command is ready"
            ));
        }
        return Ok(Some(Step::Background(command)));
    }
    if copy.is_some() && place != Place::Build {
        return Err(format!("{line}: copy= works only in a build block"));
    }
    Ok(Some(Step::Commands {
        place,
        commands,
        copy: copy.map(str::to_owned),
    }))
}

/// Splits a runnable block into its commands and their output.
fn commands(block: usize, body: &[&str]) -> Result<Vec<Command>, String> {
    let mut commands: Vec<Command> = Vec::new();
    let mut continued = false;
    for (offset, text) in body.iter().enumerate() {
        let line = block + 1 + offset;
        match (continued, commands.last_mut(), text.strip_prefix("$ ")) {
            (true, Some(command), _) => {
                command.text.push('\n');
                command.text.push_str(text);
                continued = text.ends_with('\\');
            }
            (_, _, Some(command)) => {
                continued = command.ends_with('\\');
                commands.push(Command {
                    line,
                    text: command.to_owned(),
                    output: Vec::new(),
                });
            }
            (_, Some(command), None) => command.output.push((*text).to_owned()),
            (_, None, None) => {
                return Err(format!(
                    "{line}: a runnable block starts with a command, a line that starts with `$ `"
                ));
            }
        }
    }
    if continued {
        let line = block + body.len();
        return Err(format!(
            "{line}: the command ends with `\\` on the block's last line"
        ));
    }
    if commands.is_empty() {
        return Err(format!("{block}: the runnable block holds no command"));
    }
    Ok(commands)
}

/// Whether `printed` matches the lines the guide shows, where a `...` line stands for any number
/// of lines.
fn matches(shown: &[String], printed: &str) -> bool {
    let printed: Vec<&str> = printed.lines().collect();
    let mut parts = shown.split(|line| line == "...");
    let first = parts.next().unwrap_or_default();
    let rest: Vec<&[String]> = parts.collect();
    let Some((last, middle)) = rest.split_last() else {
        return same(first, &printed);
    };
    let Some(end) = printed.len().checked_sub(last.len()) else {
        return false;
    };
    if end < first.len() || !same(first, &printed[..first.len()]) || !same(last, &printed[end..]) {
        return false;
    }
    let mut at = first.len();
    for part in middle {
        let found = (at..=end).find(|&start| {
            start + part.len() <= end && same(part, &printed[start..start + part.len()])
        });
        match found {
            Some(start) => at = start + part.len(),
            None => return false,
        }
    }
    true
}

fn same(shown: &[String], printed: &[&str]) -> bool {
    shown.len() == printed.len() && shown.iter().zip(printed).all(|(left, right)| left == right)
}

/// Whether the guide shows the exit status of `commands[index]`: the next command echoes it.
fn status_shown(commands: &[Command], index: usize) -> bool {
    commands
        .get(index + 1)
        .is_some_and(|next| next.text == STATUS_ECHO)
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
            Step::Commands {
                place,
                commands,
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
                for (index, command) in commands.iter().enumerate() {
                    check(shell, commands, index, limit)
                        .map_err(|error| failed(guide, command, &error))?;
                    writeln!(out, "ok {guide}:{} $ {}", command.line, command.title())?;
                }
                if let Some(directory) = copy {
                    let names = machine.copy(directory)?;
                    writeln!(out, "ok copy {directory}: {}", names.join(" "))?;
                }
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

/// Runs `commands[index]` and compares its status and output with the guide.
fn check(
    shell: &mut Shell,
    commands: &[Command],
    index: usize,
    limit: Duration,
) -> Result<(), String> {
    let command = &commands[index];
    let (printed, status) = shell.run(&command.text, limit)?;
    if status != 0 && !status_shown(commands, index) {
        return Err(format!(
            "it exited with status {status}, and the guide doesn't show that status; it printed\n{}",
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

fn podman(args: &[&str]) -> Result<process::Output, String> {
    process::Command::new("podman")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not start podman: {error}"))
}

fn podman_ok(args: &[&str]) -> Result<process::Output, String> {
    let output = podman(args)?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(format!(
            "podman {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// A container that the run created.
struct Container {
    name: String,
}

impl Container {
    /// Creates a container from `image` on `network` and leaves it running.
    fn start(run: &Run, role: &str, image: &str, network: &str) -> Result<Self, Box<dyn Error>> {
        // The image is pulled by digest only when it's missing. A run never removes it.
        if !podman(&["image", "exists", image])?.status.success() {
            podman_ok(&["pull", image])?;
        }
        let name = run.reserve_container(role)?;
        let label = format!("{LABEL}={}", run.id);
        podman_ok(&[
            "run",
            "--detach",
            "--pull=never",
            "--name",
            &name,
            "--label",
            &label,
            "--network",
            network,
            image,
            "sleep",
            "infinity",
        ])?;
        Ok(Self { name })
    }

    /// Adds the `dev` account, with a home directory copied from `/etc/skel`, as a new account
    /// gets it. The image has no `useradd`, so the account entries are written directly.
    fn add_dev(&self) -> Result<(), String> {
        podman_ok(&[
            "exec",
            "--user",
            "root",
            &self.name,
            "sh",
            "-c",
            "echo 'dev:x:1000:1000::/home/dev:/bin/bash' >> /etc/passwd && \
             echo 'dev:x:1000:' >> /etc/group && \
             cp -R /etc/skel /home/dev && chown -R 1000:1000 /home/dev",
        ])
        .map(drop)
    }

    /// A Bash login shell as `dev` in its home directory, as a terminal on the machine opens.
    fn login(&self) -> Result<Shell, String> {
        let mut command = process::Command::new("podman");
        command
            .args(["exec", "--interactive", "--user", "dev", "--workdir", HOME])
            .args(["--env", &format!("HOME={HOME}")])
            .args([&self.name, "bash", "--login"]);
        Shell::start(command)
    }

    /// A Bash shell as the image's own user, root in the Azure CLI image.
    fn root(&self) -> Result<Shell, String> {
        let mut command = process::Command::new("podman");
        command
            .args(["exec", "--interactive", "--workdir", "/root"])
            .args([&self.name, "bash"]);
        Shell::start(command)
    }

    /// Writes `bytes` to `name` in the home directory of `dev`.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let mut child = process::Command::new("podman")
            .args(["exec", "--interactive", "--user", "dev", "--workdir", HOME])
            .args([&self.name, "sh", "-c", "cat > \"$1\"", "sh", name])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start podman: {error}"))?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin
            .write_all(bytes)
            .map_err(|error| format!("could not write {name}: {error}"))?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .map_err(|error| format!("could not write {name}: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "could not write {name}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    /// Copies each file in `directory`, relative to the workspace root, to the home directory of
    /// `dev`, and returns their names in order.
    fn copy(&self, directory: &str) -> Result<Vec<String>, Box<dyn Error>> {
        let path = workspace_root().join(directory);
        let mut names = Vec::new();
        for entry in fs::read_dir(&path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?
        {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                names.push(
                    entry
                        .file_name()
                        .into_string()
                        .map_err(|name| format!("{} is not UTF-8", name.display()))?,
                );
            }
        }
        names.sort();
        for name in &names {
            self.write(name, &fs::read(path.join(name))?)?;
        }
        Ok(names)
    }
}

enum Event {
    Output(Vec<u8>),
    Closed,
    Expired(u64),
}

/// One shell that runs commands in order, like a terminal. Each command's standard output and
/// standard error arrive together, and its exit status follows a marker that the shell prints.
struct Shell {
    child: process::Child,
    input: ChildStdin,
    events: Receiver<Event>,
    timer: Sender<Event>,
    pending: Vec<u8>,
    count: u64,
}

impl Shell {
    /// A Bash shell in the workspace root, for `build` blocks.
    fn build() -> Result<Self, String> {
        let mut command = process::Command::new("bash");
        command
            .args(["--noprofile", "--norc"])
            .current_dir(workspace_root())
            .env_remove("CARGO_TARGET_DIR");
        Self::start(command)
    }

    fn start(mut command: process::Command) -> Result<Self, String> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("could not start a shell: {error}"))?;
        let input = child
            .stdin
            .take()
            .ok_or("the shell has no standard input")?;
        let mut output = child
            .stdout
            .take()
            .ok_or("the shell has no standard output")?;
        let (sender, events) = mpsc::channel();
        let reader = sender.clone();
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                match output.read(&mut buffer) {
                    Ok(0) | Err(_) => {
                        drop(reader.send(Event::Closed));
                        break;
                    }
                    Ok(read) => {
                        if reader.send(Event::Output(buffer[..read].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        let mut shell = Self {
            child,
            input,
            events,
            timer: sender,
            pending: Vec::new(),
            count: 0,
        };
        // Standard error joins standard output for the rest of the session, as in a terminal.
        shell.exchange("exec 2>&1\n", COMMAND_LIMIT)?;
        Ok(shell)
    }

    /// Runs one command with standard input from `/dev/null`, and returns what it printed and its
    /// exit status. The next command sees that status in `$?`.
    fn run(&mut self, command: &str, limit: Duration) -> Result<(String, i32), String> {
        self.exchange(&format!("{{ {command}\n}} </dev/null\n"), limit)
    }

    fn exchange(&mut self, script: &str, limit: Duration) -> Result<(String, i32), String> {
        self.count += 1;
        let count = self.count;
        let script = format!(
            "{script}__guide_status=$?; printf '\\n\\036%d:%d\\n' {count} \"$__guide_status\"; (exit \"$__guide_status\")\n"
        );
        self.input
            .write_all(script.as_bytes())
            .and_then(|()| self.input.flush())
            .map_err(|error| format!("could not send the command to the shell: {error}"))?;
        let timer = self.timer.clone();
        thread::spawn(move || {
            thread::sleep(limit);
            drop(timer.send(Event::Expired(count)));
        });
        loop {
            if let Some(result) = take_result(&mut self.pending, count) {
                return Ok(result);
            }
            match self.events.recv() {
                Ok(Event::Output(bytes)) => self.pending.extend_from_slice(&bytes),
                Ok(Event::Expired(expired)) if expired == count => {
                    return Err(format!(
                        "it didn't finish within {} seconds; it printed\n{}",
                        limit.as_secs(),
                        indent(&String::from_utf8_lossy(&self.pending))
                    ));
                }
                Ok(Event::Expired(_)) => (),
                Ok(Event::Closed) | Err(_) => {
                    return Err(format!(
                        "the shell exited; it printed\n{}",
                        indent(&String::from_utf8_lossy(&self.pending))
                    ));
                }
            }
        }
    }
}

/// Takes the output and status of exchange `count` from `pending` once its marker,
/// `\n\x1e<count>:<status>\n`, has arrived. The newline before the marker belongs to the marker.
/// Only this exchange's marker ends the output, so output that holds the marker byte stays output.
fn take_result(pending: &mut Vec<u8>, count: u64) -> Option<(String, i32)> {
    let marker = format!("\n\x1e{count}:").into_bytes();
    let at = pending
        .windows(marker.len())
        .position(|window| window == marker.as_slice())?;
    let start = at + marker.len();
    let end = start + pending[start..].iter().position(|&byte| byte == b'\n')?;
    let status = std::str::from_utf8(&pending[start..end])
        .ok()?
        .parse()
        .ok()?;
    let output = String::from_utf8_lossy(&pending[..at]).into_owned();
    pending.drain(..=end);
    Some((output, status))
}

impl Drop for Shell {
    fn drop(&mut self) {
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn runnable_blocks_become_steps_in_order_and_other_blocks_are_skipped() {
        let guide = "\
# Guide

```console runnable build copy=target/package
$ cargo xtask package
...
```

```shell
not run
```

```json file=seed.json
{\"a\": 1}
```

```console runnable background
$ azure-double start
Ready.
```

```console runnable
$ azure-double tenant list
ID
$ echo \"exit $?\"
exit 0
```

```console runnable azure-cli
$ az cloud set --name AzureDouble
```
";
        assert_eq!(
            parse(guide).unwrap(),
            vec![
                Step::Commands {
                    place: Place::Build,
                    commands: vec![Command {
                        line: 4,
                        text: "cargo xtask package".into(),
                        output: lines("..."),
                    }],
                    copy: Some("target/package".into()),
                },
                Step::File {
                    line: 12,
                    name: "seed.json".into(),
                    contents: "{\"a\": 1}\n".into(),
                },
                Step::Background(Command {
                    line: 17,
                    text: "azure-double start".into(),
                    output: lines("Ready."),
                }),
                Step::Commands {
                    place: Place::Machine,
                    commands: vec![
                        Command {
                            line: 22,
                            text: "azure-double tenant list".into(),
                            output: lines("ID"),
                        },
                        Command {
                            line: 24,
                            text: STATUS_ECHO.into(),
                            output: lines("exit 0"),
                        },
                    ],
                    copy: None,
                },
                Step::Commands {
                    place: Place::AzureCli,
                    commands: vec![Command {
                        line: 29,
                        text: "az cloud set --name AzureDouble".into(),
                        output: Vec::new(),
                    }],
                    copy: None,
                },
            ]
        );
    }

    #[test]
    fn the_getting_started_guide_parses_and_the_check_acts_on_every_block() {
        let guide = fs::read_to_string(workspace_root().join(GUIDE)).unwrap();
        let steps = parse(&guide).unwrap();
        let fences = guide.lines().filter(|line| line.starts_with("```")).count();
        assert_eq!(steps.len() * 2, fences);
    }

    #[test]
    fn a_line_that_ends_with_a_backslash_continues_the_command() {
        let guide =
            "```console runnable\n$ curl -sS \\\n  -X POST http://127.0.0.1:7400/\n404\n```\n";
        let steps = parse(guide).unwrap();
        let Step::Commands { commands, .. } = &steps[0] else {
            panic!("{steps:?}");
        };
        assert_eq!(
            commands,
            &vec![Command {
                line: 2,
                text: "curl -sS \\\n  -X POST http://127.0.0.1:7400/".into(),
                output: lines("404"),
            }]
        );
    }

    #[test]
    fn a_malformed_block_is_refused_with_its_line() {
        for (guide, error) in [
            (
                "text\n```console runnable\nexit 0\n```\n",
                "3: a runnable block starts with a command, a line that starts with `$ `",
            ),
            (
                "```console runnable\n```\n",
                "1: the runnable block holds no command",
            ),
            (
                "```console runnable backgroud\n$ true\n```\n",
                "1: unknown word `backgroud` in a runnable block",
            ),
            (
                "```console runnable\n$ true\n",
                "1: the block has no closing fence",
            ),
            (
                "```console runnable background\n$ azure-double start\n```\n",
                "1: a background block shows the output that tells the reader the command is ready",
            ),
            (
                "```console runnable background\n$ a\nA\n$ b\nB\n```\n",
                "1: a background block holds one command, not 2",
            ),
            (
                "```console runnable copy=target\n$ true\n```\n",
                "1: copy= works only in a build block",
            ),
            (
                "```json file=../seed.json\n{}\n```\n",
                "1: file=../seed.json is not a file name in the home directory",
            ),
            (
                "```json runnable file=seed.json\n{}\n```\n",
                "1: a file= block takes no other words",
            ),
            (
                "```console runnable\n$ true\n$ curl -sS \\\n```\n",
                "3: the command ends with `\\` on the block's last line",
            ),
            (
                "```console runable\n$ true\n```\n",
                "1: the block has `runable` but not `runnable` or `file=`",
            ),
            (
                "```json fiel=seed.json\n{}\n```\n",
                "1: the block has `fiel=seed.json` but not `runnable` or `file=`",
            ),
            (
                "```console background\n$ azure-double start\nReady.\n```\n",
                "1: the block has `background` but not `runnable` or `file=`",
            ),
        ] {
            assert_eq!(parse(guide), Err(error.to_owned()), "{guide}");
        }
    }

    #[test]
    fn output_matches_line_for_line_and_dots_stand_for_any_lines() {
        let printed = "one\ntwo\nthree\nfour\n";
        for (shown, expected) in [
            ("one\ntwo\nthree\nfour", true),
            ("one\ntwo\nthree", false),
            ("one\ntwo\nthree\nfour\nfive", false),
            ("one\nTwo\nthree\nfour", false),
            ("...", true),
            ("...\nfour", true),
            ("one\n...", true),
            ("one\n...\nfour", true),
            ("one\n...\nthree\n...\nfour", true),
            ("one\n...\nthree\nfour\n...", true),
            ("...\ntwo\n...", true),
            ("...\nthree\ntwo\n...", false),
            ("one\n...\none", false),
            ("one\n...\nfive", false),
        ] {
            assert_eq!(
                matches(&lines(shown), printed),
                expected,
                "{shown:?} against {printed:?}"
            );
        }
        assert!(matches(&[], ""));
        assert!(!matches(&[], "unexpected\n"));
        assert!(!matches(&lines("expected"), ""));
    }

    #[test]
    fn a_command_s_output_ends_only_at_the_marker_of_its_own_exchange() {
        let mut pending = b"one\n\x1eloose\n\x1e7:0\nlast\n\x1e3:1\nnext".to_vec();
        assert_eq!(take_result(&mut pending, 2), None);
        assert_eq!(
            take_result(&mut pending, 3),
            Some(("one\n\x1eloose\n\x1e7:0\nlast".to_owned(), 1))
        );
        assert_eq!(pending, b"next");
        let mut partial = b"out\n\x1e4:".to_vec();
        assert_eq!(take_result(&mut partial, 4), None);
        partial.extend_from_slice(b"0\n");
        assert_eq!(take_result(&mut partial, 4), Some(("out".to_owned(), 0)));
    }

    #[test]
    fn a_command_may_fail_only_where_the_guide_shows_its_status() {
        let commands = [
            Command {
                line: 1,
                text: "false".into(),
                output: Vec::new(),
            },
            Command {
                line: 2,
                text: STATUS_ECHO.into(),
                output: lines("exit 1"),
            },
            Command {
                line: 3,
                text: "false".into(),
                output: Vec::new(),
            },
        ];
        assert!(status_shown(&commands, 0));
        assert!(!status_shown(&commands, 1));
        assert!(!status_shown(&commands, 2));
    }
}
