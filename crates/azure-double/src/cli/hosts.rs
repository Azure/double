//! The `azure-double hosts` command group. It points the public host names Azure Double serves,
//! such as `graph.microsoft.com`, at this machine's listeners by keeping one block of entries in
//! the system's hosts file, so a released client with its built-in host names reaches Azure Double
//! instead of Azure.
//!
//! The command, not the server, writes the file. Changing the hosts file needs the root user or an
//! administrator, and the server answers requests from any local program, so it never runs with
//! that privilege. A person runs `apply` with the privilege after the names change, such as after a
//! vault is created or deleted, and the command reads the names from the running instance's
//! `host name list` operation.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use azure_double_provider::{MANAGEMENT_PREFIX, usage_error};
use serde_json::{Value, json};

use super::management::DEFAULT_PORTAL;
use super::management::client::{self, Portal, Request};
use super::management::show;
use crate::names;

use block::{Conflict, Entry, Refusal};

mod block;

const HELP: &str = "\
Usage: azure-double hosts <command> [options]

Points public host names, such as graph.microsoft.com, at this machine's Azure Double listeners,
so that released clients, which have those names built in, reach Azure Double instead of Azure.
It keeps one block of entries in the system's hosts file, the file the system reads before it
asks a DNS server, between the lines '# BEGIN azure-double hosts' and '# END azure-double hosts'.
It leaves every other line as it is.

Commands:
  show    Show the entries the running Azure Double needs and how the block would change.
          Changes nothing.
  apply   Show the change, then write it. Run it again after the names change, such as after a
          vault is created or deleted. Needs the root user on Linux and macOS, and an
          administrator on Windows.
  remove  Show the entries in the block, then take the block out, which leaves the file as it
          was before apply. Needs the same privilege as apply. Doesn't call Azure Double.

Options:
  --portal <url>       The running Azure Double's portal address, for show and apply.
                       Default: http://127.0.0.1:7400/
  --hosts-file <path>  The hosts file. Default: /etc/hosts on Linux and macOS, and
                       %SystemRoot%\\System32\\drivers\\etc\\hosts on Windows.
  --output json        Print the change as JSON, for scripts and agents.
  --help               Show this help.

Exit status: 0 when the file holds the entries, or no block after remove; 1 when the command
can't read the names from Azure Double or can't change the file; and 2 when the command line is
wrong.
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
}

