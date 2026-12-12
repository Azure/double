//! The `azure-double hosts` command group. It points the public host names Azure Double serves,
//! such as `graph.microsoft.com`, at this machine's listeners by keeping one block of entries in
//! the system's hosts file, so a released client with its built-in host names reaches Azure Double
//! instead of Azure. On Linux it also gives the executable the permission to listen on ports below
//! 1024, so that Azure Double can serve those names on port 443, where released clients send them.
//!
//! The command, not the server, makes these changes. They need the root user or an administrator,
//! and the server answers requests from any local program, so it never runs with that privilege. A
//! person, or the Linux installer with the person's consent, runs `apply` with the privilege once
//! before the first start, and again after the names change, such as after a vault is created or
//! deleted. The command reads the names from the running instance's `host name list` operation.
//! Before the first start on Linux, when no instance answers, it uses the names released clients
//! have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph, and keeps
//! the entries the block holds.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};

use azure_double_provider::{MANAGEMENT_PREFIX, usage_error};
use serde_json::{Value, json};

use super::management::DEFAULT_PORTAL;
use super::management::client::{self, Portal, Request};
use super::management::show;
use crate::names;

use block::{Conflict, Entry, Refusal};

mod block;
mod ports;

const HELP: &str = "\
Usage: azure-double hosts <command> [options]

Points public host names, such as graph.microsoft.com, at this machine's Azure Double listeners,
so that released clients, which have those names built in, reach Azure Double instead of Azure.
It keeps one block of entries in the system's hosts file, the file the system reads before it
asks a DNS server, between the lines '# BEGIN azure-double hosts' and '# END azure-double hosts'.
It leaves every other line as it is. On Linux, it also gives this program the permission to
listen on ports below 1024, such as 443, where released clients send those names.

Commands:
  show    Show the entries the running Azure Double needs and how the block would change.
          Changes nothing.
  apply   Show the change, ask, then write it. Run it once before the first start, which on Linux
          writes the built-in names and gives the port permission, and again after the names
          change, such as after a vault is created or deleted. On Linux, run it again after
          installing a new azure-double, which has no permission until apply gives it. Needs the
          root user, or an administrator on Windows.
  remove  Show the entries in the block, then take the block out, which leaves the file as it
          was before apply. On Linux, also take the port permission away. Needs the same
          privilege as apply. Doesn't call Azure Double.

Options:
  --portal <url>       The running Azure Double's portal address, for show and apply.
                       Default: http://127.0.0.1:7400/
  --hosts-file <path>  The hosts file. Default: %SystemRoot%\\System32\\drivers\\etc\\hosts on
                       Windows, and /etc/hosts elsewhere.
  --yes                For apply, make the change without asking first.
  --output json        Print the change as JSON, for scripts and agents. With apply, needs
                       --yes, because a script can't answer the question.
  --help               Show this help.

When no Azure Double answers at the portal address, as before the first start, show and apply on
Linux use the host names that released clients have built in for Azure Resource Manager, the
sign-in authority, and Microsoft Graph (management.azure.com, login.microsoftonline.com, and
graph.microsoft.com), keep the entries the block has, and plan the port permission for port 443.
The installer offers to run apply this way. Elsewhere, they say to start Azure Double.

apply writes the names that the program answering at the portal address lists, so it shows them
and asks before it writes. Check that each name is one you expect Azure Double to serve.

Exit status: 0 when the command made, or found, the change it shows; 1 when it can't read the
names from an Azure Double that answers, can't read the port permission before the first start,
can't make the change, or wasn't told to make it, including when apply writes the hosts file but
can't give the port permission; and 2 when the command line is wrong. With --output json,
'answered' says whether an Azure Double answered.
";

const HELP_COMMAND: &str = "azure-double hosts --help";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Show,
    Apply,
    Remove,
}

impl Command {
    fn parse(name: &OsStr) -> Option<Self> {
        Some(match name.to_str()? {
            "show" => Self::Show,
            "apply" => Self::Apply,
            "remove" => Self::Remove,
            _ => return None,
        })
    }
}

/// A command line that names a command.
struct Invocation {
    command: Command,
    portal: Portal,
    file: PathBuf,
    json: bool,
    /// `apply` makes the change without asking first.
    yes: bool,
}

/// What a command does to the file and to the program's port permission.
struct Plan {
    file: PathBuf,
    /// Whether an instance answered at the portal address, or `None` for `remove`, which asks
    /// none.
    answered: Option<bool>,
    /// The entries the block holds after the command.
    entries: Vec<Entry>,
    added: Vec<Entry>,
    removed: Vec<Entry>,
    conflicts: Vec<Conflict>,
    /// On Linux, the program's permission to listen on ports below 1024, when `getcap` can read
    /// it.
    permission: Option<Permission>,
}

/// A program's file capabilities, as `getcap` prints them, before and after the command. An empty
/// string means none.
struct Permission {
    program: PathBuf,
    before: String,
    after: String,
}

impl Permission {
    fn changes(&self) -> bool {
        self.before != self.after
    }

    /// Whether the program has capabilities that `apply` didn't give it, which the command leaves
    /// as they are.
    fn foreign(&self) -> bool {
        !self.before.is_empty() && self.before != ports::CAPABILITY
    }

    /// Makes the change: gives the permission to a program that had no file capabilities, or
    /// takes it away.
    fn change(&self) -> Result<(), ports::Failure> {
        if self.after.is_empty() {
            ports::revoke(&self.program)
        } else {
            ports::grant(&self.program)
        }
    }
}

/// The names the running instance lists, as hosts file entries.
struct Listed {
    entries: Vec<Entry>,
    /// The lowest port of the listeners that answer at the names, or `None` when there are no
    /// names.
    lowest_port: Option<u16>,
}

/// Why `fetch` returned no names.
enum Unlisted {
    /// Nothing accepted the connection, so no instance runs at the portal address.
    Unanswered(client::Failure),
    /// The command printed the error, and exits with this code.
    Reported(ExitCode),
}

