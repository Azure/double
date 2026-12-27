//! Engine settings the engine tests share. Each check these tests run that starts a container
//! reads its containers' default capabilities from a containers.conf file that
//! `CONTAINERS_CONF_OVERRIDE` names. Podman loads that file after its other containers.conf files,
//! so the engine host's own default capability setting doesn't change the capabilities the
//! containers start with, and no test changes the host's settings.

use std::fs;
use std::path::PathBuf;

#[path = "../../../../../xtask/tests/support/scratch.rs"]
mod scratch;
pub(crate) use scratch::Scratch;

/// Podman's default capabilities.
pub const DEFAULTS: [&str; 11] = [
    "CHOWN",
    "DAC_OVERRIDE",
    "FOWNER",
    "FSETID",
    "KILL",
    "NET_BIND_SERVICE",
    "SETFCAP",
    "SETGID",
    "SETPCAP",
    "SETUID",
    "SYS_CHROOT",
];

/// Writes a containers.conf file into `scratch` that sets the engine's default capabilities to
/// `capabilities`, and returns its path. The caller keeps `scratch` until every check that reads
/// the file has ended.
pub fn settings(scratch: &Scratch, capabilities: &[&str]) -> PathBuf {
    let path = scratch.path("containers.conf");
    let list: Vec<String> = capabilities.iter().map(|c| format!("\"{c}\"")).collect();
    let text = format!(
        "[containers]\ndefault_capabilities = [{}]\n",
        list.join(", ")
    );
    fs::write(&path, text).expect("write the engine settings");
    path
}

/// The engine settings with Podman's default capabilities, which every check in a test that
/// expects acceptance runs with.
pub fn defaults(scratch: &Scratch) -> PathBuf {
    settings(scratch, &DEFAULTS)
}
