//! Observe two isolated CI runs of the `fmt` and `doc` steps from a third worktree on the engine host.

use std::io::{self, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

#[test]
fn hermetic_concurrent_worktrees() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sentinel = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = sentinel.local_addr().unwrap();
    let status = Command::new("bash")
        .arg(root.join("xtask/tests/support/concurrent.sh"))
        .arg(address.port().to_string())
        .env("XTASK", env!("CARGO_BIN_EXE_xtask"))
        .current_dir(root)
        .status()
        .expect("start the engine-host observer");
    let conflict = TcpListener::bind(address).unwrap_err();
    writeln!(
        io::stdout().lock(),
        "Sentinel listener {address}: {conflict}"
    )
    .unwrap();
    assert_eq!(conflict.kind(), io::ErrorKind::AddrInUse);
    assert_eq!(sentinel.local_addr().unwrap(), address);
    assert!(status.success(), "observer: {status}");
}
