//! Runs `azure-double start` with `--seed` or `AZURE_DOUBLE_SEED`, which import each tenant
//! document they name before any listener binds, so the first request to the sign-in authority
//! finds each tenant, and the banner names each tenant and the users who can sign in to it.

#[path = "support/instance.rs"]
mod instance;
#[path = "support/unseeded.rs"]
mod unseeded;

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use instance::{HANG_LIMIT, Instance, send, send_on};
use serde_json::{Value, json};
use socket2::{Domain, Socket, Type};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");

const CONTOSO: &str = "11111111-1111-4111-8111-111111111111";
const FABRIKAM: &str = "22222222-2222-4222-8222-222222222222";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
const CLIENT_PRINCIPAL: &str = "44444444-4444-4444-8444-444444444444";
const DEV: &str = "55555555-5555-4555-8555-555555555555";
/// A disabled user, who can't sign in.
const FORMER: &str = "66666666-6666-4666-8666-666666666666";
/// Microsoft Graph's principal, which hosts the `openid` scope the sign-in asks for.
const GRAPH_PRINCIPAL: &str = "abababab-abab-4bab-8bab-abababababab";
/// The consent that lets the app ask every user for `openid`.
const SIGN_IN_CONSENT: &str = "cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd";
const CALLBACK: &str = "http://127.0.0.1:5381/callback";
/// The S256 challenge of the code verifier in RFC 7636, appendix B.
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const POLL: Duration = Duration::from_millis(10);

/// A fictional tenant document with one user who can sign in and an app to sign in to that every
/// user has consented to for `openid`. It gives each field in the form the tenant stores it, so
/// its import changes nothing.
fn document(tenant: &str, name: &str, domain: &str) -> Value {
    json!({
        "organization": {
            "id": tenant,
            "displayName": name,
            "verifiedDomains": [{ "name": domain, "isDefault": true }],
        },
        "users": [{
            "id": DEV,
            "accountEnabled": true,
            "userType": "Member",
            "displayName": "Dev",
            "userPrincipalName": format!("dev@{domain}"),
            "passwordProfile": { "password": "Fictional-Pass-1!" },
        }],
        "applications": [
            { "id": CLIENT, "appId": CLIENT, "web": { "redirectUris": [CALLBACK] } },
        ],
        "servicePrincipals": [
            { "id": CLIENT_PRINCIPAL, "appId": CLIENT },
            {
                "id": GRAPH_PRINCIPAL,
                "appId": "00000003-0000-0000-c000-000000000000",
                "servicePrincipalNames": ["https://graph.microsoft.com"],
            },
        ],
        "oauth2PermissionGrants": [{
            "id": SIGN_IN_CONSENT,
            "clientId": CLIENT_PRINCIPAL,
            "resourceId": GRAPH_PRINCIPAL,
            "consentType": "AllPrincipals",
            "principalId": null,
            "scope": "openid",
        }],
    })
}

/// An empty folder for the files of the test `test`.
fn folder(test: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("seed-{test}"));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("the folder is created");
    path
}

/// Writes `contents` to the file `name` in `folder` and returns its path as text.
fn write(folder: &Path, name: &str, contents: &str) -> String {
    let path = folder.join(name);
    fs::write(&path, contents).expect("the file is written");
    path.to_str().expect("a UTF-8 path").to_owned()
}

fn contoso(folder: &Path) -> String {
    let text = document(CONTOSO, "Contoso", "contoso.example").to_string();
    write(folder, "contoso.json", &text)
}

fn fabrikam(folder: &Path) -> String {
    let text = document(FABRIKAM, "Fabrikam", "fabrikam.example").to_string();
    write(folder, "fabrikam.json", &text)
}

/// The entry that `--output json` gives in `tenants` for the tenant in [`document`]: its id, its
/// name, its authority address, its one user, who signs in, and no changes, because the tenant
/// holds the document as sent.
fn reported(server: &Instance, tenant: &str, name: &str, domain: &str) -> Value {
    json!({
        "tenant": tenant,
        "displayName": name,
        "authority": format!("{}{tenant}", server.endpoint("authority")),
        "users": [format!("dev@{domain}")],
        "changes": {},
    })
}

