//! The permission to listen on ports below 1024, which a listener on port 443 needs. Linux keeps
//! those ports for privileged programs, from `net.ipv4.ip_unprivileged_port_start` (1024 unless an
//! administrator changes it) down, and gives one program file the permission as the file
//! capability `cap_net_bind_service`, which `setcap` writes and `getcap` reads. See
//! capabilities(7) and setcap(8). `hosts apply` gives it to this executable alone, rather than
//! opening the ports to every program and user, and `hosts remove` takes it away.
//!
//! Windows lets a program that isn't elevated listen on port 443 of 127.0.0.1, so there the
//! command leaves programs as they are. So does every system other than Linux, which this project
//! hasn't tested.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Whether this system keeps ports below 1024 for programs with a permission.
pub(super) const NEEDED: bool = cfg!(target_os = "linux");

/// The file capability `apply` gives, as `getcap` prints it: `cap_net_bind_service` in the
/// program's permitted and effective sets, so the program holds it as soon as it starts.
pub(super) const CAPABILITY: &str = "cap_net_bind_service=ep";

/// The directories the command looks in for `getcap` and `setcap`. It doesn't search `PATH`,
/// because it runs as root, and `sudo` may keep a `PATH` that a user can write to.
const DIRECTORIES: [&str; 4] = ["/usr/sbin", "/usr/bin", "/sbin", "/bin"];

/// `CAP_SETFCAP`, the capability that lets a process set file capabilities, which root holds.
const SET_FILE_CAPABILITIES: u32 = 31;

/// `CAP_DAC_OVERRIDE`, the capability that lets a process write a file whatever its permission
/// bits say, which root holds.
pub(super) const OVERRIDE_FILE_PERMISSIONS: u32 = 1;

/// The first port every program may listen on, from `net.ipv4.ip_unprivileged_port_start`: 1024
/// unless an administrator or a container engine changes it, as some engines do to 0 in their
/// containers. When the kernel doesn't report it, the command assumes 1024.
pub(super) fn reserved_below() -> u32 {
    fs::read_to_string("/proc/sys/net/ipv4/ip_unprivileged_port_start")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(1024)
}

/// Why the program's permission couldn't be read or changed.
pub(super) enum Failure {
    /// `getcap` or `setcap` isn't installed.
    Missing(&'static str),
    /// This process may not change file capabilities.
    Denied,
    /// `getcap` or `setcap` ran and failed, with what it printed.
    Failed(&'static str, String),
}

/// The program file the permission goes to: this executable. On Linux its path is read from
/// `/proc/self/exe`, which resolves symbolic links, so a link such as `~/.local/bin/azure-double`
/// leads to the file itself.
pub(super) fn program() -> Result<PathBuf, Failure> {
    env::current_exe().map_err(|error| Failure::Failed("current_exe", error.to_string()))
}

/// The program's file capabilities, as `getcap` prints them, or an empty string when it has none.
pub(super) fn read(program: &Path) -> Result<String, Failure> {
    let output = run("getcap", &[], program)?;
    Ok(parse(&output.stdout, program))
}

/// Gives the program the permission.
pub(super) fn grant(program: &Path) -> Result<(), Failure> {
    change(&["cap_net_bind_service=+ep"], program)
}

/// Takes every file capability away from the program. `remove` calls it only when the program
/// holds just [`CAPABILITY`], so it takes away only what `apply` gave.
pub(super) fn revoke(program: &Path) -> Result<(), Failure> {
    change(&["-r"], program)
}

fn change(args: &[&str], program: &Path) -> Result<(), Failure> {
    // When the capability set can't be read, the command tries anyway and lets `setcap` say why
    // it failed.
    if holds(SET_FILE_CAPABILITIES) == Some(false) {
        return Err(Failure::Denied);
    }
    run("setcap", args, program).map(drop)
}

/// Runs `getcap` or `setcap` with `args` and then `program`, and returns its output when it
/// succeeds.
fn run(tool: &'static str, args: &[&str], program: &Path) -> Result<Output, Failure> {
    let path = DIRECTORIES
        .iter()
        .map(|directory| Path::new(directory).join(tool))
        .find(|path| path.is_file())
        .ok_or(Failure::Missing(tool))?;
    let output = Command::new(path)
        .args(args)
        .arg(program)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| Failure::Failed(tool, error.to_string()))?;
    if output.status.success() {
        Ok(output)
    } else {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let said = if said.is_empty() {
            output.status.to_string()
        } else {
            said
        };
        Err(Failure::Failed(tool, said))
    }
}

/// Whether this process holds the capability numbered `capability` in its effective set, read
/// from the `CapEff` line of `/proc/self/status`, or `None` when that line can't be read, as on a
/// system other than Linux. See `proc_pid_status(5)`.
pub(super) fn holds(capability: u32) -> Option<bool> {
    let effective = fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|line| line.strip_prefix("CapEff:"))
                .and_then(|set| u64::from_str_radix(set.trim(), 16).ok())
        })?;
    Some(effective & (1 << capability) != 0)
}

/// The capabilities in `getcap`'s output for `program`. libcap prints `<file> <capabilities>`,
/// such as `cap_net_bind_service=ep`; older releases print `<file> = cap_net_bind_service+ep`,
/// which means the same and reads back as [`CAPABILITY`].
fn parse(stdout: &[u8], program: &Path) -> String {
    let text = String::from_utf8_lossy(stdout);
    let text = text.trim();
    let shown = program.to_string_lossy();
    let rest = text.strip_prefix(&*shown).unwrap_or(text).trim_start();
    let rest = rest.strip_prefix("= ").unwrap_or(rest);
    if rest == "cap_net_bind_service+ep" {
        CAPABILITY.to_owned()
    } else {
        rest.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn getcap_output_from_each_libcap_release_reads_the_same() {
        let program = Path::new("/usr/local/bin/azure-double");
        let read = |stdout: &str| parse(stdout.as_bytes(), program);
        assert_eq!(read(""), "");
        assert_eq!(
            read("/usr/local/bin/azure-double cap_net_bind_service=ep\n"),
            CAPABILITY
        );
        assert_eq!(
            read("/usr/local/bin/azure-double = cap_net_bind_service+ep\n"),
            CAPABILITY
        );
        assert_eq!(
            read("/usr/local/bin/azure-double cap_net_bind_service,cap_net_raw=ep\n"),
            "cap_net_bind_service,cap_net_raw=ep"
        );
        assert_eq!(
            read("/usr/local/bin/azure-double cap_net_bind_service=ep [rootid=1000]\n"),
            "cap_net_bind_service=ep [rootid=1000]",
            "a capability set in another user namespace isn't the one apply gives"
        );
    }
}
