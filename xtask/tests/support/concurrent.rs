//! What the concurrent engine-host check reads from each side's log, manifest, and engine
//! inspections, and the host files it compares before and after. The `ci_concurrent` test
//! drives the check; `concurrent_check` tests these parts without an engine.

use std::collections::{BTreeSet, HashMap};
use std::env;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

/// The label that names the run owning an engine resource.
pub(crate) const LABEL: &str = "org.azure.double.run";

/// The step lines each side prints: it runs exactly `fmt`, then `doc`.
pub(crate) const STEPS: [&str; 4] = [
    "Runs 2 of 12 steps.",
    "==> fmt",
    "==> doc",
    "all 2 steps passed",
];

/// The ID on the first `Run ID: ` line of a side's log.
pub(crate) fn run_id(log: &str) -> Option<&str> {
    log.lines().find_map(|line| line.strip_prefix("Run ID: "))
}

/// The log's `Run inspection:` lines. A run inspects its provision and acceptance containers,
/// and each line has the run's label just before the network mode.
pub(crate) fn inspections<'a>(log: &'a str, owner: &str) -> Result<Vec<&'a str>, String> {
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| {
            let mut fields = line.split_whitespace();
            fields.next() == Some("Run") && fields.next() == Some("inspection:")
        })
        .collect();
    for line in &lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields[fields.len() - 2] != owner {
            return Err(format!("the inspection isn't labeled with {owner}: {line}"));
        }
    }
    if lines.len() != 2 {
        return Err(format!(
            "expected 2 inspections, found {}: {lines:?}",
            lines.len()
        ));
    }
    Ok(lines)
}

/// The log's step lines: the step count, each step's name, and the summary.
pub(crate) fn steps(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| {
            if let Some(rest) = line.strip_prefix("Runs ") {
                let (count, _) = rest.split_once(" of ")?;
                return digits(count).then_some(line);
            }
            if let Some(rest) = line.strip_prefix("==> ") {
                let (name, _) = rest.split_once(": ")?;
                let named = !name.is_empty()
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'-');
                return named.then(|| &line[..4 + name.len()]);
            }
            let count = line.strip_prefix("all ")?.strip_suffix(" steps passed")?;
            digits(count).then_some(line)
        })
        .collect()
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// The IDs of the runs in a worktree: each directory under `target/hermetic` that holds a
/// `manifest` directory. A worktree that never started a run has none.
pub(crate) fn runs(worktree: &Path) -> io::Result<Vec<String>> {
    let dir = worktree.join("target/hermetic");
    let entries = match fs::read_dir(&dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut runs = Vec::new();
    for entry in entries {
        let entry = entry?;
        // Only a confirmed absence rules a run out. Any other error is returned, so a run that
        // can't be read isn't taken for no run.
        match fs::symlink_metadata(entry.path().join("manifest")) {
            Ok(metadata) if metadata.is_dir() => {
                runs.push(entry.file_name().to_string_lossy().into_owned());
            }
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) => {}
            Err(error) => return Err(error),
        }
    }
    runs.sort();
    Ok(runs)
}

/// What the test does with one side's worktree when it ends.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Cleanup {
    /// Remove the worktree: no run in it needs cleaning up.
    Remove,
    /// Clean up this run from the worktree, then remove the worktree.
    Run(String),
    /// Keep the worktree, which holds the run's manifest, for this reason.
    Keep(String),
}

