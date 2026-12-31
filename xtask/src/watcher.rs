//! Runs a cleanup command when the task ends before its own cleanup runs, as after Ctrl+C or a
//! kill, when no destructor runs.

use std::ffi::OsStr;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, ChildStdin, Command, Stdio};

/// Runs as `sh -c WATCH sh MODE COMMAND...`. In the `later` mode, it first reads the command's
/// last argument, the target, and exits without running anything when its input ends before one
/// arrives. Then it waits for a line. When its input ends without one, because the task ended or
/// dropped the watcher, it runs the command.
const WATCH: &str = r#"mode=$1; shift
if [ "$mode" = later ]; then IFS= read -r target || exit 0; set -- "$@" "$target"; fi
read line || exec "$@""#;

/// A new `<process ID>-<random>` to end the name of something that a cleanup command removes, so
/// the command can't remove what another run made. Runs in separate containers or on separate
/// machines can share a directory or Podman's storage and have the same process ID, so the ID
/// alone isn't enough.
#[expect(
    clippy::disallowed_methods,
    reason = "a run's names must differ from every other run's"
)]
pub(crate) fn unique_suffix() -> String {
    let process = process::id();
    let random = RandomState::new().hash_one(process);
    format!("{process}-{random:016x}")
}

/// Creates the folder `<prefix>-<process ID>-<random>` in `parent`, which it creates when it's
/// missing. It fails when the name is taken rather than share the folder with another run.
pub(crate) fn unique_folder(parent: &Path, prefix: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let folder = parent.join(format!("{prefix}-{}", unique_suffix()));
    fs::create_dir(&folder)?;
    Ok(folder)
}

/// A process that runs a cleanup command unless the task releases it.
///
/// The watcher is a second chance, not the task's cleanup: the task still cleans up itself and
/// reports what fails. Where `sh` can't start, there is no watcher and the task runs as before.
///
/// A task that knows what to remove before it makes it, such as a name it chose, starts the
/// watcher with [`Watcher::start`]. A task that learns it only from the step that makes it, such
/// as the ID Podman prints, starts the watcher with [`Watcher::start_before_target`] before that
/// step and gives it the target with [`Watcher::target`] after. Until then, the watcher runs
/// nothing.
#[derive(Debug)]
pub(crate) struct Watcher {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    /// Whether the watcher has its whole command, so it runs it unless the task releases it.
    armed: bool,
}

impl Watcher {
    /// Starts a watcher that runs `cleanup`, a program and its arguments, with no output. On Unix,
    /// it runs in its own process group, so the interrupt that Ctrl+C sends to the task's group
    /// doesn't reach it.
    pub(crate) fn start(cleanup: &[&OsStr]) -> Self {
        Self::spawn("now", cleanup)
    }

    /// Starts a watcher like [`Watcher::start`] whose `cleanup` lacks its last argument, the
    /// target, which the task gives later with [`Watcher::target`]. The watcher runs nothing when
    /// the task ends before it gives one.
    pub(crate) fn start_before_target(cleanup: &[&OsStr]) -> Self {
        let mut watcher = Self::spawn("later", cleanup);
        watcher.armed = false;
        watcher
    }

    /// Gives a watcher from [`Watcher::start_before_target`] the last argument of its cleanup, a
    /// single line. From then on, the watcher runs its cleanup unless the task releases it.
    pub(crate) fn target(&mut self, target: &str) {
        if let Some(stdin) = &mut self.stdin
            && !self.armed
        {
            let _ = writeln!(stdin, "{target}");
            self.armed = true;
        }
    }

    fn spawn(mode: &str, cleanup: &[&OsStr]) -> Self {
        let mut command = Command::new("sh");
        command
            .args(["-c", WATCH, "sh", mode])
            .args(cleanup)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command.spawn().ok();
        let stdin = child.as_mut().and_then(|child| child.stdin.take());
        Self {
            child,
            stdin,
            armed: true,
        }
    }