/// Why the file wasn't written.
enum Unwritten {
    /// The user can't open the file for writing.
    Denied(io::Error),
    /// The file couldn't be opened, read, or written for another reason.
    Failed(io::Error),
    /// The file changed after the command read it.
    Changed,
    /// The file read back differs from what the command wrote.
    Reset,
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> io::Result<ExitCode> {
    let args: Vec<OsString> = args.collect();
    match parse(&args)? {
        Ok(Some(invocation)) => execute(&invocation, &args),
        Ok(None) => {
            io::stdout().lock().write_all(HELP.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Err(code) => Ok(code),
    }
}

/// Reads the command line: `Ok(None)` for help, or the exit code of a usage error.
fn parse(args: &[OsString]) -> io::Result<Result<Option<Invocation>, ExitCode>> {
    let refuse =
        |problem: &str, argument: &OsStr| usage_error(problem, argument, HELP_COMMAND).map(Err);
    let mut command = None;
    let mut portal = None;
    let mut file = None;
    let mut json = false;
    let mut yes = false;
    let mut seen: Vec<&OsString> = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--help" {
            return Ok(Ok(None));
        }
        if !arg.to_string_lossy().starts_with("--") {
            match Command::parse(arg) {
                Some(parsed) if command.is_none() => command = Some(parsed),
                Some(_) => return refuse("Unexpected argument", arg),
                None => return refuse("Unknown hosts command or option", arg),
            }
            continue;
        }
        if arg == "--yes" {
            if yes {
                return refuse("Repeated option", arg);
            }
            yes = true;
            continue;
        }
        if arg != "--portal" && arg != "--hosts-file" && arg != "--output" {
            return refuse("Unknown hosts command or option", arg);
        }
        if seen.contains(&arg) {
            return refuse("Repeated option", arg);
        }
        seen.push(arg);
        let Some(value) = args.next() else {
            return refuse("Missing a value for", arg);
        };
        if arg == "--hosts-file" {
            file = Some(PathBuf::from(value));
        } else if arg == "--portal" {
            let parsed = value.to_str().and_then(Portal::parse);
            let Some(parsed) = parsed else {
                return refuse(
                    "--portal must be a loopback http:// address, such as http://127.0.0.1:7400/, not",
                    value,
                );
            };
            portal = Some(parsed);
        } else if value == "json" {
            json = true;
        } else {
            return refuse("Unsupported output format", value);
        }
    }
    let Some(command) = command else {
        return Ok(Ok(None));
    };
    if command == Command::Remove && portal.is_some() {
        return refuse(
            "remove reads only the hosts file and calls no Azure Double, so it takes no",
            OsStr::new("--portal"),
        );
    }
    if command != Command::Apply && yes {
        return refuse(
            "Only apply asks before it changes anything, so only apply takes",
            OsStr::new("--yes"),
        );
    }
    if command == Command::Apply && json && !yes {
        return refuse(
            "apply with --output json can't ask before it writes, so it needs",
            OsStr::new("--yes"),
        );
    }
    let portal = portal.or_else(|| Portal::parse(DEFAULT_PORTAL));
    Ok(Ok(Some(Invocation {
        command,
        portal: portal.expect("the default portal address is a loopback address"),
        file: file.unwrap_or_else(system_hosts_file),
        json,
        yes,
    })))
}

/// The system's hosts file.
fn system_hosts_file() -> PathBuf {
    if cfg!(windows) {
        let root = env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        Path::new(&root).join(r"System32\drivers\etc\hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

fn execute(invocation: &Invocation, args: &[OsString]) -> io::Result<ExitCode> {
    let json = invocation.json;
    let command = invocation.command;
    let path = &invocation.file;
    let Prepared {
        mut plan,
        current,
        next,
    } = match prepare(invocation, args)? {
        Ok(prepared) => prepared,
        Err(code) => return Ok(code),
    };
    let file_changes = next != current;
    let changes = file_changes || plan.permission.as_ref().is_some_and(Permission::changes);
    if !json {
        if plan.answered == Some(false) {
            say(&format!(
                "No Azure Double answered at {}, so the command uses the host names that released clients have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph, and keeps the entries the block has. After Azure Double creates or deletes a vault, run 'azure-double hosts apply' again while it runs.",
                invocation.portal.url
            ))?;
        }
        show_plan(&plan, command)?;
    }
    if command == Command::Show || !changes {
        if json {
            print_json(&plan, false)?;
        } else {
            say(&unchanged(&plan, command, changes))?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    // The names came from whatever answers at the portal address, which on Windows any program
    // may listen on, so a person checks them before a privileged command writes them.
    if command == Command::Apply && !invocation.yes && declined()? {
        return Ok(ExitCode::FAILURE);
    }
    // The program's permission comes first, so that a hosts file it can't write afterwards
    // reports the permission it changed already. When `apply` can't give it while an instance
    // runs, the command still writes the hosts file: its names serve the running instance, and
    // the permission only the instance's next start. Before the first start, nothing can listen
    // on the names' port without the permission, so the command then changes nothing.
    let running = plan.answered == Some(true);
    let mut ungranted = None;
    if let Some(permission) = plan.permission.as_mut().filter(|held| held.changes())
        && let Err(failure) = permission.change()
    {
        let program = permission.program.clone();
        // A failed change leaves the permission as it was.
        permission.after.clone_from(&permission.before);
        if command == Command::Apply && file_changes && running {
            ungranted = Some((program, failure));
        } else {
            if json {
                print_json(&plan, false)?;
            }
            return permission_error(&program, failure, args, false, json);
        }
    }
    let made = plan.permission.as_ref().filter(|held| held.changes());
    if file_changes && let Err(unwritten) = write(path, &current, &next) {
        if json {
            print_json(&plan, made.is_some())?;
        }
        let done = made.map(already);
        return unwritten_error(path, unwritten, args, done.as_deref(), json);
    }
    if json {
        print_json(&plan, true)?;
    } else {
        say(&written(&plan, command, file_changes))?;
    }
    if let Some((program, failure)) = ungranted {
        return permission_error(&program, failure, args, true, json);
    }
    Ok(ExitCode::SUCCESS)
}

/// What the command plans, with the hosts file as it is and as the command would write it.
struct Prepared {
    plan: Plan,
    current: Vec<u8>,
    next: Vec<u8>,
}

/// Reads the names, from the running instance or, before the first start on Linux, the built-in
/// ones, then the hosts file and the port permission, and plans the change. `Err` holds the exit
/// status of a failure it has reported.
fn prepare(invocation: &Invocation, args: &[OsString]) -> io::Result<Result<Prepared, ExitCode>> {
    let json = invocation.json;
    let command = invocation.command;
    // `None` stands for the built-in names, which need the block's entries first.
    let (listed, answered) = if command == Command::Remove {
        (
            Some(Listed {
                entries: Vec::new(),
                lowest_port: None,
            }),
            None,
        )
    } else {
        match fetch(&invocation.portal, json)? {
            Ok(listed) => (Some(listed), Some(true)),
            Err(Unlisted::Unanswered(_)) if ports::NEEDED => (None, Some(false)),
            Err(Unlisted::Unanswered(failure)) => {
                return show::unanswered(&invocation.portal, failure, json).map(Err);
            }
            Err(Unlisted::Reported(code)) => return Ok(Err(code)),
        }
    };
    let path = &invocation.file;
    let current = match read_hosts(path, json)? {
        Ok(current) => current,
        Err(code) => return Ok(Err(code)),
    };
    let had = match block::entries(&current) {
        Ok(had) => had,
        Err(refusal) => return refused_file(path, refusal, json).map(Err),
    };
    let Listed {
        entries: wanted,
        lowest_port,
    } = listed.unwrap_or_else(|| built_in(&had));
    let next = match if command == Command::Remove {
        block::remove(&current)
    } else {
        block::apply(&current, &wanted)
    } {
        Ok(next) => next,
        Err(refusal) => return refused_file(path, refusal, json).map(Err),
    };
    let permission = match held_permission(command, lowest_port) {
        Ok(permission) => permission,
        // Before the first start, the port permission is half the change, and a start on port
        // 443 fails without it, so the command doesn't go on without reading it.
        Err((program, failure)) if answered == Some(false) => {
            return permission_error(&program, failure, args, false, json).map(Err);
        }
        Err(_) => None,
    };
    let plan = Plan {
        file: path.clone(),
        answered,
        added: wanted
            .iter()
            .filter(|entry| !had.contains(entry))
            .cloned()
            .collect(),
        removed: had
            .iter()
            .filter(|entry| !wanted.contains(entry))
            .cloned()
            .collect(),
        conflicts: block::conflicts(&current, &wanted),
        entries: wanted,
        permission,
    };
    Ok(Ok(Prepared {
        plan,
        current,
        next,
    }))
}

/// On Linux, the program's port permission as it is, and after the command, as
/// [`permission_after`] decides, or `None` elsewhere. When `getcap` can't read it, returns the
/// program and the failure: a system without `getcap` has no permission `apply` gave, so once an
/// instance answers the command leaves the permission out.
fn held_permission(
    command: Command,
    lowest_port: Option<u16>,
) -> Result<Option<Permission>, (PathBuf, ports::Failure)> {
    if !ports::NEEDED {
        return Ok(None);
    }
    let program = ports::program().map_err(|failure| {
        let program = env::current_exe().unwrap_or_else(|_| PathBuf::from("azure-double"));
        (program, failure)
    })?;
    let before = match ports::read(&program) {
        Ok(before) => before,
        Err(failure) => return Err((program, failure)),
    };
    let after = permission_after(command, &before, lowest_port, ports::reserved_below());
    Ok(Some(Permission {
        program,
        before,
        after,
    }))
}

/// Before the first start on Linux, when no instance answers to list its names: each entry the
/// block holds, in its order, because the command can't tell whether one is stale, such as a
/// vault's, and then each of [`names::BUILT_IN`] the block lacks, at 127.0.0.1, where
/// `azure-double start` listens by default, on port 443, where released clients send them.
fn built_in(had: &[Entry]) -> Listed {
    let mut entries = had.to_vec();
    for name in names::BUILT_IN {
        if !had.iter().any(|entry| entry.name == name) {
            entries.push(Entry {
                address: "127.0.0.1".to_owned(),
                name: name.to_owned(),
            });
        }
    }
    Listed {
        entries,
        lowest_port: Some(443),
    }
}

/// The program's file capabilities after the command, from those it has `before`. `apply` gives
/// the permission when the program file has none, as after an upgrade replaces it, and Linux
/// keeps the `lowest_port` of the listed names for privileged programs: the port is below
/// `reserved_below`, the first port every program may listen on. The running instance listens
/// already, but its next start needs the permission. `show` plans the same. `remove` takes away
/// only the permission `apply` gave.
fn permission_after(
    command: Command,
    before: &str,
    lowest_port: Option<u16>,
    reserved_below: u32,
) -> String {
    let reserved = lowest_port.is_some_and(|port| u32::from(port) < reserved_below);
    match command {
        Command::Remove if before == ports::CAPABILITY => String::new(),
        Command::Show | Command::Apply if reserved && before.is_empty() => {
            ports::CAPABILITY.to_owned()
        }
        _ => before.to_owned(),
    }
}

/// Prints why the program's port permission couldn't be read or changed. `wrote` says whether the
/// command changed the hosts file all the same.
fn permission_error(
    program: &Path,
    failure: ports::Failure,
    args: &[OsString],
    wrote: bool,
    json: bool,
) -> io::Result<ExitCode> {
    let (code, message) = permission_message(program, failure, &elevated(args), wrote, is_root());
    show::error(code, &message, json)
}

/// Whether this process runs as the root user, for whom `sudo` adds nothing.
fn is_root() -> bool {
    #[cfg(unix)]
    {
        rustix::process::geteuid().is_root()
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// The error code and message for a port permission that couldn't be read or changed. `rerun`
/// is the command line that runs the command again as root. `wrote` says whether the command
/// changed the hosts file all the same. `root` says whether this process runs as the root user.
fn permission_message(
    program: &Path,
    failure: ports::Failure,
    rerun: &str,
    wrote: bool,
    root: bool,
) -> (&'static str, String) {
    let program = program.display();
    let file = if wrote {
        " The hosts file changed as shown."
    } else {
        ""
    };
    match failure {
        ports::Failure::Denied => {
            let outcome = if wrote {
                "so the program is as it was."
            } else {
                "so nothing changed."
            };
            let message = if root {
                // capabilities(7): setting file capabilities needs CAP_SETFCAP, and a root
                // process can run without it, as in a container that drops it.
                format!(
                    "Changing the permission of {program} to listen on ports below 1024 needs the CAP_SETFCAP capability, which this root process doesn't hold, {outcome}{file} Container engines and service managers can drop it. Run the command where root holds it, for example in a container started with --cap-add SETFCAP, or on the host."
                )
            } else {
                format!(
                    "Changing the permission of {program} to listen on ports below 1024 needs the root user, {outcome}{file} Run: {rerun}"
                )
            };
            ("AccessDenied", message)
        }
        ports::Failure::Missing(tool) => (
            "CapabilityToolMissing",
            format!(
                "Azure Double reads and changes the permission to listen on ports below 1024 with getcap and setcap, and {tool} isn't in /usr/sbin, /usr/bin, /sbin, or /bin.{file} Install it, from the libcap package on Azure Linux and Fedora or libcap2-bin on Debian and Ubuntu, then run the command again."
            ),
        ),
        ports::Failure::Failed(tool, said) => (
            "PermissionUnchanged",
            format!(
                "{tool} couldn't read or change the permission of {program} to listen on ports below 1024 ({said}), so it is as it was.{file} Check that the file system that holds the program supports extended attributes, then run the command again."
            ),
        ),
    }
}

/// What `start` says to do when Linux refuses it a port below 1024, where `option` is the start
/// option that chose the port.
pub(super) fn low_port_advice(option: &str) -> String {
    let program = ports::program().ok();
    let held = program
        .as_deref()
        .and_then(|program| ports::read(program).ok());
    match (program, held) {
        (Some(program), Some(held)) if held == ports::CAPABILITY => format!(
            "{} has the permission to listen on ports below 1024, but Linux ignored it, as it does when the file system that holds the program is mounted with nosuid, or when the process may not gain privileges, such as in a container started with no-new-privileges. Install Azure Double on another file system, or choose another port with {option}.",
            program.display()
        ),
        _ => format!(
            "On Linux, a program needs a permission to listen on a port below 1024. Give Azure Double that permission once with: {} Or choose another port with {option}.",
            elevated(&[OsString::from("apply")])
        ),
    }
}

/// Reads the names from the running instance and checks that each entry has a loopback address,
/// a DNS host name, and a port from 1 to 65535, which is all an Azure Double entry needs. A
/// program that answers at the portal address with anything else could otherwise point a
/// Microsoft sign-in name elsewhere, or add lines of its own with a line break in a name.
fn fetch(portal: &Portal, json: bool) -> io::Result<Result<Listed, Unlisted>> {
    let path = format!("{MANAGEMENT_PREFIX}{}", names::PATH);
    let request = Request {
        method: "GET",
        path: &path,
        if_match: None,
        body: None,
    };
    let answer = match client::send(portal, &request) {
        Ok(answer) => answer,
        Err(failure @ client::Failure::Unreachable(_)) => {
            return Ok(Err(Unlisted::Unanswered(failure)));
        }
        Err(failure) => return reported(show::unanswered(portal, failure, json)),
    };
    if !(200..300).contains(&answer.status) {
        return reported(show::refused(portal, &answer, json));
    }
    let Ok(Value::Array(listed)) = serde_json::from_slice::<Value>(&answer.body) else {
        let message = format!(
            "{} answered the host name list with something other than a JSON list. Pass --portal with the portal address 'azure-double start' prints.",
            portal.url
        );
        return reported(show::error("UnexpectedAnswer", &message, json));
    };
    let mut entries = Vec::new();
    let mut lowest_port = None;
    for item in &listed {
        let name = item.get("name").and_then(Value::as_str);
        let address = item.get("address").and_then(Value::as_str);
        let port = item
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|port| u16::try_from(port).ok())
            .filter(|&port| port != 0);
        let checked = name.zip(address).zip(port).filter(|((name, address), _)| {
            names::is_host_name(name) && address.parse::<IpAddr>().is_ok()
        });
        let Some(((name, address), port)) = checked else {
            let message = format!(
                "{} listed the host name entry {item}, which doesn't have an IP address, a DNS host name, and a port from 1 to 65535. The command writes only entries that do, so it changed nothing. Pass --portal with the portal address 'azure-double start' prints.",
                portal.url
            );
            return reported(show::error("InvalidHostEntry", &message, json));
        };
        if !address
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
        {
            let message = format!(
                "{} lists {name} at {address}, which isn't a loopback address, so the command changed nothing. It writes only loopback addresses, so that a program that answers at the portal address can't send a Microsoft name to another machine. To reach Azure Double at its host names from this machine, start it with a loopback address as well, such as --bind 127.0.0.1.",
                portal.url
            );
            return reported(show::error("InvalidHostEntry", &message, json));
        }
        lowest_port = Some(lowest_port.map_or(port, |lowest: u16| lowest.min(port)));
        entries.push(Entry {
            address: address.to_owned(),
            name: name.to_ascii_lowercase(),
        });
    }
    Ok(Ok(Listed {
        entries,
        lowest_port,
    }))
}

/// An error `fetch` printed, as its result.
fn reported(printed: io::Result<ExitCode>) -> io::Result<Result<Listed, Unlisted>> {
    printed.map(|code| Err(Unlisted::Reported(code)))
}

/// Prints why the file's block can't be changed safely.
fn refused_file(path: &Path, refusal: Refusal, json: bool) -> io::Result<ExitCode> {
    let (code, why) = match refusal {
        Refusal::Encoding => (
            "HostsFileEncoding",
            "is UTF-16 or holds a NUL byte, and the command changes only UTF-8 or ASCII text. Save it as UTF-8 and run the command again.",
        ),
        Refusal::Incomplete => (
            "HostsFileIncomplete",
            "has a '# BEGIN azure-double hosts' line without a '# END azure-double hosts' line after it, or an END line without a BEGIN line. Fix or delete those lines, then run the command again.",
        ),
        Refusal::Duplicated => (
            "HostsFileDuplicated",
            "has more than one '# BEGIN azure-double hosts' or '# END azure-double hosts' line. Keep one block, then run the command again.",
        ),
    };
    let message = format!("The hosts file {} {why} Nothing changed.", path.display());
    show::error(code, &message, json)
}

/// Prints the file and the entries the block holds after the command: `+` before an entry the
/// command adds, two spaces before one that stays, and `-` before one it removes. Each line
/// outside the block that maps one of the names to another address gets a warning on standard
/// error.
fn show_plan(plan: &Plan, command: Command) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Hosts file: {}", plan.file.display())?;
    for entry in &plan.entries {
        let mark = if plan.added.contains(entry) { '+' } else { ' ' };
        writeln!(stdout, "{mark} {} {}", entry.address, entry.name)?;
    }
    for entry in &plan.removed {
        writeln!(stdout, "- {} {}", entry.address, entry.name)?;
    }
    drop(stdout);
    if let Some(permission) = &plan.permission {
        show_permission(permission, command == Command::Remove)?;
    }
    if command == Command::Remove {
        return Ok(());
    }
    let mut stderr = io::stderr().lock();
    for conflict in &plan.conflicts {
        writeln!(
            stderr,
            "Warning: line {} of {} maps {} to {}, outside the Azure Double block. A resolver may use that address instead. Remove that line or put '#' before it.",
            conflict.line,
            plan.file.display(),
            conflict.name,
            conflict.address
        )?;
    }
    Ok(())
}

/// Prints the program and its file capabilities after the command, marked as entries are, when
/// it has or gets any. With `acting`, when the command would change the permission but the
/// program has capabilities that `apply` didn't give it, it warns on standard error that it
/// leaves them as they are.
fn show_permission(permission: &Permission, acting: bool) -> io::Result<()> {
    if permission.before.is_empty() && permission.after.is_empty() {
        return Ok(());
    }
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "Program: {}", permission.program.display())?;
    let (mark, capabilities) = match (permission.before.is_empty(), permission.after.is_empty()) {
        (true, _) => ('+', &permission.after),
        (_, true) => ('-', &permission.before),
        _ => (' ', &permission.after),
    };
    if capabilities == ports::CAPABILITY {
        writeln!(
            stdout,
            "{mark} {capabilities} (may listen on ports below 1024, such as 443)"
        )?;
    } else {
        writeln!(stdout, "{mark} {capabilities}")?;
    }
    stdout.flush()?;
    if acting && permission.foreign() {
        writeln!(
            io::stderr().lock(),
            "Warning: {} has the file capabilities '{}', which Azure Double didn't give it, so the command leaves them as they are.",
            permission.program.display(),
            permission.before
        )?;
    }
    Ok(())
}

/// The sentence after the plan when the command writes nothing.
fn unchanged(plan: &Plan, command: Command, changes: bool) -> String {
    if changes {
        return "This only shows the change. To make it, run 'azure-double hosts apply', which needs the root user or an administrator.".to_owned();
    }
    match (command, plan.entries.is_empty()) {
        (Command::Remove, _) => {
            "The hosts file has no Azure Double block, and the program has no permission that apply gave. Nothing to change."
        }
        (_, true) => {
            "Azure Double lists no host names, because every listener uses localhost or an IP address, and the hosts file has no Azure Double block. Nothing to change."
        }
        (_, false) => "The hosts file has these entries already. Nothing to change.",
    }
    .to_owned()
}

/// The sentences after the plan when the command changed the file, the program's permission, or
/// both.
fn written(plan: &Plan, command: Command, file_changes: bool) -> String {
    let mut done = Vec::new();
    if let Some(permission) = plan.permission.as_ref().filter(|held| held.changes()) {
        let program = permission.program.display();
        done.push(if permission.after.is_empty() {
            format!("Took away the permission to listen on ports below 1024 from {program}.")
        } else {
            format!("Gave {program} the permission to listen on ports below 1024.")
        });
    }
    if file_changes {
        let file = plan.file.display();
        if command == Command::Remove || plan.entries.is_empty() {
            done.push(format!("Removed the Azure Double block from {file}."));
        } else {
            done.push(format!("Wrote the Azure Double block in {file}."));
        }
        if cfg!(windows) {
            done.push(
                "Run 'ipconfig /flushdns' so that Windows forgets addresses it looked up before."
                    .to_owned(),
            );
        }
        done.push(
            "Restart programs that were already running, because they may keep connections they opened before."
                .to_owned(),
        );
    }
    if command == Command::Apply {
        done.push(
            "To undo it, run 'azure-double hosts remove' with the same privilege.".to_owned(),
        );
    }
    done.join(" ")
}

/// The hosts file's bytes, or the exit code after the command printed why it can't read them.
fn read_hosts(path: &Path, json: bool) -> io::Result<Result<Vec<u8>, ExitCode>> {
    match fs::read(path) {
        Ok(current) => Ok(Ok(current)),
        Err(error) => {
            let message = format!(
                "Azure Double can't read the hosts file {} ({error}). Pass --hosts-file with the file's path.",
                path.display()
            );
            show::error("HostsFileUnreadable", &message, json).map(Err)
        }
    }
}

/// Asks on standard output whether to make the change shown, and reads the answer from standard
/// input. Only `y` or `yes` agrees. Any other answer, or none, declines, and the command says on
/// standard error that it changed nothing.
fn declined() -> io::Result<bool> {
    let mut stdout = io::stdout().lock();
    write!(stdout, "Make this change? [y/N] ")?;
    stdout.flush()?;
    drop(stdout);
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let answer = answer.trim().to_ascii_lowercase();
    if answer == "y" || answer == "yes" {
        return Ok(false);
    }
    writeln!(
        io::stderr().lock(),
        "Nothing changed. To make the change without this question, pass --yes."
    )?;
    Ok(true)
}

fn say(sentence: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{sentence}")?;
    stdout.flush()
}

fn print_json(plan: &Plan, written: bool) -> io::Result<()> {
    let entries = |entries: &[Entry]| -> Vec<Value> {
        entries
            .iter()
            .map(|entry| json!({ "address": entry.address, "name": entry.name }))
            .collect()
    };
    let conflicts: Vec<Value> = plan
        .conflicts
        .iter()
        .map(|conflict| {
            json!({ "line": conflict.line, "address": conflict.address, "name": conflict.name })
        })
        .collect();
    let mut value = json!({
        "file": plan.file.to_string_lossy(),
        "entries": entries(&plan.entries),
        "added": entries(&plan.added),
        "removed": entries(&plan.removed),
        "conflicts": conflicts,
        "port_permission": permission_json(plan.permission.as_ref()),
        "written": written,
    });
    if let Some(answered) = plan.answered {
        value["answered"] = Value::Bool(answered);
    }
    writeln!(io::stdout().lock(), "{value}")
}

/// The program and its file capabilities before and after the command, or `null` where the
/// command doesn't read them.
fn permission_json(permission: Option<&Permission>) -> Value {
    permission.map_or(Value::Null, |permission| {
        json!({
            "program": permission.program.to_string_lossy(),
            "before": permission.before,
            "after": permission.after,
        })
    })
}

/// Replaces `before` with `after` in the file at `path`, in place. Writing in place, rather than
/// writing a new file and renaming it over the old one, keeps the file's owner, mode, and links,
/// and works where the file is a mount point, as `/etc/hosts` is in a container.
fn write(path: &Path, before: &[u8], after: &[u8]) -> Result<(), Unwritten> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::PermissionDenied {
                Unwritten::Denied(error)
            } else {
                Unwritten::Failed(error)
            }
        })?;
    let mut now = Vec::new();
    file.read_to_end(&mut now).map_err(Unwritten::Failed)?;
    if now != before {
        return Err(Unwritten::Changed);
    }
    let length =
        u64::try_from(after.len()).map_err(|error| Unwritten::Failed(io::Error::other(error)))?;
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.write_all(after))
        .and_then(|()| file.set_len(length))
        .and_then(|()| file.sync_all())
        .map_err(Unwritten::Failed)?;
    let mut read_back = Vec::new();
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_to_end(&mut read_back))
        .map_err(Unwritten::Failed)?;
    if read_back == after {
        Ok(())
    } else {
        Err(Unwritten::Reset)
    }
}

