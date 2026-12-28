//! Whether a process group still has a live process. The tests that stop a group check it.

use std::fs;
use std::io;
use std::process::Command;

use rustix::io::Errno;

/// Whether the process group `group` has a process that hasn't exited. A zombie, a process that
/// exited and waits for its parent to reap it, doesn't count: a container's first process may
/// never reap one, and an unreaped `timeout` leads its own group.
pub(crate) fn has_live_member(group: u32) -> Result<bool, String> {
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
