//! The `azure-double certificate` command group. It manages the installation root: the
//! certificate authority Azure Double creates for each installation to issue HTTPS server
//! certificates.

use std::ffi::{OsStr, OsString};
use std::fmt::Display;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

use azure_double_provider::usage_error;
use azure_double_tls::{InstallationRoot, leaf_names};
use serde_json::json;

use super::addressing::{
    ADDRESSED, ADDRESSING_OPTION, AddressingOptions, NAME_SUFFIX_OPTION, default_host,
};
use crate::environment::{Environment, Variable};

#[cfg(target_os = "linux")]
mod browser_profile;
#[cfg(target_os = "linux")]
mod trust_store;

#[cfg(target_os = "linux")]
use browser_profile::{trust as trust_browser_profile, untrust as untrust_browser_profile};
#[cfg(target_os = "linux")]
use trust_store::{rotate, trust, untrust};

const HELP: &str = "\
Usage: azure-double certificate <command>

Manages the installation root, the certificate authority Azure Double creates for this
installation to issue HTTPS server certificates. Its name constraints limit them to localhost and
its subdomains, 127.0.0.0/8, and ::1. The first command that needs the root creates it.

Commands:
  env      Print shell settings that make programs started from the shell trust the root.
           Changes no trust store.
  export   Print the root certificate in PEM form. Changes no trust store.
  names    Print the names the certificate start issues from the root covers, one per line:
           localhost, 127.0.0.1, ::1, and each name the chosen addressing serves. Changes
           nothing.
  trust    Add the root to this Azure Linux 4 system's trust store. Runs only as root.
  untrust  Remove every Azure Double root from this Azure Linux 4 system's trust store.
  rotate   Replace the root with a new one, and trust the new root in place of the old.

Before trust, untrust, or rotate changes a trust store, it states the change, what the change
affects, and how to undo it.

Options:
  --addressing localhost|named
           With names, the addressing start uses. The default, localhost, serves each service
           at localhost. named serves Azure Double's own cloud, each service under the name
           suffix.
  --name-suffix <suffix>
           With names and --addressing named, the name suffix, which ends in .localhost.
           Defaults to azure-double.localhost.
  --output json
           With names, print the names as a JSON array.
  --browser-profile <dir>
           With trust or untrust, change only the browser profile that Microsoft Edge uses
           when started with --user-data-dir=<dir>, on Linux, instead of the
           system trust store. Runs as any user. Use a new directory that only tests use.
  --certificate <file>
           With trust --browser-profile, read <file> instead of the installation state.
           Accepts only one public installation root certificate, in PEM or DER form.
           Name a file that starts with - as ./-name.
  --out <file>
           With export, write the certificate to <file>, replacing any file there, instead of
           standard output, and print {\"certificate\":\"<file>\"}.
           Name a file that starts with - as ./-name.
  --help   Show this help.
";

const HELP_COMMAND: &str = "azure-double certificate --help";

#[cfg(not(windows))]
pub(super) const NO_STATE_DIRECTORY: &str = "Azure Double keeps the installation root in \
$XDG_STATE_HOME/azure-double, or in $HOME/.local/state/azure-double when XDG_STATE_HOME isn't \
an absolute path. Neither XDG_STATE_HOME nor HOME is an absolute path, so set one of them.";

#[cfg(windows)]
pub(super) const NO_STATE_DIRECTORY: &str = "Azure Double keeps the installation root in \
%XDG_STATE_HOME%\\azure-double, or in %LOCALAPPDATA%\\azure-double when XDG_STATE_HOME isn't \
an absolute path. Neither XDG_STATE_HOME nor LOCALAPPDATA is an absolute path, so set one of \
them.";

/// Whether the system trust store holds the installation root, as `azure-double status`
/// reports it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RootTrust {
    /// The system trust store holds the root with this fingerprint.
    Trusted(String),
    /// The system trust store doesn't hold the root with this fingerprint, or there's no root.
    Untrusted(Option<String>),
    /// The root with this fingerprint exists, but Azure Double doesn't read this system's trust
    /// store, as on Windows and macOS.
    Unchecked(String),
    /// Why the system trust store can't be checked.
    Unknown(String),
}

