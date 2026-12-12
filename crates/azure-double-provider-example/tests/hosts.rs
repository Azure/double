//! Runs `azure-double hosts` against hosts files in a scratch directory, never against the
//! system's own.
//!
//! Each test starts the `azure-double-example` executable. Its example provider gives each item
//! the host name `<item>.example.test` on the Key Vault listener, the way Key Vault gives each
//! vault its own host name, so the names an instance lists change when its items do.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double-example");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);

/// A Linux hosts file: entries the distribution ships, one a person added with a comment after
/// it, and no line ending after the last line.
const LINUX_HOSTS: &[u8] = b"# Loopback entries; do not change.\n\
127.0.0.1   localhost localhost.localdomain\n\
::1         localhost localhost.localdomain\n\
10.0.0.5    build-server # added by hand";

/// A Windows hosts file: a UTF-8 byte order mark, CRLF line endings, a tab, and a line ending
/// after the last line.
const WINDOWS_HOSTS: &[u8] = b"\xEF\xBB\xBF# Copyright (c) 1993-2009 Microsoft Corp.\r\n\
#\r\n\
#\t127.0.0.1       localhost\r\n\
10.0.0.5\tbuild-server\r\n";

/// The entries of [`LINUX_HOSTS`], as a resolver reads them.
const LINUX_ENTRIES: [(&str, &str); 5] = [
    ("127.0.0.1", "localhost"),
    ("127.0.0.1", "localhost.localdomain"),
    ("::1", "localhost"),
    ("::1", "localhost.localdomain"),
    ("10.0.0.5", "build-server"),
];

/// `apply` shows the change, then appends an entry for each item's host name and leaves every
/// existing byte where it was, even after a last line without a line ending. `remove` then gives
/// back the original file, byte for byte.
#[test]
fn apply_writes_each_name_and_keeps_every_existing_byte() {
    let server = Server::start();
    server.set_item("alpha");
    server.set_item("beta");
    let file = Scratch::new("apply").file("hosts", LINUX_HOSTS);

    let applied = server.hosts(&["apply"], &file);
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    let stdout = String::from_utf8_lossy(&applied.stdout);
    for line in [
        "+ 127.0.0.1 alpha.example.test",
        "+ 127.0.0.1 beta.example.test",
    ] {
        assert!(
            stdout.lines().any(|shown| shown.trim() == line),
            "apply shows {line:?}: {stdout}"
        );
    }
    let written = fs::read(&file).expect("the hosts file is readable");
    assert!(
        written.starts_with(LINUX_HOSTS),
        "every existing byte stays in place:\n{}",
        String::from_utf8_lossy(&written)
    );
    let expected: Vec<(String, String)> = LINUX_ENTRIES
        .into_iter()
        .chain([
            ("127.0.0.1", "alpha.example.test"),
            ("127.0.0.1", "beta.example.test"),
        ])
        .map(|(address, name)| (address.to_owned(), name.to_owned()))
        .collect();
    assert_eq!(entries(&written), expected);

    let removed = server.hosts(&["remove"], &file);
    assert_eq!(removed.status.code(), Some(0), "{}", report(&removed));
    assert_eq!(
        fs::read(&file).expect("the hosts file is readable"),
        LINUX_HOSTS,
        "remove restores the file byte for byte"
    );
}

/// A second `apply` with the same names finds nothing to change, says so, and doesn't write the
/// file. `show` never writes it.
#[test]
fn apply_twice_changes_nothing_the_second_time() {
    let server = Server::start();
    server.set_item("alpha");
    let file = Scratch::new("twice").file("hosts", WINDOWS_HOSTS);
    let first = server.hosts(&["apply"], &file);
    assert_eq!(first.status.code(), Some(0), "{}", report(&first));
    let written = fs::read(&file).expect("the hosts file is readable");
    let modified = fs::metadata(&file)
        .and_then(|metadata| metadata.modified())
        .expect("the file has a modification time");

    for args in [&["apply"][..], &["show"]] {
        let again = server.hosts(args, &file);
        assert_eq!(again.status.code(), Some(0), "{}", report(&again));
        let stdout = String::from_utf8_lossy(&again.stdout);
        assert!(
            !stdout.lines().any(|line| line.starts_with(['+', '-'])),
            "{args:?} shows no change: {stdout}"
        );
        assert_eq!(fs::read(&file).expect("readable"), written, "{args:?}");
        assert_eq!(
            fs::metadata(&file)
                .and_then(|metadata| metadata.modified())
                .expect("the file has a modification time"),
            modified,
            "{args:?} doesn't write the file"
        );
    }
}

