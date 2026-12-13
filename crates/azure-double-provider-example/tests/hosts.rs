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

/// `apply` writes names that it read from whatever answers at the portal address, so it shows
/// them and asks first. Any answer but `y` or `yes`, or no answer, leaves the file as it was.
/// After a `yes`, it writes the block and names the command that takes it out again.
#[test]
fn apply_asks_before_it_writes() {
    let server = Server::start();
    server.set_item("alpha");
    let file = Scratch::new("asks").file("hosts", LINUX_HOSTS);

    for answer in ["no\n", ""] {
        let declined = server.hosts_answered(&["apply"], &file, answer);
        assert_eq!(declined.status.code(), Some(1), "{}", report(&declined));
        assert_eq!(
            fs::read(&file).expect("readable"),
            LINUX_HOSTS,
            "{answer:?}"
        );
        let stdout = String::from_utf8_lossy(&declined.stdout);
        assert!(
            stdout
                .lines()
                .any(|line| line.trim() == "+ 127.0.0.1 alpha.example.test"),
            "the names are shown before the question: {stdout}"
        );
        let stderr = String::from_utf8_lossy(&declined.stderr);
        assert!(stderr.contains("Nothing changed"), "{stderr}");
        assert!(stderr.contains("--yes"), "{stderr}");
    }

    let applied = server.hosts_answered(&["apply"], &file, "yes\n");
    assert_eq!(applied.status.code(), Some(0), "{}", report(&applied));
    assert!(
        entries(&fs::read(&file).expect("readable"))
            .contains(&("127.0.0.1".to_owned(), "alpha.example.test".to_owned())),
        "the block is written after yes"
    );
    let stdout = String::from_utf8_lossy(&applied.stdout);
    assert!(
        stdout.contains("To undo it, run 'azure-double hosts remove'"),
        "{stdout}"
    );
}

/// With `--output json`, a script can't answer a question, so `apply` asks for `--yes` instead
/// and changes nothing.
#[test]
fn apply_for_a_script_needs_yes() {
    let server = Server::start();
    server.set_item("alpha");
    let file = Scratch::new("json-yes").file("hosts", LINUX_HOSTS);

    let refused = server
        .hosts_command(&["apply", "--output", "json"], &file)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example starts");
    assert_eq!(refused.status.code(), Some(2), "{}", report(&refused));
    assert_eq!(fs::read(&file).expect("readable"), LINUX_HOSTS);
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("--yes"), "{stderr}");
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
/// read-only file. On Windows, the read-only attribute refuses the write even to an
/// administrator, so the command says to clear it first.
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
        .args(["hosts", "apply", "--yes", "--portal", server.portal()])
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
    if cfg!(windows) {
        let clear = format!("attrib -r '{}'; & ", file.display());
        assert!(stderr.contains(&clear), "{stderr}");
    } else {
        assert!(stderr.contains("Run: sudo "), "{stderr}");
    }
}

/// The command writes only what a hosts file entry for Azure Double needs: a loopback address and
/// a DNS host name, for a listener on a real port. A program that answers at the portal address
/// with anything else, such as a public address for a Microsoft sign-in name, a name with a line
/// break that would add an entry of its own, or port 0, changes nothing. An address that isn't
/// a loopback address is what Azure Double lists after `start --bind` with no loopback address,
/// so that refusal names the `--bind` to add; the others ask for the right portal.
#[test]
fn only_loopback_addresses_and_host_names_are_written() {
    let scratch = Scratch::new("checked");
    for (listed, advice) in [
        (
            json!([{ "name": "login.microsoftonline.com", "address": "203.0.113.7", "port": 443, "host": "authority" }]),
            "--bind 127.0.0.1",
        ),
        (
            json!([{ "name": "evil.test\n203.0.113.7 login.microsoftonline.com", "address": "127.0.0.1", "port": 443, "host": "authority" }]),
            "Pass --portal",
        ),
        (
            json!([{ "name": "graph.microsoft.com", "address": "localhost", "port": 443, "host": "graph" }]),
            "Pass --portal",
        ),
        (
            json!([{ "name": "graph.microsoft.com", "address": "127.0.0.1", "port": 0, "host": "graph" }]),
            "Pass --portal",
        ),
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
        assert!(stderr.contains(advice), "{listed}: {stderr}");
    }
}