/// The bundle of certificate authorities for TLS servers that Azure Linux 4 builds from its
/// system trust store, which OpenSSL and the programs that use the system trust store read.
pub(super) const SYSTEM_BUNDLE: &str = "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem";

/// Whether `bundle`, the system certificate bundle, such as [`SYSTEM_BUNDLE`], holds the
/// installation root in `state`. It reads the bundle `trust` rebuilds, not the anchor directory,
/// so an anchor whose rebuild failed doesn't count. It changes nothing and runs as any user.
/// Without that bundle, the answer is unknown, whether or not there's a root, since `trust`
/// can't add one there.
pub(super) fn system_trust(state: &Path, bundle: &Path) -> RootTrust {
    let bundle_name = bundle.display();
    let contents = match fs::read_to_string(bundle) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RootTrust::Unknown(format!(
                "This system has no certificate bundle at {bundle_name}, the Azure Linux 4 \
                 system trust store that Azure Double checks."
            ));
        }
        Err(error) => {
            return RootTrust::Unknown(format!("Cannot read {bundle_name}: {error}"));
        }
    };
    let root = match InstallationRoot::load(state) {
        Ok(Some(root)) => root,
        Ok(None) => return RootTrust::Untrusted(None),
        Err(error) => return RootTrust::Unknown(error.to_string()),
    };
    match root.is_in_pem_bundle(&contents) {
        Some(true) => RootTrust::Trusted(root.fingerprint()),
        Some(false) => RootTrust::Untrusted(Some(root.fingerprint())),
        None => RootTrust::Unknown(format!("{bundle_name} isn't a PEM certificate bundle.")),
    }
}

/// Whether there's an installation root in `state`, on a system whose trust store Azure Double
/// doesn't read: [`RootTrust::Unchecked`] with its fingerprint, or [`RootTrust::Untrusted`]
/// without a root, which no trust store can hold.
pub(super) fn installed_root(state: &Path) -> RootTrust {
    match InstallationRoot::load(state) {
        Ok(Some(root)) => RootTrust::Unchecked(root.fingerprint()),
        Ok(None) => RootTrust::Untrusted(None),
        Err(error) => RootTrust::Unknown(error.to_string()),
    }
}