/// The offline harness seed that the directory crate's tests import, whose import changes its
/// certificate and its member addresses.
fn harness_seed() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../azure-double-directory/tests/seed/contoso.json")
        .to_str()
        .expect("a UTF-8 path")
        .to_owned()
}

/// The changes that importing [`harness_seed`] makes: its PEM certificate becomes base64 DER with
/// a thumbprint, and each member address becomes a `directoryObjects/<id>` reference.
fn harness_changes() -> Value {
    json!({
        "applications[0].keyCredentials[0].customKeyIdentifier": "added",
        "applications[0].keyCredentials[0].key": "changed",
        "groups[0].members@odata.bind[0]": "changed",
        "groups[0].members@odata.bind[1]": "changed",
        "groups[1].members@odata.bind[0]": "changed",
        "groups[2].members@odata.bind[0]": "changed",
        "groups[2].members@odata.bind[1]": "changed",
        "groups[3].members@odata.bind[0]": "changed",
    })
}

/// The path of an authorization request at `tenant` from the app in [`document`].
fn authorize_path(tenant: &str) -> String {
    let redirect = CALLBACK.replace(':', "%3A").replace('/', "%2F");
    format!(
        "/{tenant}/oauth2/v2.0/authorize?client_id={CLIENT}&redirect_uri={redirect}\
         &response_type=code&scope=openid&code_challenge={CHALLENGE}\
         &code_challenge_method=S256&state=synthetic"
    )
}

/// The discovery path of `tenant`.
fn discovery_path(tenant: &str) -> String {
    format!("/{tenant}/v2.0/.well-known/openid-configuration")
}

/// The sign-in authority's routes for `tenant` answer: discovery, the signing keys, and the
/// sign-in page of an authorization request.
fn assert_serves(server: &Instance, tenant: &str) {
    let authority = server.port("authority");
    let discovery = send(authority, "GET", &discovery_path(tenant), &[], b"");
    assert_eq!(discovery.status, 200, "{}", discovery.text());
    assert!(
        discovery.json()["issuer"]
            .as_str()
            .is_some_and(|issuer| issuer.contains(tenant)),
        "{}",
        discovery.text()
    );
    let keys = send(
        authority,
        "GET",
        &format!("/{tenant}/discovery/v2.0/keys"),
        &[],
        b"",
    );
    assert_eq!(keys.status, 200, "{}", keys.text());
    assert_eq!(keys.json()["keys"].as_array().map(Vec::len), Some(1));
    let page = send(authority, "GET", &authorize_path(tenant), &[], b"");
    assert_eq!(page.status, 200, "{}", page.text());
}

/// The `start` command with every listener on a free port, then `extra`, with the environment
/// variables `variables` set in place of any `AZURE_DOUBLE_SEED` the test run has.
fn command(extra: &[&str], variables: &[(&str, &OsStr)]) -> Command {
    let mut command = unseeded::command(BIN);
    command.arg("start");
    for option in [
        "--portal-port",
        "--resource-manager-port",
        "--authority-port",
        "--graph-port",
        "--key-vault-port",
    ] {
        command.args([option, "0"]);
    }
    command
        .args(extra)
        .envs(variables.iter().copied())
        .stdin(Stdio::null());
    command
}

/// Runs `start` with every listener on a free port, then `extra`, until it exits, which it must do
/// within the hang limit.
fn run_start(extra: &[&str]) -> Output {
    run_start_with(extra, &[])
}