/// Prints why the file wasn't written, with what to do. `done` says what the command changed
/// before it tried the file.
fn unwritten_error(
    path: &Path,
    unwritten: Unwritten,
    args: &[OsString],
    done: Option<&str>,
    json: bool,
) -> io::Result<ExitCode> {
    let refused = Refused {
        command: elevated(args),
        privileged: matches!(unwritten, Unwritten::Denied(_)) && privileged(),
        read_only: cfg!(windows)
            && fs::metadata(path).is_ok_and(|metadata| metadata.permissions().readonly()),
    };
    let (code, message) = unwritten_message(path, unwritten, &refused, done);
    show::error(code, &message, json)
}

/// What the command knows when the system refuses it the hosts file.
struct Refused {
    /// The command line that runs the command again with the privilege to write the file.
    command: String,
    /// Whether this process holds that privilege already.
    privileged: bool,
    /// Whether the file has the Windows read-only attribute.
    read_only: bool,
}

/// The error code and message for a file the command didn't write: what failed, then `done`,
/// which says how the command changed the program's port permission before it tried the file,
/// then what to do.
fn unwritten_message(
    path: &Path,
    unwritten: Unwritten,
    refused: &Refused,
    done: Option<&str>,
) -> (&'static str, String) {
    let shown = path.display();
    let (code, failed, advice) = match unwritten {
        Unwritten::Denied(error) => (
            "AccessDenied",
            format!(
                "Azure Double can't write the hosts file {shown} ({error}), so {}.",
                if done.is_some() {
                    "the file is as it was"
                } else {
                    "nothing changed"
                }
            ),
            denied_advice(path, refused),
        ),
        Unwritten::Failed(error) => (
            "HostsFileUnwritable",
            format!("Azure Double couldn't write the hosts file {shown} ({error})."),
            "Check that the file exists and isn't on a read-only file system, then run the command again.".to_owned(),
        ),
        Unwritten::Changed => (
            "HostsFileChanged",
            format!(
                "The hosts file {shown} changed while the command ran, so {}.",
                if done.is_some() {
                    "the command left it as it was"
                } else {
                    "it changed nothing"
                }
            ),
            "Run the command again.".to_owned(),
        ),
        Unwritten::Reset => (
            "HostsFileReset",
            format!(
                "The hosts file {shown} read back differently right after the command wrote it."
            ),
            "Security software may be resetting it: Microsoft Defender reports a changed hosts file as SettingsModifier:Win32/HostsFileHijack. Allow the change, then run the command again.".to_owned(),
        ),
    };
    let message = match done {
        Some(done) => format!("{failed} {done} {advice}"),
        None => format!("{failed} {advice}"),
    };
    (code, message)
}
/// What to do when the system refuses the command the hosts file. Without the privilege, that's
/// the command to run with it. With it, running the same command again would fail the same way,
/// so the advice names what else refuses a privileged write: on Windows, the read-only attribute
/// or security software, and on Linux, the immutable attribute or a security module.
fn denied_advice(path: &Path, refused: &Refused) -> String {
    let command = &refused.command;
    if cfg!(windows) && refused.read_only {
        let clear = format!("attrib -r {}; {command}", quote(path.as_os_str(), true));
        if refused.privileged {
            format!(
                "The file has the read-only attribute, which refuses a change even from an administrator. Clear it and run the command again: {clear}"
            )
        } else {
            format!(
                "Changing it needs an administrator, and the file has the read-only attribute, which refuses a change even from an administrator. Open PowerShell with Run as administrator and run: {clear}"
            )
        }
    } else if cfg!(windows) && refused.privileged {
        "The command runs as an administrator already, so something else refuses the change: security software, such as Microsoft Defender, can protect the hosts file or refuse entries for some Microsoft host names. Allow the change in that software, then run the command again.".to_owned()
    } else if cfg!(windows) {
        format!(
            "Changing it needs an administrator. Open PowerShell with Run as administrator and run: {command}"
        )
    } else if refused.privileged {
        let path = quote(path.as_os_str(), false);
        format!(
            "The command runs with the root user's privilege already, so something else refuses the change: the file may be immutable, which 'lsattr {path}' shows as an i and 'chattr -i {path}' clears, or a security module such as SELinux may refuse it. Clear the attribute or allow the change, then run the command again."
        )
    } else {
        format!("Changing it needs the root user. Run: {command}")
    }
}