/// What a command does to the file.
struct Plan {
    file: PathBuf,
    /// The entries the block holds after the command.
    entries: Vec<Entry>,
    added: Vec<Entry>,
    removed: Vec<Entry>,
    conflicts: Vec<Conflict>,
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
    let portal = portal.or_else(|| Portal::parse(DEFAULT_PORTAL));
    Ok(Ok(Some(Invocation {
        command,
        portal: portal.expect("the default portal address is a loopback address"),
        file: file.unwrap_or_else(system_hosts_file),
        json,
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
    let wanted = if invocation.command == Command::Remove {
        Vec::new()
    } else {
        match fetch(&invocation.portal, json)? {
            Ok(wanted) => wanted,
            Err(code) => return Ok(code),
        }
    };
    let path = &invocation.file;
    let current = match fs::read(path) {
        Ok(current) => current,
        Err(error) => {
            let message = format!(
                "Azure Double can't read the hosts file {} ({error}). Pass --hosts-file with the file's path.",
                path.display()
            );
            return show::error("HostsFileUnreadable", &message, json);
        }
    };
    let (had, next) = match block::entries(&current).and_then(|had| {
        let next = if invocation.command == Command::Remove {
            block::remove(&current)?
        } else {
            block::apply(&current, &wanted)?
        };
        Ok((had, next))
    }) {
        Ok(found) => found,
        Err(refusal) => return refused_file(path, refusal, json),
    };
    let plan = Plan {
        file: path.clone(),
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
    };
    let changes = next != current;
    if !json {
        show_plan(&plan, invocation.command)?;
    }
    if invocation.command == Command::Show || !changes {
        if json {
            print_json(&plan, false)?;
        } else {
            say(&unchanged(&plan, invocation.command, changes))?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    if let Err(unwritten) = write(path, &current, &next) {
        if json {
            print_json(&plan, false)?;
        }
        return unwritten_error(path, unwritten, args, json);
    }
    if json {
        print_json(&plan, true)?;
    } else {
        say(&written(&plan, invocation.command))?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Reads the names from the running instance and checks that each entry is a loopback address
/// and a DNS host name, which is all an Azure Double entry needs. A program that answers at the
/// portal address with anything else could otherwise point a Microsoft sign-in name elsewhere, or
/// add lines of its own with a line break in a name.
fn fetch(portal: &Portal, json: bool) -> io::Result<Result<Vec<Entry>, ExitCode>> {
    let path = format!("{MANAGEMENT_PREFIX}{}", names::PATH);
    let request = Request {
        method: "GET",
        path: &path,
        if_match: None,
        body: None,
    };
    let answer = match client::send(portal, &request) {
        Ok(answer) => answer,
        Err(failure) => return show::unanswered(portal, failure, json).map(Err),
    };
    if !(200..300).contains(&answer.status) {
        return show::refused(portal, &answer, json).map(Err);
    }
    let Ok(Value::Array(listed)) = serde_json::from_slice::<Value>(&answer.body) else {
        let message = format!(
            "{} answered the host name list with something other than a JSON list. Pass --portal with the portal address 'azure-double start' prints.",
            portal.url
        );
        return show::error("UnexpectedAnswer", &message, json).map(Err);
    };
    let mut entries = Vec::new();
    for item in &listed {
        let name = item.get("name").and_then(Value::as_str);
        let address = item.get("address").and_then(Value::as_str);
        let checked = name.zip(address).filter(|(name, address)| {
            names::is_host_name(name)
                && address
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        });
        let Some((name, address)) = checked else {
            let message = format!(
                "{} listed the host name entry {item}, which isn't a loopback address and a DNS host name. The command writes only those, so it changed nothing. Pass --portal with the portal address 'azure-double start' prints.",
                portal.url
            );
            return show::error("InvalidHostEntry", &message, json).map(Err);
        };
        entries.push(Entry {
            address: address.to_owned(),
            name: name.to_ascii_lowercase(),
        });
    }
    Ok(Ok(entries))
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
    stdout.flush()?;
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

/// The sentence after the plan when the command writes nothing.
fn unchanged(plan: &Plan, command: Command, changes: bool) -> String {
    if changes {
        return "Run 'azure-double hosts apply' as the root user or an administrator to make this change.".to_owned();
    }
    match (command, plan.entries.is_empty()) {
        (Command::Remove, _) => "The hosts file has no Azure Double block. Nothing to change.",
        (_, true) => {
            "Azure Double lists no host names, because every listener uses localhost or an IP address, and the hosts file has no Azure Double block. Nothing to change."
        }
        (_, false) => "The hosts file has these entries already. Nothing to change.",
    }
    .to_owned()
}

/// The sentence after the plan when the command wrote the file.
fn written(plan: &Plan, command: Command) -> String {
    let done = if command == Command::Remove || plan.entries.is_empty() {
        format!(
            "Removed the Azure Double block from {}.",
            plan.file.display()
        )
    } else {
        format!("Wrote the Azure Double block in {}.", plan.file.display())
    };
    let flush = if cfg!(windows) {
        " Run 'ipconfig /flushdns' so that Windows forgets addresses it looked up before."
    } else {
        ""
    };
    format!(
        "{done}{flush} Restart programs that were already running, because they may keep connections they opened before."
    )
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
    let value = json!({
        "file": plan.file.to_string_lossy(),
        "entries": entries(&plan.entries),
        "added": entries(&plan.added),
        "removed": entries(&plan.removed),
        "conflicts": conflicts,
        "written": written,
    });
    writeln!(io::stdout().lock(), "{value}")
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

/// Prints why the file wasn't written, with the command to run when the user lacks the privilege.
fn unwritten_error(
    path: &Path,
    unwritten: Unwritten,
    args: &[OsString],
    json: bool,
) -> io::Result<ExitCode> {
    let path = path.display();
    let (code, message) = match unwritten {
        Unwritten::Denied(error) => {
            let command = elevated(args);
            let how = if cfg!(windows) {
                format!(
                    "Changing it needs an administrator. Open PowerShell with Run as administrator and run: {command}"
                )
            } else {
                format!("Changing it needs the root user. Run: {command}")
            };
            (
                "AccessDenied",
                format!(
                    "Azure Double can't write the hosts file {path} ({error}), so nothing changed. {how}"
                ),
            )
        }
        Unwritten::Failed(error) => (
            "HostsFileUnwritable",
            format!(
                "Azure Double couldn't write the hosts file {path} ({error}). Check that the file exists and isn't on a read-only file system, then run the command again."
            ),
        ),
        Unwritten::Changed => (
            "HostsFileChanged",
            format!(
                "The hosts file {path} changed while the command ran, so it changed nothing. Run the command again."
            ),
        ),
        Unwritten::Reset => (
            "HostsFileReset",
            format!(
                "The hosts file {path} read back differently right after the command wrote it. Security software may be resetting it: Microsoft Defender reports a changed hosts file as SettingsModifier:Win32/HostsFileHijack. Allow the change, then run the command again."
            ),
        ),
    };
    show::error(code, &message, json)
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
        format!("'{}'", text.replace('\'', "''"))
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
    }
}
