use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;

pub(super) struct Listener {
    address: String,
    inode: String,
}

/// Finds the live sockets the subprocess holds, and requires one on each advertised IPv4 port.
pub(super) fn owned_by(pid: u32, ports: &[u16]) -> Vec<Listener> {
    let mut inodes = BTreeSet::new();
    for entry in fs::read_dir(format!("/proc/{pid}/fd")).expect("read the server's descriptors") {
        let target = match fs::read_link(entry.expect("read a descriptor entry").path()) {
            Ok(target) => target,
            // A descriptor unrelated to the listeners can close between listing and reading it.
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => panic!("read a server descriptor: {error}"),
        };
        if let Some(inode) = target
            .to_str()
            .and_then(|link| link.strip_prefix("socket:[")?.strip_suffix(']'))
        {
            inodes.insert(inode.to_owned());
        }
    }

    let owned: Vec<_> = listening()
        .into_iter()
        .filter(|listener| inodes.contains(&listener.inode))
        .collect();
    for port in ports {
        let address = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
        assert!(
            owned.iter().any(|listener| listener.address == address),
            "the server listens on 127.0.0.1:{port} before SIGINT"
        );
    }
    owned
}

/// A different socket can take the same address once the original listener closes.
pub(super) fn assert_released(owned: &[Listener]) {
    let current = listening();
    for listener in owned {
        assert!(
            !current.iter().any(|entry| entry.inode == listener.inode),
            "server socket {} at {} is still listening after exit",
            listener.inode,
            listener.address
        );
    }
}

fn listening() -> Vec<Listener> {
    let mut listeners = Vec::new();
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let table = match fs::read_to_string(path) {
            Ok(table) => table,
            Err(error) if path.ends_with("tcp6") && error.kind() == ErrorKind::NotFound => continue,
            Err(error) => panic!("read {path}: {error}"),
        };
        for line in table.lines().skip(1) {
            let columns: Vec<_> = line.split_whitespace().collect();
            if columns[3] == "0A" {
                listeners.push(Listener {
                    address: columns[1].to_owned(),
                    inode: columns[9].to_owned(),
                });
            }
        }
    }
    listeners
}