/// Runs `start` as [`run_start`] does, with the environment variables `variables` set.
fn run_start_with(extra: &[&str], variables: &[(&str, &OsStr)]) -> Output {
    let mut child = command(extra, variables)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double starts");
    for _ in 0..HANG_LIMIT.as_millis() / POLL.as_millis() {
        if child.try_wait().expect("the exit status").is_some() {
            return child.wait_with_output().expect("the output");
        }
        thread::sleep(POLL);
    }
    let _ = child.kill();
    let output = child.wait_with_output().expect("the output");
    panic!(
        "start kept running; standard output: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Runs `start` with every listener on a free port, then `extra`, without `--output json`, and
/// returns its banner up to "Press Ctrl+C to stop.", which it must print within the hang limit.
fn start_banner(extra: &[&str]) -> String {
    let mut child = command(extra, &[])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("azure-double starts");
    let stdout = child.stdout.take().expect("standard output is piped");
    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let mut banner = String::new();
    loop {
        match lines.recv_timeout(HANG_LIMIT) {
            Ok(Ok(line)) => {
                banner.extend([line.as_str(), "\n"]);
                if line == "Press Ctrl+C to stop." {
                    break;
                }
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_string(&mut stderr);
                }
                panic!("the banner ended early ({other:?}): {banner}; standard error: {stderr}");
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    banner
}

#[test]
fn start_help_lists_the_seed_option() {
    let output = Command::new(BIN)
        .args(["start", "--help"])
        .output()
        .expect("azure-double runs");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let help = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(help.contains("[--seed <document>]..."), "{help}");
    assert!(help.contains("\n  --seed <document>"), "{help}");
}

#[test]
fn a_seed_is_imported_before_the_first_request() {
    let folder = folder("first-request");
    let seed = contoso(&folder);
    let server = Instance::start(BIN, &["--seed", &seed]);
    assert_serves(&server, CONTOSO);
}

/// `tenant import` and `directory check` read a document that starts with a UTF-8 byte order mark,
/// as some Windows editors save one, so a seed can start with one too.
#[test]
fn a_seed_that_starts_with_a_byte_order_mark_is_imported() {
    let folder = folder("byte-order-mark");
    let text = document(CONTOSO, "Contoso", "contoso.example").to_string();
    let seed = write(&folder, "contoso.json", &format!("\u{feff}{text}"));
    let server = Instance::start(BIN, &["--seed", &seed]);
    assert_serves(&server, CONTOSO);
}

#[test]
fn a_seeded_user_signs_in() {
    let folder = folder("sign-in");
    let seed = contoso(&folder);
    let server = Instance::start(BIN, &["--seed", &seed]);
    let form = "username=dev%40contoso.example&password=Fictional-Pass-1%21";
    let signed_in = send(
        server.port("authority"),
        "POST",
        &authorize_path(CONTOSO),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        form.as_bytes(),
    );
    assert_eq!(signed_in.status, 302, "{}", signed_in.text());
    let callback = signed_in.header("location").expect("a callback");
    let query = callback
        .strip_prefix(&format!("{CALLBACK}?"))
        .unwrap_or_else(|| panic!("a callback to {CALLBACK}: {callback}"));
    let fields: Vec<&str> = query.split('&').collect();
    assert!(
        fields.iter().any(|field| field
            .strip_prefix("code=")
            .is_some_and(|code| !code.is_empty())),
        "a code: {callback}"
    );
    assert!(fields.contains(&"state=synthetic"), "the state: {callback}");
}

/// Each `--seed` is imported in order, so a later document with the same organization id replaces
/// an earlier one, as `tenant import` with the tenant's version does.
#[test]
fn each_seed_is_imported_in_order() {
    let folder = folder("in-order");
    let first = contoso(&folder);
    let fabrikam = document(FABRIKAM, "Fabrikam", "fabrikam.example").to_string();
    let fabrikam = write(&folder, "fabrikam.json", &fabrikam);
    let renamed = document(CONTOSO, "Contoso Renamed", "contoso.example").to_string();
    let renamed = write(&folder, "renamed.json", &renamed);
    let server = Instance::start(
        BIN,
        &["--seed", &first, "--seed", &fabrikam, "--seed", &renamed],
    );
    assert_serves(&server, CONTOSO);
    assert_serves(&server, FABRIKAM);

    let tenants = server.run_json(&["tenant", "list"]);
    let listed: Vec<Value> = tenants
        .as_array()
        .expect("a list")
        .iter()
        .map(|tenant| json!([tenant["tenant"], tenant["displayName"]]))
        .collect();
    assert_eq!(
        listed,
        [
            json!([CONTOSO, "Contoso Renamed"]),
            json!([FABRIKAM, "Fabrikam"]),
        ]
    );
    let shown = server.call(
        "GET",
        &format!("/api/management/tenants/{CONTOSO}"),
        None,
        None,
    );
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(
        shown.json()["document"]["organization"]["displayName"],
        "Contoso Renamed"
    );
}

/// A seed that can't be imported stops `start` before any listener binds: the authority's port is
/// taken, yet the message is about the seed, not the port. The message names the file and the
/// option, and doesn't repeat the password-like text in the not-JSON and JSON-string seeds.
#[test]
fn a_seed_that_cannot_be_imported_stops_start_before_any_listener_binds() {
    let folder = folder("cannot-import");
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("an address").port().to_string();
    let missing = folder.join("missing.json");
    let missing = missing.to_str().expect("a UTF-8 path").to_owned();
    let invalid = write(&folder, "invalid.json", r#"{"organization":{}}"#);
    let not_json = write(&folder, "not-json.json", "Not-a-real-password-7");
    // A JSON string, not a document.
    let string = write(&folder, "string.json", r#""Not-a-real-password-7""#);
    for seed in [&missing, &invalid, &not_json, &string] {
        let output = run_start(&["--authority-port", &port, "--seed", seed]);
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{seed}: {message}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{seed}");
        assert!(
            message.starts_with(&format!("Azure Double can't import the seed {seed}. ")),
            "{seed}: the message names the file: {message}"
        );
        assert!(
            message.ends_with(" To start without it, take it out of --seed.\n"),
            "{seed}: the message says how to start without it: {message}"
        );
        assert!(
            !message.contains("Not-a-real-password-7"),
            "{seed}: the message doesn't repeat the password-like text: {message}"
        );
    }
    drop(taken);

    let output = run_start(&["--seed", ""]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert_eq!(
        stderr(&output),
        "Invalid seed \"\". Run 'azure-double start --help' for usage.\n"
    );
}

/// A free loopback port below every operating system's ephemeral range. Other tests bind port 0
/// while this one runs, so a port released from a port 0 bind could go to one of their listeners
/// before the server takes it, and the first connection would reach that listener instead. Tests
/// that run at the same time pass different values of `lane`, so their searches start far apart
/// and they don't choose the same port.
fn free_port_outside_the_ephemeral_range(lane: u16) -> u16 {
    const FIRST: u16 = 20_000;
    const END: u16 = 32_768;
    const LANE_GAP: u32 = 4_000;
    let offset = (std::process::id() + u32::from(lane) * LANE_GAP) % u32::from(END - FIRST);
    let start = FIRST + u16::try_from(offset).expect("a small offset");
    (start..END)
        .chain(FIRST..start)
        .find(|&port| claim(port).is_ok())
        .expect("a free port below the ephemeral range")
}

/// A socket bound to `port` on 127.0.0.1 that never listens. The bind fails while another socket
/// listens on the port, so it shows the port is free. A listening probe wouldn't do: a process
/// another test spawns at that moment holds a copy of the probe until it runs its program, and
/// until then the copy accepts connections to the port, then resets them when it closes. With
/// `SO_REUSEADDR` on both sockets, as the server sets it, a copy of this probe doesn't keep the
/// server from listening on the port either.
fn claim(port: u16) -> std::io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None)?;
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)).into())?;
    Ok(socket)
}

/// While a port's probe is open, connecting to the port is refused and the server can still
/// listen on it, so a copy of the probe that outlives the search can neither take the test's first
/// connection nor stop the server from starting. Windows doesn't copy sockets into a new process,
/// and a bound socket there keeps another from binding its port.
#[cfg(unix)]
#[test]
fn a_port_probe_takes_no_connection_and_leaves_the_port_to_the_server() {
    let port = free_port_outside_the_ephemeral_range(1);
    let _probe = claim(port).expect("the port is still free");
    let refused = TcpStream::connect(("127.0.0.1", port)).expect_err("nothing listens");
    assert_eq!(refused.kind(), ErrorKind::ConnectionRefused, "{refused}");
    let port = port.to_string();
    let server = Instance::start(BIN, &["--authority-port", &port]);
    assert_eq!(server.port("authority").to_string(), port);
}

/// A connection made as soon as the authority's port takes one, before start reports that it's
/// ready, finds the seeded tenant: the first connection that the port accepts carries the request.
#[test]
fn a_connection_made_as_soon_as_the_authority_listens_finds_the_seeded_tenant() {
    let folder = folder("first-connection");
    let seed = contoso(&folder);
    let port = free_port_outside_the_ephemeral_range(0);
    let first = thread::spawn(move || {
        for _ in 0..HANG_LIMIT.as_millis() {
            match TcpStream::connect(("127.0.0.1", port)) {
                // A connection to a free local port can connect to itself, so only a connection to
                // another socket shows that the authority listens.
                Ok(stream) if stream.local_addr().ok() != stream.peer_addr().ok() => {
                    let host = format!("127.0.0.1:{port}");
                    return send_on(stream, &host, "GET", &discovery_path(CONTOSO), &[], b"");
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => {}
                Err(error) => panic!("the connection to the authority's port fails: {error}"),
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("the authority listens");
    });
    let port = port.to_string();
    let _server = Instance::start(BIN, &["--authority-port", &port, "--seed", &seed]);
    let answer = first.join().expect("the connecting thread finishes");
    assert_eq!(answer.status, 200, "{}", answer.text());
}

#[test]
fn start_help_describes_the_seed_variable() {
    let output = Command::new(BIN)
        .args(["start", "--help"])
        .output()
        .expect("azure-double runs");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let help = String::from_utf8(output.stdout).expect("UTF-8");
    let words = help.split_whitespace().collect::<Vec<_>>().join(" ");
    for sentence in [
        "Without --seed, start imports the documents that AZURE_DOUBLE_SEED lists,",
        "Any --seed replaces the variable.",
        "The banner lists each seeded tenant, its authority address, and the users who can sign in",
    ] {
        assert!(words.contains(sentence), "{sentence}: {help}");
    }
}

/// Without `--seed`, `start` imports each document that `AZURE_DOUBLE_SEED` lists, separated as
/// `PATH` separates them, where an empty entry names none. `--output json` lists each tenant, its
/// authority address, and the users who can sign in to it.
#[test]
fn the_variable_names_the_seeds_when_no_seed_option_does() {
    let folder = folder("variable");
    let contoso = contoso(&folder);
    let fabrikam = fabrikam(&folder);
    let list = env::join_paths([contoso.as_str(), "", fabrikam.as_str()]).expect("a path list");
    let server = Instance::start_with(BIN, &[], &[("AZURE_DOUBLE_SEED", list.as_os_str())]);
    assert_serves(&server, CONTOSO);
    assert_serves(&server, FABRIKAM);
    assert_eq!(
        server.ready["tenants"],
        json!([
            reported(&server, CONTOSO, "Contoso", "contoso.example"),
            reported(&server, FABRIKAM, "Fabrikam", "fabrikam.example"),
        ]),
        "{}",
        server.ready
    );
}

/// Any `--seed` replaces `AZURE_DOUBLE_SEED` instead of adding to it.
#[test]
fn a_seed_option_replaces_the_variable() {
    let folder = folder("option-replaces-variable");
    let contoso = contoso(&folder);
    let fabrikam = fabrikam(&folder);
    let server = Instance::start_with(
        BIN,
        &["--seed", &contoso],
        &[("AZURE_DOUBLE_SEED", OsStr::new(&fabrikam))],
    );
    assert_serves(&server, CONTOSO);
    let unseeded = send(
        server.port("authority"),
        "GET",
        &discovery_path(FABRIKAM),
        &[],
        b"",
    );
    assert_eq!(unseeded.status, 400, "{}", unseeded.text());
    assert_eq!(
        server.ready["tenants"],
        json!([reported(&server, CONTOSO, "Contoso", "contoso.example")]),
        "{}",
        server.ready
    );
}

/// A seed that `AZURE_DOUBLE_SEED` lists and that can't be imported stops `start` before any
/// listener binds, even after a seed that imports, and the message says to take it out of the
/// variable.
#[test]
fn a_seed_the_variable_lists_that_cannot_be_imported_stops_start_before_any_listener_binds() {
    let folder = folder("variable-cannot-import");
    let taken = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("an address").port().to_string();
    let contoso = contoso(&folder);
    let missing = folder.join("missing.json");
    let missing = missing.to_str().expect("a UTF-8 path").to_owned();
    let invalid = write(&folder, "invalid.json", r#"{"organization":{}}"#);
    for seed in [&missing, &invalid] {
        let list = env::join_paths([contoso.as_str(), seed.as_str()]).expect("a path list");
        let output = run_start_with(
            &["--authority-port", &port],
            &[("AZURE_DOUBLE_SEED", list.as_os_str())],
        );
        let message = stderr(&output);
        assert_eq!(output.status.code(), Some(1), "{seed}: {message}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{seed}");
        assert!(
            message.starts_with(&format!("Azure Double can't import the seed {seed}. ")),
            "{seed}: the message names the file: {message}"
        );
        assert!(
            message.ends_with(" To start without it, take it out of AZURE_DOUBLE_SEED.\n"),
            "{seed}: the message says how to start without it: {message}"
        );
    }
    drop(taken);
}

/// The banner names each seeded tenant, its authority address, and the users who can sign in to
/// it, which leaves out a disabled user.
#[test]
fn the_banner_names_each_seeded_tenant_and_the_users_who_can_sign_in() {
    let folder = folder("banner");
    let mut tenant = document(CONTOSO, "Contoso", "contoso.example");
    tenant["users"]
        .as_array_mut()
        .expect("a user list")
        .push(json!({
            "id": FORMER,
            "accountEnabled": false,
            "userType": "Member",
            "displayName": "Former",
            "userPrincipalName": "former@contoso.example",
            "passwordProfile": { "password": "Fictional-Pass-1!" },
        }));
    let seed = write(&folder, "contoso.json", &tenant.to_string());
    let banner = start_banner(&["--seed", &seed]);
    let authority = banner
        .lines()
        .find_map(|line| line.trim_start().strip_prefix("Sign-in authority"))
        .unwrap_or_else(|| panic!("the authority's endpoint: {banner}"))
        .trim();
    let section = format!(
        "\nSeeded tenants and the users who can sign in to them:\n\n  Contoso\n    Tenant     \
         {CONTOSO}\n    Authority  {authority}{CONTOSO}\n    Users      dev@contoso.example\n\n\
         To use the Azure CLI"
    );
    assert!(banner.contains(&section), "{banner}");
    assert!(!banner.contains("former@contoso.example"), "{banner}");
}

/// A seeded start reports each change its import makes, as `tenant import` does: `--output json`
/// gives the `changes` object that `tenant import --output json` gives, and the banner prints, under
/// the tenant, the `changes` that `tenant import` prints.
#[test]
fn a_seeded_start_reports_the_changes_its_import_makes_as_tenant_import_does() {
    let seed = harness_seed();
    let seeded = Instance::start(BIN, &["--seed", &seed]);
    assert_eq!(
        seeded.ready["tenants"][0]["changes"],
        harness_changes(),
        "{}",
        seeded.ready
    );
    let imported = Instance::start(BIN, &[]).run_json(&["tenant", "import", "--document", &seed]);
    assert_eq!(seeded.ready["tenants"][0]["changes"], imported["changes"]);

    let printed = Instance::start(BIN, &[]).run(&["tenant", "import", "--document", &seed]);
    assert_eq!(printed.status.code(), Some(0), "{}", stderr(&printed));
    let printed = String::from_utf8(printed.stdout).expect("UTF-8");
    let (_, listed) = printed
        .split_once("\nchanges:\n")
        .unwrap_or_else(|| panic!("tenant import prints the changes: {printed}"));
    let mut block = String::new();
    for line in format!("changes:\n{listed}").lines() {
        block.push_str("    ");
        block.push_str(line);
        block.push('\n');
    }
    assert!(
        block.starts_with(
            "    changes:\n      {\n        \
             \"applications[0].keyCredentials[0].customKeyIdentifier\": \"added\",\n"
        ),
        "{block}"
    );
    let banner = start_banner(&["--seed", &seed]);
    assert!(
        banner.contains(&format!("@contoso.example\n{block}\nTo use the Azure CLI")),
        "the banner prints the changes after the users: {banner}"
    );
}

/// A seed chooses its tenant's display name and its users' sign-in names. The banner shows a
/// control character in one escaped, as the management commands do, so a line break can't add a
/// row and an escape sequence can't act on the terminal. `--output json` gives the names as the
/// seed does.
#[test]
fn the_banner_shows_control_characters_in_seeded_names_as_text() {
    let folder = folder("banner-control-characters");
    let name = "Contoso\n    Tenant     forged\u{1b}[31m";
    let user = "dev\u{1b}[2J\r@contoso.example";
    let mut tenant = document(CONTOSO, name, "contoso.example");
    tenant["users"][0]["userPrincipalName"] = json!(user);
    let seed = write(&folder, "contoso.json", &tenant.to_string());

    let banner = start_banner(&["--seed", &seed]);
    assert!(
        banner.contains(&format!(
            "\n  Contoso\\n    Tenant     forged\\u{{1b}}[31m\n    Tenant     {CONTOSO}\n"
        )),
        "{banner}"
    );
    assert!(
        banner.contains("\n    Users      dev\\u{1b}[2J\\r@contoso.example\n"),
        "{banner}"
    );
    assert!(!banner.contains(['\u{1b}', '\r']), "{banner:?}");
    assert!(!banner.contains("\n    Tenant     forged"), "{banner}");

    let server = Instance::start(BIN, &["--seed", &seed]);
    assert_eq!(server.ready["tenants"][0]["displayName"], name);
    assert_eq!(server.ready["tenants"][0]["users"], json!([user]));
}

/// The seed's path and the problem with it reach standard error with control characters escaped,
/// whether the path or a value in the document holds them.
#[test]
fn a_seed_error_shows_control_characters_as_text() {
    let folder = folder("error-control-characters");
    let missing = folder.join("missing\u{1b}[31m.json");
    let missing = missing.to_str().expect("a UTF-8 path").to_owned();
    let output = run_start(&["--seed", &missing]);
    let message = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{message}");
    assert!(
        message.starts_with(&format!(
            "Azure Double can't import the seed {}. ",
            missing.replace('\u{1b}', "\\u{1b}")
        )),
        "{message:?}"
    );
    assert!(!message.contains('\u{1b}'), "{message:?}");

    let mut tenant = document(CONTOSO, "Contoso", "contoso.example");
    tenant["organization"]["verifiedDomains"] =
        json!([{ "name": "fabrikam\u{1b}[31m.example", "isDefault": true }]);
    let seed = write(&folder, "contoso.json", &tenant.to_string());
    let output = run_start(&["--seed", &seed]);
    let message = stderr(&output);
    assert_eq!(output.status.code(), Some(1), "{message}");
    assert!(
        message.contains("fabrikam\\u{1b}[31m.example"),
        "{message:?}"
    );
    assert!(!message.contains('\u{1b}'), "{message:?}");
}

/// `--service graph` starts the directory without the authority, so the seed is imported but no
/// one can sign in to it: `--output json` gives its `authority` as `null`, the banner says the
/// authority isn't running instead of giving an address, and the authority's listener answers
/// that its service isn't running.
#[test]
fn a_seeded_start_without_the_authority_says_no_one_can_sign_in() {
    let folder = folder("no-authority");
    let seed = contoso(&folder);
    let server = Instance::start(BIN, &["--service", "graph", "--seed", &seed]);
    let tenant = &server.ready["tenants"][0];
    assert_eq!(tenant["tenant"], CONTOSO, "{}", server.ready);
    assert_eq!(tenant["authority"], Value::Null, "{}", server.ready);
    assert_eq!(
        tenant["users"],
        json!(["dev@contoso.example"]),
        "{}",
        server.ready
    );
    let discovery = send(
        server.port("authority"),
        "GET",
        &discovery_path(CONTOSO),
        &[],
        b"",
    );
    assert_eq!(discovery.status, 503, "{}", discovery.text());

    let banner = start_banner(&["--service", "graph", "--seed", &seed]);
    let section = format!(
        "\nSeeded tenants. The authority service isn't running, so no one can sign in to them:\n\n  \
         Contoso\n    Tenant     {CONTOSO}\n    Authority  not running; add --service authority \
         to sign in\n    Users      dev@contoso.example\n\nTo use the Azure CLI"
    );
    assert!(banner.contains(&section), "{banner}");
}