/// The generated `host name list` command prints the API's answer, with the port of the listener
/// that answers at each name, and `hosts show` plans an entry for each name it lists, with the
/// same address. The listeners use ports above 1024, so on Linux `show` plans no port permission.
#[test]
fn the_command_the_api_and_the_plan_list_the_same_names() {
    let server = Server::start();
    server.set_item("alpha");
    server.set_item("beta");
    let vaults = server.ready["hosts"]
        .as_array()
        .and_then(|hosts| hosts.iter().find(|host| host["service"] == "keyVault"))
        .map(|host| host["port"].clone())
        .expect("a Key Vault listener");
    let api = get_json(server.port(), "/api/management/host-names");
    assert_eq!(
        api,
        json!([
            { "name": "alpha.example.test", "address": "127.0.0.1", "port": vaults, "host": "keyVault" },
            { "name": "beta.example.test", "address": "127.0.0.1", "port": vaults, "host": "keyVault" },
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
    assert_eq!(shown["answered"], json!(true));
    assert_eq!(
        shown.get("port_permission"),
        Some(&port_permission("", "")),
        "{shown}"
    );
    assert_eq!(fs::read(&file).expect("readable"), LINUX_HOSTS);
}

/// Before the first start, no Azure Double answers to list its names. On Linux, `show` then plans
/// the setup an installer offers: entries for the host names that released clients have built in
/// for Azure Resource Manager, the sign-in authority, and Microsoft Graph, in the order a running
/// instance lists them, and the permission to listen on ports below 1024, which Linux gives a
/// program file as the capability `cap_net_bind_service`. It prints the same JSON object as when
/// an instance answers, with `answered` set to `false`, and changes nothing. Other systems need
/// no such permission, and this build serves HTTPS on Linux only, so there `show` says to start
/// Azure Double and exits with status 1.
#[test]
fn before_the_first_start_show_plans_the_built_in_names_and_the_port_permission() {
    let portal = unused_portal();
    let file = Scratch::new("first-start").file("hosts", LINUX_HOSTS);
    let show = |json: bool| {
        let mut command = Command::new(BIN);
        command
            .args(["hosts", "show", "--portal", &portal])
            .arg("--hosts-file")
            .arg(&file)
            .stdin(Stdio::null());
        if json {
            command.args(["--output", "json"]);
        }
        command.output().expect("azure-double-example starts")
    };

    let shown = show(true);
    let text = show(false);
    assert_eq!(fs::read(&file).expect("readable"), LINUX_HOSTS);
    if cfg!(target_os = "linux") {
        assert_eq!(shown.status.code(), Some(0), "{}", report(&shown));
        let shown: Value = serde_json::from_slice(&shown.stdout).expect("JSON");
        let planned = json!([
            { "address": "127.0.0.1", "name": "management.azure.com" },
            { "address": "127.0.0.1", "name": "login.microsoftonline.com" },
            { "address": "127.0.0.1", "name": "graph.microsoft.com" },
        ]);
        let mut members: Vec<&str> = shown
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        members.sort_unstable();
        assert_eq!(
            members,
            [
                "added",
                "answered",
                "conflicts",
                "entries",
                "file",
                "port_permission",
                "removed",
                "written"
            ],
            "the same members as when an instance answers: {shown}"
        );
        assert_eq!(shown["answered"], json!(false), "{shown}");
        assert_eq!(shown["entries"], planned, "{shown}");
        assert_eq!(shown["added"], planned, "{shown}");
        assert_eq!(shown["removed"], json!([]), "{shown}");
        assert_eq!(shown["written"], json!(false), "{shown}");
        assert_eq!(
            shown["port_permission"],
            port_permission("", "cap_net_bind_service=ep")
        );

        assert_eq!(text.status.code(), Some(0), "{}", report(&text));
        let stdout = String::from_utf8_lossy(&text.stdout);
        for line in [
            "+ 127.0.0.1 management.azure.com",
            "+ 127.0.0.1 login.microsoftonline.com",
            "+ 127.0.0.1 graph.microsoft.com",
        ] {
            assert!(
                stdout.lines().any(|shown| shown.trim_end() == line),
                "show plans {line:?}: {stdout}"
            );
        }
        assert!(
            stdout
                .lines()
                .any(|line| line.starts_with("+ cap_net_bind_service=ep")),
            "{stdout}"
        );
        assert!(
            stdout.contains(&portal) && stdout.contains("This only shows the change."),
            "{stdout}"
        );
    } else {
        assert_eq!(shown.status.code(), Some(1), "{}", report(&shown));
        let stderr = String::from_utf8_lossy(&text.stderr);
        assert!(stderr.starts_with("Unreachable: "), "{stderr}");
        assert!(stderr.contains("azure-double start"), "{stderr}");
    }
}

/// Without an answer, the command can't tell whether a name in the block is stale, such as a
/// vault's, so before the first start `show` keeps each entry the block holds, in its order, adds
/// the built-in names it lacks after them, and plans to remove none.
#[cfg(target_os = "linux")]
#[test]
fn before_the_first_start_show_keeps_the_names_in_the_block() {
    let hosts: &[u8] = b"127.0.0.1 localhost\n\
# BEGIN azure-double hosts\n\
127.0.0.1 login.microsoftonline.com\n\
127.0.0.1 graph.microsoft.com\n\
127.0.0.1 contoso.vault.azure.net\n\
# END azure-double hosts\n";
    let file = Scratch::new("first-start-block").file("hosts", hosts);
    let shown = Command::new(BIN)
        .args([
            "hosts",
            "show",
            "--output",
            "json",
            "--portal",
            &unused_portal(),
        ])
        .arg("--hosts-file")
        .arg(&file)
        .stdin(Stdio::null())
        .output()
        .expect("azure-double-example starts");

    assert_eq!(shown.status.code(), Some(0), "{}", report(&shown));
    let shown: Value = serde_json::from_slice(&shown.stdout).expect("JSON");
    assert_eq!(shown["answered"], json!(false), "{shown}");
    assert_eq!(
        shown["entries"],
        json!([
            { "address": "127.0.0.1", "name": "login.microsoftonline.com" },
            { "address": "127.0.0.1", "name": "graph.microsoft.com" },
            { "address": "127.0.0.1", "name": "contoso.vault.azure.net" },
            { "address": "127.0.0.1", "name": "management.azure.com" },
        ]),
        "{shown}"
    );
    assert_eq!(
        shown["added"],
        json!([{ "address": "127.0.0.1", "name": "management.azure.com" }]),
        "{shown}"
    );
    assert_eq!(shown["removed"], json!([]), "{shown}");
    assert_eq!(fs::read(&file).expect("readable"), hosts);
}

/// Hands out ports nothing listens on ([`unused_portal`]) from a block the OS never gives out on
/// its own, so they can never be the port [`answer_once`] gets from `bind(("127.0.0.1", 0))`.
///
/// `unused_portal` used to bind port 0, read the port the OS chose, and drop the listener so the
/// command under test would find nothing there. In the gap between that drop and the command's
/// connect attempt, nothing stopped the OS from handing the very same port straight back out to
/// another `bind(("127.0.0.1", 0))` call; `answer_once`, run by another test in this file's thread
/// pool, makes exactly that call. When it won the race, the command connected to `answer_once`'s
/// listener instead of finding the port unused, and got `NoAnswer` where the test expects
/// `Unreachable`.
///
/// Ports below 49152 that aren't a well-known service's are IANA's registered range, but the
/// range bind(0) actually draws from starts lower on some platforms: Linux's default,
/// `/proc/sys/net/ipv4/ip_local_port_range`, is 32768-60999; Windows's and macOS's dynamic range is
/// 49152-65535. 20000-29999, below all three, is never handed out by any of them. This counter
/// hands out distinct ports from that block for the life of the process without repeating one, so
/// two `unused_portal` calls can't collide with each other, and no `bind(0)` call anywhere in the
/// binary can be handed one of them: ownership of the block is exclusive by construction, so
/// nothing needs to take a lock to keep the two apart.
static NEXT_UNUSED_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(20_000);

/// The portal address of a port nothing listens on, as before the first start.
fn unused_portal() -> String {
    let port = NEXT_UNUSED_PORT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Confirm the port is actually free (an earlier run's process could in principle still be
    // holding it, however briefly) and release it immediately: nothing else in this binary will
    // ever be handed this exact port number afterwards, for the reasons above.
    drop(
        TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|error| {
            panic!(
                "port {port}, reserved for this process alone, is somehow already in use: {error}"
            )
        }),
    );
    format!("http://127.0.0.1:{port}/")
}

/// Two `unused_portal` calls, even run concurrently from different threads, never get the same
/// port, and never get one `answer_once`'s `bind(("127.0.0.1", 0))` could be handed.
#[test]
fn unused_portal_never_collides_with_answer_once_or_itself() {
    let from_threads: Vec<u16> = thread::scope(|scope| {
        (0..8)
            .map(|_| scope.spawn(unused_portal))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|handle| {
                let portal = handle.join().expect("the thread finishes");
                portal
                    .trim_start_matches("http://127.0.0.1:")
                    .trim_end_matches('/')
                    .parse()
                    .expect("a port number")
            })
            .collect()
    });
    let mut sorted = from_threads.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        from_threads.len(),
        "unused_portal handed out the same port twice: {from_threads:?}"
    );
    for port in &from_threads {
        assert!(
            *port < 32_768,
            "port {port} is in some platform's bind(0) ephemeral range, so answer_once could be handed it: {from_threads:?}"
        );
    }
    for _ in 0..8 {
        let answered = answer_once(&json!([]));
        let answered_port: u16 = answered
            .trim_start_matches("http://127.0.0.1:")
            .trim_end_matches('/')
            .parse()
            .expect("a port number");
        assert!(
            !from_threads.contains(&answered_port),
            "answer_once was handed a port unused_portal reserved: {answered_port}"
        );
    }
}

/// The `port_permission` member of `hosts --output json`: on Linux, this executable's file
/// capabilities before and after the command, as `getcap` prints them; elsewhere `null`.
fn port_permission(before: &str, after: &str) -> Value {
    if cfg!(target_os = "linux") {
        let program = fs::canonicalize(BIN).expect("the executable exists");
        json!({ "program": program, "before": before, "after": after })
    } else {
        Value::Null
    }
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

    /// Runs `azure-double hosts <args>` against this instance and the hosts file `file`. `apply`
    /// gets `--yes`, as a script passes it.
    fn hosts(&self, args: &[&str], file: &Path) -> Output {
        let mut command = self.hosts_command(args, file);
        if args.first() == Some(&"apply") {
            command.arg("--yes");
        }
        command
            .stdin(Stdio::null())
            .output()
            .expect("azure-double-example starts")
    }

    /// Runs `azure-double hosts <args>` against this instance and the hosts file `file`, with
    /// `answer` on standard input, as a person types it.
    fn hosts_answered(&self, args: &[&str], file: &Path, answer: &str) -> Output {
        let mut child = self
            .hosts_command(args, file)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("azure-double-example starts");
        child
            .stdin
            .take()
            .expect("standard input is piped")
            .write_all(answer.as_bytes())
            .expect("the answer is written");
        child.wait_with_output().expect("the command finishes")
    }

    fn hosts_command(&self, args: &[&str], file: &Path) -> Command {
        let mut command = Command::new(BIN);
        command.arg("hosts").args(args);
        if args.first() != Some(&"remove") {
            command.args(["--portal", self.portal()]);
        }
        command.arg("--hosts-file").arg(file);
        command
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
