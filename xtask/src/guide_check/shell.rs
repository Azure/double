//! The Podman containers and the shells where a guide's commands run.

use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::process::{self, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use super::{COMMAND_LIMIT, HOME, REPOSITORY, indent};
use crate::run::{LABEL, Run};
use crate::workspace_root;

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
pub(super) struct Container {
    pub(super) name: String,
}

impl Container {
    /// Creates a container from `image` on `network` and leaves it running.
    pub(super) fn start(
        run: &Run,
        role: &str,
        image: &str,
        network: &str,
    ) -> Result<Self, Box<dyn Error>> {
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
    /// gets it, and the folder where `dev` keeps the repository. The image has no `useradd`, so
    /// the account entries are written directly.
    pub(super) fn add_dev(&self) -> Result<(), String> {
        podman_ok(&[
            "exec",
            "--user",
            "root",
            &self.name,
            "sh",
            "-c",
            &format!(
                "echo 'dev:x:1000:1000::{HOME}:/bin/bash' >> /etc/passwd && \
                 echo 'dev:x:1000:' >> /etc/group && \
                 cp -R /etc/skel {HOME} && mkdir {REPOSITORY} && chown -R 1000:1000 {HOME}"
            ),
        ])
        .map(drop)
    }

    /// A Bash login shell as `dev` in the repository folder, where a reader runs the guide's
    /// commands.
    pub(super) fn login(&self) -> Result<Shell, String> {
        let mut command = process::Command::new("podman");
        command
            .args([
                "exec",
                "--interactive",
                "--user",
                "dev",
                "--workdir",
                REPOSITORY,
            ])
            .args(["--env", &format!("HOME={HOME}")])
            .args([&self.name, "bash", "--login"]);
        Shell::start(command)
    }

    /// A Bash shell as the image's own user, root in the Azure CLI image.
    pub(super) fn root(&self) -> Result<Shell, String> {
        let mut command = process::Command::new("podman");
        command
            .args(["exec", "--interactive", "--workdir", "/root"])
            .args([&self.name, "bash"]);
        Shell::start(command)
    }

    /// Writes `bytes` to `path`, relative to the repository folder of `dev`, and creates the
    /// folders on the way.
    pub(super) fn write(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        let mut child = process::Command::new("podman")
            .args([
                "exec",
                "--interactive",
                "--user",
                "dev",
                "--workdir",
                REPOSITORY,
            ])
            .args([
                &self.name,
                "sh",
                "-c",
                "mkdir -p \"$(dirname \"$1\")\" && cat > \"$1\"",
                "sh",
                path,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start podman: {error}"))?;
        let mut stdin = child.stdin.take().ok_or("no standard input")?;
        stdin
            .write_all(bytes)
            .map_err(|error| format!("could not write {path}: {error}"))?;
        drop(stdin);
        let output = child
            .wait_with_output()
            .map_err(|error| format!("could not write {path}: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(format!(
                "could not write {path}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    /// Copies each file in `directory`, relative to the workspace root, to the same directory in
    /// the repository folder of `dev`, and returns their names in order.
    pub(super) fn copy(&self, directory: &str) -> Result<Vec<String>, Box<dyn Error>> {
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
            self.write(&format!("{directory}/{name}"), &fs::read(path.join(name))?)?;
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
///
/// A command that runs past its time limit, and dropping the shell, end the shell together with
/// every process it started, such as a build that a command left running. On Unix the shell leads
/// its own process group, and the whole group ends. On Windows the system's `taskkill /T` ends
/// the shell's Windows process tree. The `bash` there is usually WSL's, whose commands are Linux
/// processes that no Windows tool reaches and that outlive the launcher, so the build shell also
/// ends its own process group through `bash`. All of these use the platform's own tools, so the
/// check needs no unsafe code.
pub(super) struct Shell {
    child: process::Child,
    /// The process group that the shell leads, as its `bash` sees it, on Windows.
    group: Option<String>,
    ended: bool,
    input: ChildStdin,
    events: Receiver<Event>,
    timer: Sender<Event>,
    pending: Vec<u8>,
    count: u64,
}

impl Shell {
    /// A Bash shell in the workspace root, for `build` blocks.
    pub(super) fn build() -> Result<Self, String> {
        let mut command = process::Command::new("bash");
        command
            .args(["--noprofile", "--norc"])
            .current_dir(workspace_root())
            .env_remove("CARGO_TARGET_DIR");
        let shell = Self::start(command)?;
        #[cfg(windows)]
        let shell = shell.with_group()?;
        Ok(shell)
    }

    /// Notes the process group that the shell leads, as its `bash` sees it, when it leads one.
    #[cfg(windows)]
    fn with_group(mut self) -> Result<Self, String> {
        // The subshell keeps `set --` from changing the shell's arguments; `$$` still names the
        // shell there.
        let (printed, _) = self.exchange(
            concat!(
                r#"( stat=$(</proc/$$/stat) && set -- ${stat##*) } && [ "$3" = "$$" ] && echo "$$" ) 2>/dev/null"#,
                "\n"
            ),
            COMMAND_LIMIT,
        )?;
        let group = printed.trim();
        if !group.is_empty() && group.bytes().all(|byte| byte.is_ascii_digit()) {
            self.group = Some(group.to_owned());
        }
        Ok(self)
    }

    fn start(mut command: process::Command) -> Result<Self, String> {
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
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
            group: None,
            ended: false,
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
    pub(super) fn run(&mut self, command: &str, limit: Duration) -> Result<(String, i32), String> {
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
                    let ended = match self.end() {
                        Ok(()) => String::new(),
                        Err(error) => {
                            format!("; the processes it started may still run, because {error}")
                        }
                    };
                    return Err(format!(
                        "it didn't finish within {} seconds{ended}; it printed\n{}",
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

    /// Ends the shell and every process it started, once. Ending the tree comes before waiting
    /// for the shell, so the shell's process ID can't name a newer process yet. An error means the
    /// shell ended but the processes it started may still run.
    fn end(&mut self) -> Result<(), String> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        // The number of a group is safe to signal only while the shell that leads it runs;
        // afterwards it may name a newer group.
        let group = match self.child.try_wait() {
            Ok(None) => self.group.clone(),
            _ => None,
        };
        let tree = end_tree(&mut self.child, group.as_deref());
        drop(self.child.kill());
        drop(self.child.wait());
        tree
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
        drop(self.end());
    }
}

/// Ends the process group that the shell `child` leads. The shell's `group` is unknown on Unix,
/// where the shell's own ID names its group.
#[cfg(unix)]
fn end_tree(child: &mut process::Child, _group: Option<&str>) -> Result<(), String> {
    end_group(&child.id().to_string())
}

/// Ends the Linux process `group` that a WSL shell leads, if it's known, then the Windows process
/// tree of the shell `child` with the system's `taskkill`.
#[cfg(windows)]
fn end_tree(child: &mut process::Child, group: Option<&str>) -> Result<(), String> {
    let linux = group.map_or(Ok(()), end_group);
    // The system copy, so a `taskkill` earlier on the search path can't stand in for it.
    let taskkill = std::env::var_os("SystemRoot").map_or_else(
        || "taskkill.exe".into(),
        |root| {
            std::path::PathBuf::from(root)
                .join("System32")
                .join("taskkill.exe")
        },
    );
    let windows = finish(
        "taskkill",
        process::Command::new(taskkill).args(["/PID", &child.id().to_string(), "/T", "/F"]),
    );
    // Ending the Linux group ends the launcher too, which `taskkill` may then not find.
    let windows = match windows {
        Err(_) if matches!(child.try_wait(), Ok(Some(_))) => Ok(()),
        windows => windows,
    };
    linux.and(windows)
}

#[cfg(not(any(unix, windows)))]
fn end_tree(_: &mut process::Child, _: Option<&str>) -> Result<(), String> {
    Err("this platform has no way to end the processes a shell started".into())
}

/// Ends process `group`, a number, with Bash's own `kill`, since the check already needs Bash.
/// The number goes in the script, because WSL's `bash` launcher doesn't pass on arguments after
/// the script.
#[cfg(any(unix, windows))]
fn end_group(group: &str) -> Result<(), String> {
    finish(
        "kill",
        process::Command::new("bash").args(["-c", &format!("kill -s KILL -- -{group}")]),
    )
}

#[cfg(any(unix, windows))]
fn finish(tool: &str, command: &mut process::Command) -> Result<(), String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("`{tool}` could not start: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{tool}` exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A `build` command starts a process in the background and then runs past its time limit.
    /// By the time `run` reports the time limit, that process has ended along with the shell.
    #[test]
    fn a_command_past_its_time_limit_ends_the_processes_its_shell_started() {
        let mut shell = Shell::build().unwrap();
        let (printed, status) = shell
            .run("sleep 120 &\necho \"$!\"", COMMAND_LIMIT)
            .unwrap();
        assert_eq!(status, 0, "{printed}");
        let id = printed.trim().to_owned();
        assert!(
            !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()),
            "{printed}"
        );
        assert!(running(&id), "the background process {id} never ran");

        let error = shell.run("wait", Duration::from_secs(2)).unwrap_err();
        assert!(error.contains("didn't finish within 2 seconds"), "{error}");
        // A process that was sent the signal may take a moment to go, so it gets a few seconds.
        for _ in 0..20 {
            if !running(&id) {
                return;
            }
            thread::sleep(Duration::from_millis(250));
        }
        panic!("the background process {id} still runs after the time limit: {error}");
    }

    /// Whether process `id`, a number, runs as the build shell's `bash` sees it. On Linux,
    /// including WSL, `/proc` tells an exited process that wasn't reaped yet, a zombie, from a
    /// running one. macOS has no `/proc`, and its `ps` is setuid, which a `sandbox-exec` profile
    /// doesn't let run, so the script asks `kill -0`, which reports an exited process until the
    /// system reaps it. There the process's parent ends with the shell, and launchd reaps it. The
    /// number goes in the script, because WSL's `bash` launcher doesn't pass on arguments after
    /// the script.
    fn running(id: &str) -> bool {
        running_with(id, launch)
    }

    /// The launches of `bash` that `running` makes before it gives up on an answer. Under load,
    /// WSL's `bash` launcher can fail before the script runs: with the WSL machine's load at 10 to
    /// 14, 1 in 60 `bash -c` launches waited 32.4 seconds, printed `Bash/Service/WSAETIMEDOUT` on
    /// standard output, and exited with status 1.
    const LAUNCHES: u32 = 3;

    /// Whether process `id` runs, as the `bash` that `launch` starts sees it. A launch that fails
    /// without an answer is tried again, up to `LAUNCHES` launches in all, and each retry is
    /// reported on standard error. A "yes" or "no" is final.
    fn running_with(id: &str, mut launch: impl FnMut(&str) -> (bool, String)) -> bool {
        let script = format!(
            r#"if [[ -d /proc/self ]]; then read -r stat < /proc/{id}/stat && [[ "${{stat##*) }}" != Z* ]]; else kill -0 {id}; fi && echo yes || echo no"#
        );
        let mut launches = 1;
        loop {
            let (success, answer) = launch(&script);
            match (success, answer.trim()) {
                (true, "yes") => return true,
                (true, "no") => return false,
                (false, printed) if printed != "yes" && printed != "no" && launches < LAUNCHES => {
                    let _ = writeln!(
                        std::io::stderr(),
                        "bash couldn't tell whether {id} runs, launch {launches} of {LAUNCHES}; \
                         launching it again: {answer}"
                    );
                    thread::sleep(Duration::from_millis(500));
                    launches += 1;
                }
                _ => panic!("bash couldn't tell whether {id} runs: {answer}"),
            }
        }
    }

    /// Runs `script` with `bash -c`, and returns whether it exited with status 0 and what it
    /// printed on standard output.
    fn launch(script: &str) -> (bool, String) {
        let output = process::Command::new("bash")
            .args(["-c", script])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    /// What WSL's `bash` launcher prints when it times out before the script runs: UTF-16 text on
    /// standard output, read the way `launch` reads it, with exit status 1.
    fn timed_out() -> String {
        let text = "A connection attempt failed because the connected party did not properly \
                    respond after a period of time, or established connection failed because \
                    connected host has failed to respond. \r\nError code: \
                    Bash/Service/WSAETIMEDOUT\r\n";
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// A launch that times out prints no answer, so `running` launches `bash` again and takes
    /// that answer.
    #[test]
    fn a_launch_that_times_out_is_tried_again() {
        let mut launches = 0;
        let runs = running_with("7", |_| {
            launches += 1;
            if launches == 1 {
                (false, timed_out())
            } else {
                (true, "yes\n".to_owned())
            }
        });
        assert!(runs);
        assert_eq!(launches, 2);
    }

    /// Three launches without an answer still fail the test, with the last launch's error.
    #[test]
    #[should_panic(expected = "bash couldn't tell whether 7 runs: launch 3 failed")]
    fn three_launches_without_an_answer_fail_with_the_last_error() {
        let mut launches = 0;
        running_with("7", |_| {
            launches += 1;
            (false, format!("launch {launches} failed"))
        });
    }
}
