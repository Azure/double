//! What differs between Unix and Windows in `azure-double certificate env`: the shell its output
//! is for, the separator between certificate directories, and where the state directory goes
//! when `XDG_STATE_HOME` isn't set.

use std::path::Path;
use std::process::{Command, Stdio};

/// The variables `azure-double certificate` reads, which each test sets only as it says.
#[cfg(unix)]
pub const ENVIRONMENT: [&str; 6] = [
    "HOME",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SUDO_UID",
];
#[cfg(windows)]
pub const ENVIRONMENT: [&str; 6] = [
    "HOME",
    "LOCALAPPDATA",
    "XDG_STATE_HOME",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "SUDO_UID",
];

/// The variable that names the state directory's parent when `XDG_STATE_HOME` isn't absolute,
/// and the state directory under it.
#[cfg(unix)]
pub const FALLBACK: &str = "HOME";
#[cfg(unix)]
pub const FALLBACK_STATE: &str = ".local/state/azure-double";
#[cfg(windows)]
pub const FALLBACK: &str = "LOCALAPPDATA";
#[cfg(windows)]
pub const FALLBACK_STATE: &str = "azure-double";

/// The separator between directories in `SSL_CERT_DIR`, as OpenSSL reads it.
#[cfg(unix)]
pub const SEPARATOR: char = ':';
#[cfg(windows)]
pub const SEPARATOR: char = ';';

/// A directory name with the characters the shell quotes.
#[cfg(unix)]
pub const AWKWARD_NAME: &str = "it's $HOME `here`";
#[cfg(windows)]
pub const AWKWARD_NAME: &str = "it's \u{2019}$HOME `here`";

/// The line `azure-double certificate env` prints to set `name` to `value`.
#[cfg(unix)]
pub fn setting(name: &str, value: &str) -> String {
    format!("export {name}='{}'\n", value.replace('\'', "'\\''"))
}

/// The line `azure-double certificate env` prints to set `name` to `value`. PowerShell ends a
/// single-quoted string at any of the quotation marks it treats as `'`.
#[cfg(windows)]
pub fn setting(name: &str, value: &str) -> String {
    let mut quoted = String::new();
    for character in value.chars() {
        if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
            quoted.push(character);
        }
        quoted.push(character);
    }
    format!("$env:{name} = '{quoted}'\n")
}

/// The value the shell sees for each variable after it runs `script`.
pub fn evaluated(script: &str, names: &[&str]) -> Vec<String> {
    let mut command = shell(script, names);
    let output = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("the shell starts");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr, "", "the shell reported an error");
    assert!(output.status.success(), "the shell failed");
    String::from_utf8(output.stdout)
        .expect("UTF-8 output")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[cfg(unix)]
fn shell(script: &str, names: &[&str]) -> Command {
    use std::fmt::Write as _;

    let mut full = format!("{script}\n");
    for name in names {
        writeln!(full, "printf '%s\\n' \"${name}\"").expect("a String accepts text");
    }
    let mut command = Command::new("sh");
    command.args(["-c", &full]).env_clear();
    command
}

/// Windows PowerShell, which every Windows system has, runs `script` passed in UTF-16 so no
/// console code page changes it.
#[cfg(windows)]
fn shell(script: &str, names: &[&str]) -> Command {
    use std::fmt::Write as _;

    use base64::Engine as _;

    let mut full =
        format!("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n{script}\n");
    for name in names {
        writeln!(full, "[Console]::Out.WriteLine($env:{name})").expect("a String accepts text");
    }
    let bytes: Vec<u8> = full.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut command = Command::new("powershell");
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
        ])
        .arg(base64::engine::general_purpose::STANDARD.encode(bytes));
    command
}

/// Lets every user change the entries of `directory`.
#[cfg(unix)]
pub fn let_others_change(directory: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o777)).expect("mode 0777");
}

/// Lets every user change the entries of `directory`.
#[cfg(windows)]
pub fn let_others_change(directory: &Path) {
    let output = Command::new("icacls")
        .arg(directory)
        .args(["/grant", "*S-1-1-0:(OI)(CI)(M)"])
        .output()
        .expect("icacls runs");
    assert!(output.status.success(), "icacls: {output:?}");
}

/// Lets the owner remove `path` and everything in it.
pub fn make_removable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .expect("the old test directory's mode can change");
    }
    #[cfg(windows)]
    let _ = path;
}