    /// Tells the watcher that the task cleaned up itself, or that there is nothing to clean up,
    /// and waits for it to end.
    pub(crate) fn release(mut self) {
        if let Some(mut stdin) = self.stdin.take()
            && self.armed
        {
            let _ = stdin.write_all(b"done\n");
        }
    }
}

impl Drop for Watcher {
    /// Ends the watcher's input and waits for it. An unreleased watcher runs its cleanup now, so a
    /// panic or an early return cleans up too.
    fn drop(&mut self) {
        drop(self.stdin.take());
        if let Some(child) = &mut self.child {
            let _ = child.wait();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::Watcher;
    use std::ffi::OsStr;
    use std::fs;
    use std::path::PathBuf;

    /// A file the watcher's cleanup removes, itself removed when the test ends.
    struct Marker(PathBuf);

    impl Marker {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test harness chooses its scratch directory"
        )]
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("xtask-watcher-{name}-{}", std::process::id()));
            fs::write(&path, "").expect("the test setup succeeds");
            Self(path)
        }

        fn watcher(&self) -> Watcher {
            Watcher::start(&[OsStr::new("rm"), self.0.as_os_str()])
        }

        fn target(&self) -> &str {
            self.0.to_str().expect("the scratch path is UTF-8")
        }
    }

    /// Ends the task's side of `watcher` the way a kill does, with no destructor, and waits for
    /// the watcher to end.
    fn kill_task(mut watcher: Watcher) {
        let mut child = watcher.child.take().expect("the watcher started");
        drop(watcher.stdin.take());
        std::mem::forget(watcher);
        assert!(child.wait().expect("the watcher ends").success());
    }

    /// A watcher that removes the marker it is given later, as a pod's watcher removes the pod
    /// whose ID it is given.
    fn watcher_before_target() -> Watcher {
        Watcher::start_before_target(&[OsStr::new("rm")])
    }

    impl Drop for Marker {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_released_watcher_runs_nothing() {
        let marker = Marker::new("released");
        marker.watcher().release();
        assert!(marker.0.exists());
    }

    #[test]
    fn a_dropped_watcher_runs_its_cleanup() {
        let marker = Marker::new("dropped");
        drop(marker.watcher());
        assert!(!marker.0.exists());
    }

    /// A killed task runs no destructor: its end of the pipe just closes. Forgetting the
    /// watcher's handles and closing the pipe by hand is the same event.
    #[test]
    fn a_watcher_whose_task_is_gone_runs_its_cleanup() {
        let marker = Marker::new("gone");
        kill_task(marker.watcher());
        assert!(!marker.0.exists());
    }

    #[test]
    fn a_watcher_given_its_target_runs_its_cleanup_on_it_when_the_task_is_gone() {
        let marker = Marker::new("target-gone");
        let mut watcher = watcher_before_target();
        watcher.target(marker.target());
        kill_task(watcher);
        assert!(!marker.0.exists());
    }

    #[test]
    fn a_watcher_given_its_target_and_dropped_runs_its_cleanup_on_it() {
        let marker = Marker::new("target-dropped");
        let mut watcher = watcher_before_target();
        watcher.target(marker.target());
        drop(watcher);
        assert!(!marker.0.exists());
    }

    #[test]
    fn a_released_watcher_given_its_target_runs_nothing() {
        let marker = Marker::new("target-released");
        let mut watcher = watcher_before_target();
        watcher.target(marker.target());
        watcher.release();
        assert!(marker.0.exists());
    }

    /// A task can end, or find there is nothing to remove, before it learns the target. The
    /// watcher then runs nothing, so `rm` doesn't run with a missing or wrong argument.
    #[test]
    fn a_watcher_without_its_target_runs_nothing_when_the_task_is_gone_or_releases_it() {
        let marker = Marker::new("no-target");
        let watcher = Watcher::start_before_target(&[OsStr::new("rm"), marker.0.as_os_str()]);
        kill_task(watcher);
        Watcher::start_before_target(&[OsStr::new("rm"), marker.0.as_os_str()]).release();
        drop(Watcher::start_before_target(&[
            OsStr::new("rm"),
            marker.0.as_os_str(),
        ]));
        assert!(marker.0.exists());
    }
}