/// The names follow the items, as vault names follow the vaults: each `apply` adds the name of an
/// item created since the last one and removes the name of an item deleted since. Once no item is
/// left, the file is the original again.
#[test]
fn names_follow_the_items_that_exist() {
    let server = Server::start();
    let alpha = server.set_item("alpha");
    let file = Scratch::new("follow").file("hosts", LINUX_HOSTS);
    let ours = |file: &Path| -> Vec<String> {
        let written = fs::read(file).expect("the hosts file is readable");
        entries(&written)
            .into_iter()
            .filter(|(_, name)| name.ends_with(".example.test"))
            .map(|(address, name)| format!("{address} {name}"))
            .collect()
    };
    let apply = |file: &Path| {
        let applied = server.hosts(&["apply"], file);
        assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
        applied
    };

    apply(&file);
    assert_eq!(ours(&file), ["127.0.0.1 alpha.example.test"]);

    let gamma = server.set_item("gamma");
    apply(&file);
    assert_eq!(
        ours(&file),
        [
            "127.0.0.1 alpha.example.test",
            "127.0.0.1 gamma.example.test"
        ]
    );

    server.delete_item("gamma", &gamma);
    let applied = apply(&file);
    let stdout = String::from_utf8_lossy(&applied.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line.trim() == "- 127.0.0.1 gamma.example.test"),
        "apply shows the removed entry: {stdout}"
    );
    assert_eq!(ours(&file), ["127.0.0.1 alpha.example.test"]);

    server.delete_item("alpha", &alpha);
    apply(&file);
    assert_eq!(
        fs::read(&file).expect("the hosts file is readable"),
        LINUX_HOSTS,
        "with no names left, apply restores the file byte for byte"
    );
}

/// `remove` restores a Windows file with a byte order mark and CRLF line endings, a Linux file
/// without a line ending after its last line, and an empty file, byte for byte. The entries it
/// adds to a CRLF file end in CRLF too. A second `remove` finds nothing to remove.
#[test]
fn remove_restores_every_byte() {
    let server = Server::start();
    server.set_item("alpha");
    let scratch = Scratch::new("remove");
    for (name, original) in [
        ("windows", WINDOWS_HOSTS),
        ("linux", LINUX_HOSTS),
        ("empty", &b""[..]),
    ] {
        let file = scratch.file(name, original);
        let applied = server.hosts(&["apply"], &file);
        assert_eq!(
            applied.status.code(),
            Some(0),
            "{name}: {}",
            report(&applied)
        );
        let written = fs::read(&file).expect("the hosts file is readable");
        assert!(
            entries(&written).contains(&("127.0.0.1".to_owned(), "alpha.example.test".to_owned())),
            "{name}: {}",
            String::from_utf8_lossy(&written)
        );
        if original.windows(2).any(|pair| pair == b"\r\n") {
            let bare = written
                .iter()
                .enumerate()
                .any(|(index, byte)| *byte == b'\n' && (index == 0 || written[index - 1] != b'\r'));
            assert!(!bare, "{name}: every line ends in CRLF");
        }

        for _ in 0..2 {
            let removed = server.hosts(&["remove"], &file);
            assert_eq!(
                removed.status.code(),
                Some(0),
                "{name}: {}",
                report(&removed)
            );
            assert_eq!(
                fs::read(&file).expect("the hosts file is readable"),
                original,
                "{name}: remove restores the file byte for byte"
            );
        }
    }
}