/// Whether this process holds the privilege that writing the system's hosts file needs. On
/// Linux, that's `CAP_DAC_OVERRIDE`, which the root user holds. On Windows, it's the high or the
/// system integrity level, which a process run as administrator has, read from `whoami /groups`
/// as the mandatory label SID S-1-16-12288 or S-1-16-16384.
fn privileged() -> bool {
    if cfg!(windows) {
        let root = env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        let whoami = Path::new(&root).join(r"System32\whoami.exe");
        process::Command::new(whoami)
            .args(["/groups", "/fo", "csv", "/nh"])
            .stdin(process::Stdio::null())
            .stderr(process::Stdio::null())
            .output()
            .is_ok_and(|output| {
                let groups = String::from_utf8_lossy(&output.stdout);
                groups.contains("\"S-1-16-12288\"") || groups.contains("\"S-1-16-16384\"")
            })
    } else {
        ports::holds(ports::OVERRIDE_FILE_PERMISSIONS) == Some(true)
    }
}

/// The sentence that says how the command changed the program's port permission before a write
/// of the hosts file failed.
fn already(permission: &Permission) -> String {
    let program = permission.program.display();
    if permission.after.is_empty() {
        format!(
            "The command had already taken away the permission to listen on ports below 1024 from {program}."
        )
    } else {
        format!(
            "The command had already given {program} the permission to listen on ports below 1024, which it keeps."
        )
    }
}

