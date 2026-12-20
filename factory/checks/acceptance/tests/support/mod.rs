//! Engine settings the engine tests share. Each check these tests run that starts a container
//! reads its containers' default capabilities from a containers.conf file that
//! `CONTAINERS_CONF_OVERRIDE` names. Podman loads that file after its other containers.conf files,
//! so the engine host's own default capability setting doesn't change the capabilities the
//! containers start with, and no test changes the host's settings.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Numbers each write, so concurrent tests never write the same temporary file.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// A containers.conf file, one per test process and `name`, that sets the engine's default
/// capabilities to `capabilities`. Each call writes a file of its own and renames it into
/// place, so a check that another test started reads either the whole earlier file or the whole
/// new one, and both hold the same text.
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
pub fn settings(name: &str, capabilities: &[&str]) -> PathBuf {
    let directory = env::temp_dir();
    let process = std::process::id();
    let path = directory.join(format!("acceptance-engine-{process}-{name}.conf"));
    let write = WRITES.fetch_add(1, Ordering::Relaxed);
    let written = directory.join(format!("acceptance-engine-{process}-{name}.{write}"));
    let list: Vec<String> = capabilities.iter().map(|c| format!("\"{c}\"")).collect();
    let text = format!(
        "[containers]\ndefault_capabilities = [{}]\n",
        list.join(", ")
    );
    fs::write(&written, text).expect("write the engine settings");
    fs::rename(&written, &path).expect("place the engine settings");
    path
}

/// The engine settings with Podman's default capabilities, which every check in a test that
/// expects acceptance runs with.
pub fn defaults() -> PathBuf {
    settings("defaults", &DEFAULTS)
}