/// Without permission to write the file, `apply` still shows the change it would make, then
/// changes nothing and says which command to run with the needed privilege. On Linux the test
/// runs the command as an unprivileged user when it runs as root, because root can write a
/// read-only file.
#[test]
fn a_file_it_cannot_write_is_left_alone() {
    let server = Server::start();
    server.set_item("alpha");
    let file = Scratch::new("refused").file("hosts", LINUX_HOSTS);
    let mut permissions = fs::metadata(&file).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).expect("the file is made read-only");

    let mut command = Command::new(BIN);
    command
        .args(["hosts", "apply", "--portal", server.portal()])
        .arg("--hosts-file")
        .arg(&file)
        .stdin(Stdio::null());
    as_unprivileged_user(&mut command);
    let refused = command.output().expect("azure-double-example starts");

    let mut permissions = fs::metadata(&file).expect("metadata").permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "the test gives back the write permission it took away, so the file can be removed"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).expect("the file is made writable again");

    assert_eq!(refused.status.code(), Some(1), "{}", report(&refused));
    assert_eq!(fs::read(&file).expect("readable"), LINUX_HOSTS);
    let stdout = String::from_utf8_lossy(&refused.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line.trim() == "+ 127.0.0.1 alpha.example.test"),
        "the change is shown before the refusal: {stdout}"
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains(&*file.to_string_lossy()), "{stderr}");
    assert!(stderr.contains("hosts apply"), "{stderr}");
    let privilege = if cfg!(windows) {
        "Run as administrator"
    } else {
        "sudo "
    };
    assert!(stderr.contains(privilege), "{stderr}");
}

/// The command writes only what a hosts file entry for Azure Double needs: a loopback address and
/// a DNS host name. A program that answers at the portal address with anything else, such as a
/// public address for a Microsoft sign-in name, or a name with a line break that would add an
/// entry of its own, changes nothing.
#[test]
fn only_loopback_addresses_and_host_names_are_written() {
    let scratch = Scratch::new("checked");
    for listed in [
        json!([{ "name": "login.microsoftonline.com", "address": "203.0.113.7", "host": "authority" }]),
        json!([{ "name": "evil.test\n203.0.113.7 login.microsoftonline.com", "address": "127.0.0.1", "host": "authority" }]),
        json!([{ "name": "graph.microsoft.com", "address": "localhost", "host": "graph" }]),
    ] {
        let file = scratch.file("hosts", LINUX_HOSTS);
        let portal = answer_once(&listed);
        let output = Command::new(BIN)
            .args(["hosts", "apply", "--portal", &portal])
            .arg("--hosts-file")
            .arg(&file)
            .stdin(Stdio::null())
            .output()
            .expect("azure-double-example starts");
        assert_eq!(
            output.status.code(),
            Some(1),
            "{listed}: {}",
            report(&output)
        );
        assert_eq!(
            fs::read(&file).expect("readable"),
            LINUX_HOSTS,
            "{listed} changes nothing"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("InvalidHostEntry: "),
            "{listed}: {stderr}"
        );
    }
}

/// The generated `host name list` command prints the API's answer, and `hosts show` plans an
/// entry for each name it lists, with the same address.
#[test]
fn the_command_the_api_and_the_plan_list_the_same_names() {
    let server = Server::start();
    server.set_item("alpha");
    server.set_item("beta");
    let api = get_json(server.port(), "/api/management/host-names");
    assert_eq!(
        api,
        json!([
            { "name": "alpha.example.test", "address": "127.0.0.1", "host": "keyVault" },
            { "name": "beta.example.test", "address": "127.0.0.1", "host": "keyVault" },
        ])
    );
    let listed = server.run(&["host", "name", "list", "--output", "json"]);
    assert_eq!(listed.status.code(), Some(0), "{}", report(&listed));
    let listed: Value = serde_json::from_slice(&listed.stdout).expect("JSON");
    assert_eq!(listed, api);

    let file = Scratch::new("parity").file("hosts", LINUX_HOSTS);
    let shown = server.hosts(&["show", "--output", "json"], &file);
    assert_eq!(shown.status.code(), Some(0), "{}", report(&shown));
    let shown: Value = serde_json::from_slice(&shown.stdout).expect("JSON");
    let planned: Vec<Value> = api
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| json!({ "address": entry["address"], "name": entry["name"] }))
        .collect();
    assert_eq!(shown["entries"], Value::Array(planned.clone()));
    assert_eq!(shown["added"], Value::Array(planned));
    assert_eq!(shown["removed"], json!([]));
    assert_eq!(shown["written"], json!(false));
    assert_eq!(fs::read(&file).expect("readable"), LINUX_HOSTS);
}

/// Reads a hosts file the way a resolver does: on each line, the text before any `#` is an
/// address followed by host names.
fn entries(file: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(file);
    let text = text.trim_start_matches('\u{feff}');
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or_default();
        let mut words = line.split_whitespace();
        let Some(address) = words.next() else {
            continue;
        };
        found.extend(words.map(|name| (address.to_owned(), name.to_owned())));
    }
    found
}