/// The command line that runs this command again with the privilege to write the file: the
/// running executable's full path, because `sudo` may not search the user's `PATH`, then the
/// same arguments.
fn elevated(args: &[OsString]) -> String {
    let executable =
        env::current_exe().map_or_else(|_| OsString::from("azure-double"), PathBuf::into_os_string);
    let mut words = vec![quote(&executable, true), "hosts".to_owned()];
    words.extend(args.iter().map(|arg| quote(arg, false)));
    let words = words.join(" ");
    if cfg!(windows) {
        format!("& {words}")
    } else {
        format!("sudo {words}")
    }
}

/// `word` quoted for PowerShell on Windows and for a POSIX shell elsewhere, unless `always` is
/// false and the word needs no quotes.
fn quote(word: &OsStr, always: bool) -> String {
    let text = word.to_string_lossy();
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_./:=+".contains(&byte));
    if plain && !always {
        text.into_owned()
    } else if cfg!(windows) {
        // PowerShell ends a single-quoted string at an apostrophe or at any of the typographic
        // single quotes U+2018 to U+201B, and reads each of them doubled as itself.
        let mut quoted = String::from("'");
        for character in text.chars() {
            if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
                quoted.push(character);
            }
            quoted.push(character);
        }
        quoted.push('\'');
        quoted
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_that_a_shell_would_split_or_expand_are_quoted() {
        assert_eq!(quote(OsStr::new("--hosts-file"), false), "--hosts-file");
        assert_eq!(
            quote(OsStr::new("http://127.0.0.1:7400/"), false),
            "http://127.0.0.1:7400/"
        );
        let spaced = quote(OsStr::new("my hosts"), false);
        assert_eq!(spaced, "'my hosts'");
        let quoted = quote(OsStr::new("it's"), false);
        if cfg!(windows) {
            assert_eq!(quoted, "'it''s'");
        } else {
            assert_eq!(quoted, r"'it'\''s'");
        }
        assert_eq!(quote(OsStr::new("$HOME"), false), "'$HOME'");
        assert_eq!(quote(OsStr::new("a,b"), false), "'a,b'");
        assert_eq!(quote(OsStr::new("plain"), true), "'plain'");
        // PowerShell ends a single-quoted string at any of its four typographic single quotes
        // too, and reads each one doubled as itself. A POSIX shell treats them as other letters.
        let typographic = quote(OsStr::new("O\u{2019}Neil \u{2018}\u{201A}\u{201B}"), false);
        if cfg!(windows) {
            assert_eq!(
                typographic,
                "'O\u{2019}\u{2019}Neil \u{2018}\u{2018}\u{201A}\u{201A}\u{201B}\u{201B}'"
            );
        } else {
            assert_eq!(typographic, "'O\u{2019}Neil \u{2018}\u{201A}\u{201B}'");
        }
    }

    fn refused(privileged: bool, read_only: bool) -> Refused {
        Refused {
            command: "RUN-AGAIN".to_owned(),
            privileged,
            read_only,
        }
    }

    fn denied() -> Unwritten {
        Unwritten::Denied(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    /// Without the privilege, the message names the command to run with it. With the privilege,
    /// it names what else refuses the write, instead of the same command again.
    #[test]
    fn a_refused_write_says_what_to_do_with_the_privilege_held() {
        let path = system_hosts_file();
        let (code, message) = unwritten_message(&path, denied(), &refused(false, false), None);
        assert_eq!(code, "AccessDenied");
        assert!(message.contains("so nothing changed"), "{message}");
        assert!(message.ends_with("RUN-AGAIN"), "{message}");

        let (code, message) = unwritten_message(&path, denied(), &refused(true, false), None);
        assert_eq!(code, "AccessDenied");
        assert!(!message.contains("RUN-AGAIN"), "{message}");
        if cfg!(windows) {
            assert!(!message.contains("Run as administrator"), "{message}");
            assert!(message.contains("Microsoft Defender"), "{message}");
        } else {
            assert!(!message.contains("sudo"), "{message}");
            assert!(message.contains("chattr -i /etc/hosts"), "{message}");
        }
    }

    /// On Windows, the read-only attribute refuses a write even from an administrator, so the
    /// message says to clear it first, from PowerShell opened as an administrator unless it is
    /// one already.
    #[test]
    fn a_read_only_attribute_is_named_on_windows() {
        let path = system_hosts_file();
        let clear = format!("attrib -r '{}'; RUN-AGAIN", path.display());
        let (_, held) = unwritten_message(&path, denied(), &refused(true, true), None);
        let (_, lacked) = unwritten_message(&path, denied(), &refused(false, true), None);
        if cfg!(windows) {
            assert!(held.ends_with(&clear), "{held}");
            assert!(!held.contains("Run as administrator"), "{held}");
            assert!(lacked.ends_with(&clear), "{lacked}");
            assert!(lacked.contains("Run as administrator"), "{lacked}");
        } else {
            assert!(!held.contains("attrib -r"), "{held}");
            assert!(lacked.ends_with("Run: RUN-AGAIN"), "{lacked}");
        }
    }

    /// When the write fails after the command changed the program's port permission, the message
    /// says so, instead of saying nothing changed.
    #[test]
    fn a_failed_write_reports_the_permission_change_before_it() {
        let path = system_hosts_file();
        let program = PathBuf::from("/home/dev/.local/bin/azure-double");
        let given = Permission {
            program: program.clone(),
            before: String::new(),
            after: ports::CAPABILITY.to_owned(),
        };
        let taken = Permission {
            program,
            before: ports::CAPABILITY.to_owned(),
            after: String::new(),
        };
        let gave = already(&given);
        let took = already(&taken);
        assert_eq!(
            gave,
            "The command had already given /home/dev/.local/bin/azure-double the permission to listen on ports below 1024, which it keeps."
        );
        assert_eq!(
            took,
            "The command had already taken away the permission to listen on ports below 1024 from /home/dev/.local/bin/azure-double."
        );
        for (unwritten, done) in [
            (denied(), &gave),
            (Unwritten::Changed, &took),
            (
                Unwritten::Failed(io::Error::from(io::ErrorKind::StorageFull)),
                &took,
            ),
        ] {
            let (_, message) =
                unwritten_message(&path, unwritten, &refused(false, false), Some(done));
            assert!(!message.contains("nothing changed"), "{message}");
            assert!(!message.contains("changed nothing"), "{message}");
            assert!(message.contains(done.as_str()), "{message}");
        }
    }

    /// `apply` gives the permission to a program file without capabilities, as after an upgrade,
    /// only where Linux keeps the lowest listed port for privileged programs. In a container
    /// where every program may listen on any port, it leaves the program as it is.
    #[test]
    fn the_permission_is_given_only_where_linux_reserves_a_listed_port() {
        let given = ports::CAPABILITY;
        for (command, before, lowest, reserved_below, after) in [
            (Command::Apply, "", Some(443), 1024, given),
            (Command::Show, "", Some(443), 1024, given),
            (Command::Apply, "", Some(443), 444, given),
            (Command::Apply, "", Some(443), 443, ""),
            (Command::Apply, "", Some(443), 0, ""),
            (Command::Show, "", Some(443), 0, ""),
            (Command::Apply, "", Some(50_000), 1024, ""),
            (Command::Apply, "", None, 1024, ""),
            (Command::Apply, given, Some(443), 1024, given),
            (
                Command::Apply,
                "cap_net_raw=ep",
                Some(443),
                1024,
                "cap_net_raw=ep",
            ),
            (Command::Remove, given, None, 1024, ""),
            (
                Command::Remove,
                "cap_net_raw=ep",
                None,
                1024,
                "cap_net_raw=ep",
            ),
        ] {
            assert_eq!(
                permission_after(command, before, lowest, reserved_below),
                after,
                "before {before:?}, lowest port {lowest:?}, reserved below {reserved_below}"
            );
        }
    }

    /// When `apply` wrote the hosts file but couldn't give the permission, the error says the file
    /// changed and how to give the permission, instead of saying nothing changed.
    #[test]
    fn a_permission_it_cannot_give_after_writing_says_the_file_changed() {
        let program = Path::new("/home/dev/.local/bin/azure-double");
        let rerun = "sudo '/home/dev/.local/bin/azure-double' hosts apply";
        for failure in [
            ports::Failure::Denied,
            ports::Failure::Missing("setcap"),
            ports::Failure::Failed("setcap", "Read-only file system".to_owned()),
        ] {
            let (_, message) = permission_message(program, failure, rerun, true, false);
            assert!(!message.contains("nothing changed"), "{message}");
            assert!(
                message.contains("The hosts file changed as shown."),
                "{message}"
            );
        }
        let (code, message) =
            permission_message(program, ports::Failure::Denied, rerun, true, false);
        assert_eq!(code, "AccessDenied");
        assert!(message.ends_with(&format!("Run: {rerun}")), "{message}");
        let (_, message) = permission_message(program, ports::Failure::Denied, rerun, false, false);
        assert!(message.contains("so nothing changed"), "{message}");
    }

    /// Root that may not set file capabilities gains nothing from `sudo`: the message names the
    /// capability it lacks, `CAP_SETFCAP` in capabilities(7), and how to get it, instead of
    /// telling it to run the command with `sudo`.
    #[test]
    fn root_without_the_capability_is_not_told_to_use_sudo() {
        let program = Path::new("/usr/local/bin/azure-double");
        let rerun = "sudo '/usr/local/bin/azure-double' hosts apply";
        for wrote in [false, true] {
            let (code, message) =
                permission_message(program, ports::Failure::Denied, rerun, wrote, true);
            assert_eq!(code, "AccessDenied");
            assert!(!message.contains("sudo"), "{message}");
            assert!(!message.contains("needs the root user"), "{message}");
            assert!(message.contains("CAP_SETFCAP"), "{message}");
            assert!(message.contains("--cap-add SETFCAP"), "{message}");
        }
    }
}