/// What to do with a side's worktree. After a passing test, the side's own `cargo xtask ci`
/// cleaned up its run, and the test checked that nothing remains. After a failure, the test
/// cleans up the worktree's run only when it knows which run that is: the only run in the
/// worktree, which the log's run ID, if any, must name. A run's directory and manifest exist
/// before it creates any engine resource, so a worktree with no run has nothing to clean up,
/// whether or not the side started. The test keeps the worktree when its runs can't be listed,
/// when it holds several, or when the log names a run it doesn't hold.
pub(crate) fn cleanup(failed: bool, log: Option<&str>, runs: io::Result<Vec<String>>) -> Cleanup {
    if !failed {
        return Cleanup::Remove;
    }
    let runs = match runs {
        Ok(runs) => runs,
        Err(error) => return Cleanup::Keep(format!("could not list its runs: {error}")),
    };
    match (log.and_then(run_id), runs.as_slice()) {
        (None, []) => Cleanup::Remove,
        (None, [id]) => Cleanup::Run(id.clone()),
        (Some(id), []) => Cleanup::Keep(format!(
            "its log names run {id}, which has no manifest; find out where that run went \
             before removing the worktree"
        )),
        (Some(id), [run]) if run == id => Cleanup::Run(id.to_owned()),
        (logged, _) => Cleanup::Keep(format!(
            "its log names {}, and it holds {}",
            logged.unwrap_or("no run"),
            if runs.is_empty() {
                "no run".to_owned()
            } else {
                runs.join(", ")
            }
        )),
    }
}

/// `program` under `timeout`: it gets `TERM` after `limit`, and `KILL` if it still runs `grace`
/// later, so waiting for it always ends. `timeout` runs `program` in a new process group whose
/// ID is `timeout`'s process ID, and it sends both signals to the whole group.
pub(crate) fn limited(limit: &str, grace: &str, program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new("timeout");
    command.args(["--kill-after", grace, limit]).arg(program);
    command
}

/// The names, host ports, and container names that one run's manifest records.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Recorded {
    pub(crate) names: BTreeSet<String>,
    pub(crate) ports: BTreeSet<String>,
    pub(crate) containers: BTreeSet<String>,
}

/// What `manifest` records, once it is the manifest of `run` on `runtime`.
pub(crate) fn recorded(manifest: &Value, run: &str, runtime: &str) -> Result<Recorded, String> {
    if manifest["run"] != run || manifest["runtime"] != runtime {
        return Err(format!(
            "the manifest isn't run {run} on {runtime}: {manifest}"
        ));
    }
    let resources = manifest["resources"]
        .as_array()
        .ok_or_else(|| format!("the manifest has no resources: {manifest}"))?;
    let mut recorded = Recorded::default();
    for resource in resources {
        let name = text(&resource["name"]);
        if let Some(host) = resource["port"].get("host") {
            recorded.ports.insert(text(host));
        }
        if resource["kind"] == "container" {
            recorded.containers.insert(name.clone());
        }
        recorded.names.insert(name);
    }
    Ok(recorded)
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// How long the observer's own engine, Git, and cleanup commands may run before `timeout` sends
/// `TERM`, and how long after that before it sends `KILL`.
pub(crate) const COMMAND_LIMIT: (&str, &str) = ("10m", "30s");

/// Whether `child` has exited, without reaping it. Until it is reaped, its process ID, which
/// for a `limited` command is also its group's ID, can't name another process.
pub(crate) fn exited(child: &Child) -> Result<bool, String> {
    leader_exit(
        child,
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
    )
}

/// Waits for `child` to exit, without reaping it, as `options` say.
fn leader_exit(child: &Child, options: WaitIdOptions) -> Result<bool, String> {
    loop {
        match waitid(WaitId::Pid(Pid::from_child(child)), options) {
            Ok(status) => return Ok(status.is_some()),
            Err(Errno::INTR) => {}
            Err(error) => {
                return Err(format!(
                    "could not wait for process {}: {error}",
                    child.id()
                ));
            }
        }
    }
}

/// Stops `child`, a `limited` command's `timeout` process, with its whole process group. It
/// waits for `timeout` to exit, kills what remains of its group, and reaps `timeout` only once
/// the group is empty, so the group's ID can't name another process before then. Returns
/// whether `timeout` exited with success, or why the group couldn't be emptied. Then `timeout`
/// stays unreaped.
pub(crate) fn stop(child: &mut Child) -> Result<bool, String> {
    leader_exit(child, WaitIdOptions::EXITED | WaitIdOptions::NOWAIT)?;
    stop_group(child.id())?;
    let status = child
        .wait()
        .map_err(|error| format!("could not reap process {}: {error}", child.id()))?;
    Ok(status.success())
}

/// Kills what remains of the process group `group`, such as a descendant that ignored `TERM`
/// after `timeout` saw its own child exit, and waits up to 10 seconds for the group to empty.
/// Returns whether a live process was left to kill, or why the group could not be emptied.
pub(crate) fn stop_group(group: u32) -> Result<bool, String> {
    let live = has_live_member(group)?;
    let pid = i32::try_from(group)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| format!("{group} is not a process group ID"))?;
    // The group can empty between the check and the kill, so only a group that stays occupied
    // is an error.
    let killed = if live {
        kill_process_group(pid, Signal::KILL)
    } else {
        Ok(())
    };
    // A delivered signal doesn't mean the processes have exited.
    for _ in 0..100 {
        if !has_live_member(group)? {
            return Ok(live);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "process group {group} still has processes 10 seconds after KILL ({killed:?})"
    ))
}