/// Runs a command as user 65534 when the test runs as root on Linux, where root can write a
/// read-only file. As any other user, the file's mode refuses the write.
#[cfg(unix)]
fn as_unprivileged_user(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;

    let id = Command::new("id").arg("-u").output().expect("id starts");
    if String::from_utf8_lossy(&id.stdout).trim() == "0" {
        command.uid(65534).gid(65534);
    }
}

/// On Windows, the read-only attribute refuses the write even to an administrator.
#[cfg(not(unix))]
fn as_unprivileged_user(_command: &mut Command) {}

/// Answers one request on a new loopback port with `listed` as a management list, and returns
/// the port's address for `--portal`.
fn answer_once(listed: &Value) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = listener.local_addr().expect("an address").port();
    let body = listed.to_string();
    thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut reader = BufReader::new(&stream);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
            line.clear();
        }
        let mut stream = &stream;
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    format!("http://127.0.0.1:{port}/")
}

/// Sends a GET to the management API on `port` and reads the JSON answer.
fn get_json(port: u16, path: &str) -> Value {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the portal accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    )
    .expect("the request is sent");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("an answer");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a header block");
    assert!(
        response.starts_with(b"HTTP/1.1 200 "),
        "{}",
        String::from_utf8_lossy(&response)
    );
    serde_json::from_slice(&response[end + 4..]).expect("a JSON body")
}

fn report(output: &Output) -> String {
    format!(
        "status {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// A directory for one test's files, emptied when the test starts.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("hosts-{test}"));
        if path.exists() {
            fs::remove_dir_all(&path).expect("the old scratch directory is removable");
        }
        fs::create_dir_all(&path).expect("the scratch directory is created");
        Self(path)
    }

    /// Writes a file named `name` with `bytes` and returns its path.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).expect("the file is written");
        path
    }
}

/// An instance started by a test, with the JSON object from its first line. Dropping it kills
/// and reaps the process.
struct Server {
    child: Child,
    ready: Value,
}

impl Server {
    fn start() -> Self {
        let mut args = vec!["start"];
        for option in [
            "--portal-port",
            "--resource-manager-port",
            "--authority-port",
            "--graph-port",
            "--key-vault-port",
        ] {
            args.extend([option, "0"]);
        }
        args.extend(["--output", "json"]);
        let mut child = Command::new(BIN)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double-example starts");
        let stdout = child.stdout.take().expect("standard output is piped");
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!("the server printed no first line ({other:?}); standard error: {stderr}");
            }
        };
        let ready = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self { child, ready }
    }

    fn portal(&self) -> &str {
        self.ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal endpoint")
    }

    fn port(&self) -> u16 {
        self.portal()
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{} is http://127.0.0.1:<port>/", self.portal()))
    }

    /// Runs a command against this instance.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .args(["--portal", self.portal()])
            .stdin(Stdio::null())
            .output()
            .expect("azure-double-example starts")
    }

    /// Runs `azure-double hosts <args>` against this instance and the hosts file `file`.
    fn hosts(&self, args: &[&str], file: &Path) -> Output {
        let mut command = Command::new(BIN);
        command.arg("hosts").args(args);
        if args.first() != Some(&"remove") {
            command.args(["--portal", self.portal()]);
        }
        command
            .arg("--hosts-file")
            .arg(file)
            .stdin(Stdio::null())
            .output()
            .expect("azure-double-example starts")
    }

    /// Creates the item `name` and returns its version.
    fn set_item(&self, name: &str) -> String {
        let set = self.run(&[
            "example", "item", "set", "--name", name, "--value", "blue", "--output", "json",
        ]);
        assert_eq!(set.status.code(), Some(0), "{}", report(&set));
        let item: Value = serde_json::from_slice(&set.stdout).expect("JSON");
        item["etag"]
            .as_str()
            .expect("the item has a version")
            .to_owned()
    }

    fn delete_item(&self, name: &str, version: &str) {
        let deleted = self.run(&[
            "example",
            "item",
            "delete",
            "--name",
            name,
            "--if-match",
            version,
        ]);
        assert_eq!(deleted.status.code(), Some(0), "{}", report(&deleted));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