/// Where `trust --browser-profile` gets the installation root.
#[derive(Clone, Copy)]
enum RootSource<'a> {
    /// The state directory, which holds the root and its key, and in which the root is created
    /// if it doesn't exist.
    State(&'a Path),
    /// A public certificate file. This source skips installation state and refuses extra data,
    /// including any private key in the supplied file.
    File(&'a Path),
}

#[derive(Clone, Copy)]
enum Command {
    Env,
    Export,
    Names,
    Trust,
    Untrust,
    Rotate,
}

impl Command {
    fn parse(name: &OsStr) -> Option<Self> {
        Some(match name.to_str()? {
            "env" => Self::Env,
            "export" => Self::Export,
            "names" => Self::Names,
            "trust" => Self::Trust,
            "untrust" => Self::Untrust,
            "rotate" => Self::Rotate,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Env => "env",
            Self::Export => "export",
            Self::Names => "names",
            Self::Trust => "trust",
            Self::Untrust => "untrust",
            Self::Rotate => "rotate",
        }
    }

    fn run(
        self,
        browser_profile: Option<&Path>,
        certificate: Option<&Path>,
        out: Option<&Path>,
        (addressing, json): (&AddressingOptions, bool),
        environment: &Environment,
    ) -> io::Result<ExitCode> {
        if matches!(self, Self::Trust | Self::Rotate)
            && refused_under_sudo(environment.get(Variable::SudoUid))
        {
            return fail(format!(
                "azure-double certificate {} doesn't run through sudo, because sudo can change \
                 HOME and so trust an installation root other than the one you use. Run it as \
                 the root user that runs Azure Double, as in a container, or use 'azure-double \
                 certificate env', which changes no trust store.",
                self.name()
            ));
        }
        let state = state_directory(environment);
        let in_state_directory = |action: &dyn Fn(&Path) -> io::Result<ExitCode>| match &state {
            Some(state) => action(state),
            None => fail(NO_STATE_DIRECTORY),
        };
        match (self, browser_profile) {
            (Self::Trust, Some(profile)) => match certificate {
                Some(file) => trust_browser_profile(RootSource::File(file), profile, environment),
                None => match &state {
                    Some(state) => {
                        trust_browser_profile(RootSource::State(state), profile, environment)
                    }
                    None => fail(NO_STATE_DIRECTORY),
                },
            },
            (Self::Untrust, Some(profile)) => {
                untrust_browser_profile(state.as_deref(), profile, environment)
            }
            (Self::Env, _) => in_state_directory(&|state| env_settings(state, environment)),
            (Self::Export, _) => in_state_directory(&|state| export(state, out)),
            (Self::Names, _) => names(addressing, json),
            (Self::Trust, _) => in_state_directory(&trust),
            (Self::Untrust, _) => untrust(),
            (Self::Rotate, _) => in_state_directory(&rotate),
        }
    }
}

pub(super) fn run(
    mut args: impl Iterator<Item = OsString>,
    environment: &Environment,
) -> io::Result<ExitCode> {
    let mut command = None;
    let mut browser_profile = None;
    let mut certificate = None;
    let mut out = None;
    let mut wants_help = false;
    let mut addressing = AddressingOptions::default();
    let mut json = false;
    while let Some(arg) = args.next() {
        let names = matches!(command, Some(Command::Names));
        if arg == "--help" && !wants_help {
            wants_help = true;
        } else if names
            && (arg == ADDRESSING_OPTION || arg == NAME_SUFFIX_OPTION || arg == "--output")
        {
            let Some(value) = args.next() else {
                return usage_error("Missing a value for", &arg, HELP_COMMAND);
            };
            let text = value.to_str();
            let applied = if arg == ADDRESSING_OPTION {
                addressing.set_addressing(text)
            } else if arg == NAME_SUFFIX_OPTION {
                addressing.set_name_suffix(text)
            } else if value == "json" {
                json = true;
                Ok(())
            } else {
                Err("Unsupported output format")
            };
            if let Err(problem) = applied {
                return usage_error(problem, &value, HELP_COMMAND);
            }
        } else if arg == "--browser-profile"
            && browser_profile.is_none()
            && matches!(command, Some(Command::Trust | Command::Untrust))
        {
            match args.next() {
                Some(directory)
                    if !directory.is_empty() && !directory.as_encoded_bytes().starts_with(b"-") =>
                {
                    browser_profile = Some(PathBuf::from(directory));
                }
                _ => return usage_error("Missing a directory for", &arg, HELP_COMMAND),
            }
        } else if arg == "--certificate"
            && certificate.is_none()
            && matches!(command, Some(Command::Trust))
        {
            match args.next() {
                Some(file) if !file.is_empty() && !file.as_encoded_bytes().starts_with(b"-") => {
                    certificate = Some(PathBuf::from(file));
                }
                _ => return usage_error("Missing a file for", &arg, HELP_COMMAND),
            }
        } else if arg == "--out" && out.is_none() && matches!(command, Some(Command::Export)) {
            match args.next() {
                Some(file) if !file.is_empty() && !file.as_encoded_bytes().starts_with(b"-") => {
                    out = Some(PathBuf::from(file));
                }
                _ => return usage_error("Missing a file for", &arg, HELP_COMMAND),
            }
        } else if command.is_none() && !wants_help {
            let Some(parsed) = Command::parse(&arg) else {
                return usage_error("Unknown certificate command or option", &arg, HELP_COMMAND);
            };
            command = Some(parsed);
        } else {
            return usage_error("Unexpected argument", &arg, HELP_COMMAND);
        }
    }
    if certificate.is_some() && browser_profile.is_none() && !wants_help {
        return usage_error(
            "Missing --browser-profile <dir> for",
            OsStr::new("--certificate"),
            HELP_COMMAND,
        );
    }
    match command {
        Some(command) if !wants_help => command.run(
            browser_profile.as_deref(),
            certificate.as_deref(),
            out.as_deref(),
            (&addressing, json),
            environment,
        ),
        _ => {
            io::stdout().lock().write_all(HELP.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Prints the names of the leaf `start` issues for its default origins under `addressing`, as
/// lines or as a JSON array. The leaf of a run with origin options also names their hosts, and
/// the Key Vault listener's leaf names `*.vault.<suffix>` whatever its origin.
fn names(addressing: &AddressingOptions, json: bool) -> io::Result<ExitCode> {
    let cloud = match addressing.profile() {
        Ok(cloud) => cloud,
        Err(problem) => {
            writeln!(
                io::stderr().lock(),
                "{problem} Run '{HELP_COMMAND}' for usage."
            )?;
            return Ok(ExitCode::from(2));
        }
    };
    let hosts: Vec<String> = ADDRESSED
        .iter()
        .filter_map(|&(host, _)| default_host(&cloud, host))
        .collect();
    let names = leaf_names(hosts.iter().map(String::as_str));
    let text = if json {
        let mut text = serde_json::to_string(&names).map_err(io::Error::other)?;
        text.push('\n');
        text
    } else {
        let mut text = names.join("\n");
        text.push('\n');
        text
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

/// Whether `trust` and `rotate` refuse to run, given `SUDO_UID`, which sudo sets to the ID of
/// the user who ran it.
fn refused_under_sudo(sudo_uid: Option<&OsStr>) -> bool {
    sudo_uid.is_some_and(|uid| uid != "0")
}

/// The directory for Azure Double's state: `$XDG_STATE_HOME/azure-double` when
/// `XDG_STATE_HOME` is an absolute path, and otherwise `$HOME/.local/state/azure-double`, or
/// `%LOCALAPPDATA%\azure-double` on Windows. The XDG Base Directory Specification says to
/// ignore a relative `XDG_STATE_HOME`.
pub(super) fn state_directory(environment: &Environment) -> Option<PathBuf> {
    let absolute = |variable| {
        environment
            .get(variable)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    absolute(Variable::XdgStateHome)
        .map(|state| state.join("azure-double"))
        .or_else(|| {
            if cfg!(windows) {
                absolute(Variable::LocalAppData).map(|local| local.join("azure-double"))
            } else {
                absolute(Variable::Home).map(|home| home.join(".local/state/azure-double"))
            }
        })
}

#[expect(
    clippy::disallowed_methods,
    reason = "a new installation root, and each leaf it issues, is valid from the current time"
)]
pub(super) fn now() -> SystemTime {
    SystemTime::now()
}

fn fail(message: impl Display) -> io::Result<ExitCode> {
    writeln!(io::stderr().lock(), "{message}")?;
    Ok(ExitCode::FAILURE)
}

/// Prints `export` lines for `SSL_CERT_DIR` and `NODE_EXTRA_CA_CERTS` that name the published
/// root certificate. `SSL_CERT_DIR` keeps the directories it already names after ours.
#[cfg(unix)]
fn env_settings(state: &Path, environment: &Environment) -> io::Result<ExitCode> {
    use std::os::unix::ffi::OsStrExt as _;

    let published = match InstallationRoot::load_or_create(state, now())
        .and_then(|root| root.publish_certificate(state))
    {
        Ok(published) => published,
        Err(error) => return fail(error),
    };
    let ours = published.directory().as_os_str().as_bytes();
    let existing = environment
        .get(Variable::SslCertDir)
        .map(OsStr::to_owned)
        .unwrap_or_default();
    let mut directories = vec![ours];
    for directory in existing.as_bytes().split(|&byte| byte == b':') {
        if !directory.is_empty() && !directories.contains(&directory) {
            directories.push(directory);
        }
    }
    let mut output = export_line("SSL_CERT_DIR", &directories.join(&b':'));

    let file = published.file().as_os_str();
    let other_file = environment
        .get(Variable::NodeExtraCaCerts)
        .filter(|other| !other.is_empty() && *other != file);
    if other_file.is_none() {
        output.extend(export_line("NODE_EXTRA_CA_CERTS", file.as_bytes()));
    }
    io::stdout().lock().write_all(&output)?;
    if let Some(other) = other_file {
        keeps_node_file(Path::new(&other), published.file())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Prints PowerShell lines for `SSL_CERT_DIR` and `NODE_EXTRA_CA_CERTS` that name the
/// published root certificate. `SSL_CERT_DIR` keeps the directories it already names after ours.
#[cfg(windows)]
fn env_settings(state: &Path, environment: &Environment) -> io::Result<ExitCode> {
    let published = match InstallationRoot::load_or_create(state, now())
        .and_then(|root| root.publish_certificate(state))
    {
        Ok(published) => published,
        Err(error) => return fail(error),
    };
    let not_unicode = |path: &Path| {
        fail(format!(
            "azure-double certificate env can't write {} as PowerShell text, because the name \
             isn't valid Unicode.",
            path.display()
        ))
    };
    let Some(ours) = published.directory().to_str() else {
        return not_unicode(published.directory());
    };
    let Some(file) = published.file().to_str() else {
        return not_unicode(published.file());
    };
    let existing = environment
        .get(Variable::SslCertDir)
        .map(OsStr::to_owned)
        .unwrap_or_default();
    let Some(existing) = existing.to_str() else {
        return fail(
            "SSL_CERT_DIR isn't valid Unicode, so azure-double certificate env can't keep the \
             directories it names.",
        );
    };
    let mut directories = vec![ours];
    for directory in existing.split(';') {
        if !directory.is_empty() && !directories.contains(&directory) {
            directories.push(directory);
        }
    }
    let mut output = powershell_line("SSL_CERT_DIR", &directories.join(";"));

    let other_file = environment
        .get(Variable::NodeExtraCaCerts)
        .filter(|other| !other.is_empty() && *other != published.file().as_os_str());
    if other_file.is_none() {
        output.push_str(&powershell_line("NODE_EXTRA_CA_CERTS", file));
    }
    io::stdout().lock().write_all(output.as_bytes())?;
    if let Some(other) = other_file {
        keeps_node_file(Path::new(&other), published.file())?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Says that the settings leave `NODE_EXTRA_CA_CERTS` naming `other` rather than `ours`.
#[cfg(any(unix, windows))]
fn keeps_node_file(other: &Path, ours: &Path) -> io::Result<()> {
    writeln!(
        io::stderr().lock(),
        "NODE_EXTRA_CA_CERTS already names {}, and Node.js reads only one such file, so the \
         settings leave it unchanged. Node.js programs trust the installation root only if that \
         file also holds the certificate in {}.",
        other.display(),
        ours.display()
    )
}

/// `$env:NAME = 'value'`, which PowerShell reads as setting the variable to exactly `value`,
/// for this process and each one it starts.
pub(crate) fn powershell_line(name: &str, value: &str) -> String {
    format!(
        "$env:{name} = {}\n",
        azure_double_tls::powershell_string(value)
    )
}

#[cfg(not(any(unix, windows)))]
fn env_settings(state: &Path, environment: &Environment) -> io::Result<ExitCode> {
    fail(azure_double_tls::RootError::Unsupported {
        path: state.to_owned(),
    })
}

/// `export NAME='value'`, with each `'` in the value written as `'\''`, so a POSIX shell sets
/// the variable to exactly `value`, for itself and each program it starts.
pub(crate) fn export_line(name: &str, value: &[u8]) -> Vec<u8> {
    let mut line = format!("export {name}=").into_bytes();
    line.extend(posix_quoted(value));
    line.push(b'\n');
    line
}

/// `word` as one word of a POSIX shell command: as it is when every character is one a shell
/// reads as itself, otherwise in single quotes, with each `'` written as `'\''`.
pub(crate) fn posix_word(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._+=:,@%-".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        String::from_utf8(posix_quoted(word.as_bytes())).unwrap_or_default()
    }
}

/// `value` in single quotes, with each `'` written as `'\''`, which a POSIX shell reads as
/// exactly `value`.
fn posix_quoted(value: &[u8]) -> Vec<u8> {
    let mut quoted = vec![b'\''];
    for &byte in value {
        if byte == b'\'' {
            quoted.extend_from_slice(b"'\\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted
}

/// Prints the root certificate, or writes it to `out` and prints where, so a caller needs no
/// shell redirection. Windows PowerShell 5.1 redirects text as UTF-16, which no certificate
/// reader accepts.
fn export(state: &Path, out: Option<&Path>) -> io::Result<ExitCode> {
    let root = match InstallationRoot::load_or_create(state, now()) {
        Ok(root) => root,
        Err(error) => return fail(error),
    };
    let Some(file) = out else {
        io::stdout()
            .lock()
            .write_all(root.certificate_pem().as_bytes())?;
        return Ok(ExitCode::SUCCESS);
    };
    match fs::write(file, root.certificate_pem()) {
        Ok(()) => {
            writeln!(
                io::stdout().lock(),
                "{}",
                json!({"certificate": file.to_string_lossy()})
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => fail(format!(
            "Could not write {}: {error}. Name a writable file.",
            file.to_string_lossy().escape_debug()
        )),
    }
}

#[cfg(not(target_os = "linux"))]
fn trust(_state: &Path) -> io::Result<ExitCode> {
    only_on_linux(Command::Trust)
}

#[cfg(not(target_os = "linux"))]
fn untrust() -> io::Result<ExitCode> {
    only_on_linux(Command::Untrust)
}

#[cfg(not(target_os = "linux"))]
fn rotate(_state: &Path) -> io::Result<ExitCode> {
    only_on_linux(Command::Rotate)
}

#[cfg(not(target_os = "linux"))]
fn trust_browser_profile(
    source: RootSource<'_>,
    _profile: &Path,
    _environment: &Environment,
) -> io::Result<ExitCode> {
    let (RootSource::State(_path) | RootSource::File(_path)) = source;
    fail("azure-double certificate trust --browser-profile works only on Linux.")
}

#[cfg(not(target_os = "linux"))]
fn untrust_browser_profile(
    _state: Option<&Path>,
    _profile: &Path,
    _environment: &Environment,
) -> io::Result<ExitCode> {
    fail("azure-double certificate untrust --browser-profile works only on Linux.")
}

#[cfg(not(target_os = "linux"))]
fn only_on_linux(command: Command) -> io::Result<ExitCode> {
    fail(format!(
        "azure-double certificate {} changes the system trust store only on Linux. Use \
         'azure-double certificate env' instead, which changes no trust store.",
        command.name()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sudo_from_another_user_is_refused() {
        assert!(!refused_under_sudo(None));
        assert!(!refused_under_sudo(Some(OsStr::new("0"))));
        assert!(refused_under_sudo(Some(OsStr::new("1000"))));
        assert!(refused_under_sudo(Some(OsStr::new(""))));
    }

    #[test]
    fn export_lines_quote_for_a_posix_shell() {
        assert_eq!(export_line("A", b"/x y"), b"export A='/x y'\n");
        assert_eq!(export_line("A", b"it's"), b"export A='it'\\''s'\n");
        assert_eq!(posix_word("/x/y-1.db"), "/x/y-1.db");
        assert_eq!(posix_word("it's a"), "'it'\\''s a'");
        assert_eq!(posix_word(""), "''");
    }

    #[test]
    fn powershell_lines_double_every_single_quotation_mark() {
        assert_eq!(powershell_line("A", r"C:\x y"), "$env:A = 'C:\\x y'\n");
        assert_eq!(
            powershell_line("A", "it's \u{2019}$HOME"),
            "$env:A = 'it''s \u{2019}\u{2019}$HOME'\n"
        );
    }
}