/// Whether the process group `group` has a process that hasn't exited. A zombie, a process that
/// exited and waits for its parent to reap it, doesn't count: a container's first process may
/// never reap one, and an unreaped `timeout` leads its own group.
fn has_live_member(group: u32) -> Result<bool, String> {
    if !cfg!(target_os = "linux") {
        return listed_live_member(group);
    }
    let entries =
        fs::read_dir("/proc").map_err(|error| format!("could not list /proc: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("could not list /proc: {error}"))?;
        if !entry
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            continue;
        }
        // A process can exit between the listing and the read. Any other failure leaves the
        // group's state unknown. The command name may not be UTF-8, so the line is read as bytes.
        let path = entry.path().join("stat");
        let stat = match fs::read(&path) {
            Ok(stat) => stat,
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    || error.raw_os_error() == Some(Errno::SRCH.raw_os_error()) =>
            {
                continue;
            }
            Err(error) => return Err(format!("could not read {}: {error}", path.display())),
        };
        if live_in_group(&String::from_utf8_lossy(&stat), group) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `ps` lists a process in group `group` that isn't a zombie, where there is no
/// `/proc`.
fn listed_live_member(group: u32) -> Result<bool, String> {
    let out = Command::new("ps")
        .args(["-A", "-o", "pgid=,stat="])
        .output()
        .map_err(|error| format!("could not start ps: {error}"))?;
    if !out.status.success() {
        return Err(format!(
            "ps failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        let mut fields = line.split_whitespace();
        let pgid = fields.next().and_then(|pgid| pgid.parse::<u32>().ok());
        pgid == Some(group) && fields.next().is_some_and(|stat| !stat.starts_with('Z'))
    }))
}

/// Whether `stat`, a Linux `/proc/<pid>/stat` line, describes a process in group `group` that
/// isn't a zombie. The command name in parentheses may hold spaces and parentheses, so the
/// fields are read after the last `)`: state, parent, group.
pub(crate) fn live_in_group(stat: &str, group: u32) -> bool {
    let Some((_, fields)) = stat.rsplit_once(')') else {
        return false;
    };
    let mut fields = fields.split_whitespace();
    let state = fields.next();
    let pgrp = fields.nth(1).and_then(|pgrp| pgrp.parse::<u32>().ok());
    pgrp == Some(group) && state.is_some_and(|state| state != "Z" && state != "X")
}

/// Whether Git in the checkout at `root` lists `dir` as one of its worktrees.
fn registered(root: &Path, dir: &Path) -> Result<bool, String> {
    let (limit, grace) = COMMAND_LIMIT;
    let out = limited(limit, grace, "git")
        .args(["worktree", "list", "--porcelain", "-z"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not start git worktree list: {error}"))?;
    if !out.status.success() {
        return Err(format!(
            "git worktree list: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let dir = fs::canonicalize(dir)
        .map_err(|error| format!("could not resolve {}: {error}", dir.display()))?;
    Ok(out
        .stdout
        .split(|byte| *byte == 0)
        .filter_map(|field| field.strip_prefix(b"worktree "))
        .any(|listed| {
            fs::canonicalize(OsStr::from_bytes(listed)).is_ok_and(|listed| listed == dir)
        }))
}

/// Removes a side's worktree `dir` from the checkout at `root`. Git removes a worktree it
/// lists. A directory it doesn't list, which an interrupted `git worktree add` can leave, is
/// deleted. Returns why the directory stays.
pub(crate) fn remove_worktree(root: &Path, dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("could not read {}: {error}", dir.display())),
    }
    if !registered(root, dir)? {
        return fs::remove_dir_all(dir).map_err(|error| {
            format!(
                "could not delete unregistered directory {}: {error}",
                dir.display()
            )
        });
    }
    let (limit, grace) = COMMAND_LIMIT;
    let out = limited(limit, grace, "git")
        .args(["worktree", "remove", "--force"])
        .arg(dir)
        .current_dir(root)
        .output()
        .map_err(|error| format!("could not start git worktree remove: {error}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git worktree remove: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// What becomes of a stopped side's worktree `dir` in the checkout at `root`. After a failure,
/// `clean_up` cleans up the run that [`cleanup`] picks. Then the worktree goes, unless a retry
/// needs it. Returns why it stays, and then the worktree and its manifests stay whole.
pub(crate) fn settle(
    root: &Path,
    dir: &Path,
    failed: bool,
    log: Option<&str>,
    clean_up: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    match cleanup(failed, log, runs(dir)) {
        Cleanup::Remove => {}
        Cleanup::Run(id) => {
            clean_up(&id).map_err(|error| format!("could not clean up run {id}: {error}"))?;
        }
        Cleanup::Keep(reason) => return Err(reason),
    }
    remove_worktree(root, dir)
}

/// One side's acceptance container as the test expects to find it: the name in the side's
/// ready record, its run's ID, and the containers its manifest records.
#[derive(Debug)]
pub(crate) struct Expected {
    pub(crate) name: String,
    pub(crate) owner: String,
    pub(crate) containers: BTreeSet<String>,
}

/// The containers' state when `podman container inspect` of both sides' acceptance containers,
/// in the sides' order, shows each side's own container running. One inspection reads the two
/// containers one after the other, so [`same_runs`] on a second inspection proves the overlap. Each
/// container has the name and owner its side expects and is in its side's manifest, the two
/// sides' runs differ, and neither container has a network or a mount.
pub(crate) fn overlap(inspected: &Value, sides: &[Expected; 2]) -> Option<Value> {
    let containers = inspected.as_array()?;
    let state: Vec<Value> = containers
        .iter()
        .map(|container| {
            json!({
                "id": container["Id"],
                "name": container["Name"],
                "running": container["State"]["Running"],
                "started": container["State"]["StartedAt"],
                "owner": container["Config"]["Labels"][LABEL],
                "network": container["HostConfig"]["NetworkMode"],
                "mounts": mounts(container.get("Mounts")),
            })
        })
        .collect();
    if state.len() != 2 || sides[0].owner == sides[1].owner {
        return None;
    }
    let matched = state.iter().zip(sides).all(|(container, side)| {
        let filled = |field: &str| {
            container[field]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        };
        filled("id")
            && filled("started")
            && container["name"] == side.name.as_str()
            && container["owner"] == side.owner.as_str()
            && side.containers.contains(&side.name)
            && container["running"] == true
            && container["network"] == "none"
            && container["mounts"] == 0
    });
    (matched && state[0]["id"] != state[1]["id"]).then_some(Value::Array(state))
}

/// Whether two overlaps, the second observed after the first, show the same two container runs.
/// Each inspection reads the first side's container before the second's. When the first side's
/// container runs from the first inspection through the second without restarting, it ran when
/// the first inspection saw the second side's container running, so the two runs overlapped.
pub(crate) fn same_runs(first: &Value, second: &Value) -> bool {
    let runs = |overlap: &Value| {
        overlap.as_array().map(|containers| {
            containers
                .iter()
                .map(|container| (container["id"].clone(), container["started"].clone()))
                .collect::<Vec<_>>()
        })
    };
    runs(first).is_some() && runs(first) == runs(second)
}

/// How many mounts `podman container inspect` lists: Podman shows none as `null` or `[]`.
/// A missing key or any other value isn't a list of mounts, and counts as `null`, which no
/// check accepts.
fn mounts(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Null) => json!(0),
        Some(Value::Array(list)) => json!(list.len()),
        _ => Value::Null,
    }
}

/// A sentinel's kind, ID, creation time, and owner from `podman <kind> inspect`, when it has an
/// ID, a creation time, and the observer's label.
pub(crate) fn sentinel(kind: &str, inspected: &Value, owner: &str) -> Option<Value> {
    let first = &inspected[0];
    let id = [&first["Id"], &first["id"], &first["Name"]]
        .into_iter()
        .find(|value| !value.is_null())?;
    let created = [&first["Created"], &first["CreatedAt"], &first["created"]]
        .into_iter()
        .find(|value| !value.is_null())?;
    let labels = [
        &first["Config"]["Labels"],
        &first["Labels"],
        &first["labels"],
    ]
    .into_iter()
    .find(|value| !value.is_null())?;
    let filled = |value: &Value| value.as_str().is_some_and(|text| !text.is_empty());
    (filled(id) && filled(created) && labels[LABEL] == owner)
        .then(|| json!({ "kind": kind, "id": id, "created": created, "owner": owner }))
}

/// A digest of the file or directory tree at `path`: each entry's relative path, permissions,
/// type, and a regular file's contents, a link's target, a hard link's first path, or a
/// device's number, each field prefixed with its length.
/// A missing path is `absent`.
pub(crate) fn digest(path: &Path) -> io::Result<String> {
    if let Err(error) = fs::symlink_metadata(path) {
        return if error.kind() == io::ErrorKind::NotFound {
            Ok("absent".to_owned())
        } else {
            Err(error)
        };
    }
    let mut hasher = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hasher.update(bytes.len().to_le_bytes());
        hasher.update(bytes);
    };
    let mut linked = HashMap::<(u64, u64), PathBuf>::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let full = if relative.as_os_str().is_empty() {
            path.to_owned()
        } else {
            path.join(&relative)
        };
        let metadata = fs::symlink_metadata(&full)?;
        let kind = metadata.file_type();
        field(relative.as_os_str().as_encoded_bytes());
        field(&(metadata.permissions().mode() & 0o7777).to_le_bytes());
        if kind.is_dir() {
            field(b"directory");
            let mut names = fs::read_dir(&full)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            names.sort();
            pending.extend(names.into_iter().rev().map(|name| relative.join(name)));
        } else if kind.is_symlink() {
            field(b"link");
            field(fs::read_link(&full)?.as_os_str().as_encoded_bytes());
        } else if kind.is_file() && metadata.nlink() > 1 {
            // The first path seen for a file with several names stands for the others.
            if let Some(first) = linked.get(&(metadata.dev(), metadata.ino())) {
                field(b"hard link");
                field(first.as_os_str().as_encoded_bytes());
            } else {
                field(b"file");
                field(&fs::read(&full)?);
                linked.insert((metadata.dev(), metadata.ino()), relative.clone());
            }
        } else if kind.is_file() {
            field(b"file");
            field(&fs::read(&full)?);
        } else {
            // A device, pipe, or socket is recorded without opening it, which could block.
            let special: &[u8] = if kind.is_fifo() {
                b"pipe"
            } else if kind.is_socket() {
                b"socket"
            } else if kind.is_block_device() {
                b"block device"
            } else {
                b"character device"
            };
            field(special);
            field(&metadata.rdev().to_le_bytes());
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        }))
}

/// Compiles the engine stand-in from `support/concurrent_engine.rs` into `dir` as `podman`.
pub(crate) fn compile_engine(dir: &Path) -> Result<PathBuf, String> {
    let cargo = PathBuf::from(env!("CARGO"));
    let rustc = cargo.with_file_name(format!("rustc{}", env::consts::EXE_SUFFIX));
    let rustc = if rustc.is_file() {
        rustc
    } else {
        PathBuf::from("rustc")
    };
    let engine = dir.join(format!("podman{}", env::consts::EXE_SUFFIX));
    let out = Command::new(rustc)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/concurrent_engine.rs"))
        .args(["--edition=2024", "-o"])
        .arg(&engine)
        .output()
        .map_err(|error| format!("could not start rustc: {error}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    Ok(engine)
}
