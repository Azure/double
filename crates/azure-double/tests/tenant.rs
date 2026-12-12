//! Runs `azure-double start` and manages its directory the way a person, an agent, or a test
//! harness does: imports the offline harness seed with `azure-double tenant import`, reads it back
//! through the commands and over HTTP, changes it at the version it read, and checks that every
//! refusal says what to do.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// Bounds every wait, so a hung server fails the test instead of stalling the run.
const HANG_LIMIT: Duration = Duration::from_secs(10);
const TENANT: &str = "96105bea-7666-4165-8e4e-220407addb9b";
const RILEY: &str = "ded2defb-c2bf-4711-8e60-3473f73e3b6a";
const GINA: &str = "1998e93e-4baa-4034-8942-e2fa1562aece";
const GUEST_UPN: &str = "gina.guest_fabrikam.example#EXT#@contoso.example";

/// The offline harness seed that the directory crate's tests import.
fn seed() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../azure-double-directory/tests/seed/contoso.json")
        .to_str()
        .expect("the path is text")
        .to_owned()
}

/// The import summary, without its `etag`.
fn summary() -> Value {
    json!({
        "tenant": TENANT,
        "displayName": "Contoso Harness",
        "users": 4,
        "groups": 4,
        "applications": 2,
        "servicePrincipals": 3,
        "appRoleAssignments": 2,
        "oauth2PermissionGrants": 1,
    })
}

/// The seed imports with one command, and the API, the JSON output, and the text output all
/// read back the IDs the seed chose.
#[test]
fn the_seed_imports_with_one_command_and_reads_back_everywhere() {
    let server = Server::start();
    let output = server.run(&[
        "tenant",
        "import",
        "--document",
        &seed(),
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let mut imported: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let etag = imported
        .as_object_mut()
        .and_then(|item| item.remove("etag"))
        .expect("the summary has an etag");
    assert_eq!(imported, summary());

    let listed = server.call("GET", "/api/management/tenants", None, None);
    assert_eq!(listed.status, 200, "{}", listed.text());
    let mut expected = summary();
    expected["etag"] = etag.clone();
    assert_eq!(listed.json(), json!([expected]));

    let shown = server.call(
        "GET",
        &format!("/api/management/tenants/{TENANT}"),
        None,
        None,
    );
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.header("etag"), etag.as_str());
    assert_eq!(
        shown.json()["document"]["users"].as_array().map(Vec::len),
        Some(4)
    );

    let output = server.run(&[
        "tenant",
        "resource",
        "show",
        "--tenant",
        TENANT,
        "--collection",
        "users",
        "--id",
        GINA,
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let guest: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(guest["id"], GINA);
    assert_eq!(guest["resource"]["userPrincipalName"], GUEST_UPN);
    assert_eq!(guest["resource"]["userType"], "Guest");
    assert_eq!(guest["resource"]["mail"], "gina.guest@fabrikam.example");
    assert_eq!(guest["resource"]["passwordProfile"].get("password"), None);
    assert_eq!(
        guest["document"]["@azureDouble.homeTenantId"],
        "4fc8c90c-5fff-4a5f-bb43-44502e5c179a"
    );
}

/// A person reads the same tenant as text: one line per field, documents as indented JSON, and
/// lists as tables.
#[test]
fn commands_print_text_for_a_person() {
    let server = Server::start();
    let output = server.run(&["tenant", "import", "--document", &seed()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let output = server.run(&[
        "tenant",
        "resource",
        "show",
        "--tenant",
        TENANT,
        "--collection",
        "users",
        "--id",
        GINA,
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    assert!(text.contains("displayName  Gina Guest\n"), "{text}");
    assert!(
        text.contains(&format!("\"userPrincipalName\": \"{GUEST_UPN}\"")),
        "{text}"
    );

    let output = server.run(&["tenant", "list"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let mut lines = text.lines();
    let heading: Vec<&str> = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    assert_eq!(
        heading,
        [
            "TENANT",
            "DISPLAY-NAME",
            "USERS",
            "GROUPS",
            "APPLICATIONS",
            "SERVICE-PRINCIPALS",
            "APP-ROLE-ASSIGNMENTS",
            "OAUTH2-PERMISSION-GRANTS",
            "ETAG"
        ],
        "{text}"
    );
    let row = lines.next().unwrap_or_default();
    assert!(
        row.starts_with(TENANT) && row.contains("Contoso Harness"),
        "{text}"
    );
}

/// A change sent with a stale version is refused with 412 and the version to read; the current
/// version succeeds and keeps what the Graph form hides, such as the password; and a delete that
/// would leave a dangling reference is refused with what still refers to it.
#[test]
fn changes_are_conditional_and_refusals_say_what_to_do() {
    let server = Server::start();
    let output = server.run(&["tenant", "import", "--document", &seed()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let output = server.run(&["tenant", "import", "--document", &seed()]);
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.starts_with(&format!("VersionRequired: Tenant {TENANT} already exists")),
        "{message}"
    );

    let path = format!("/api/management/tenants/{TENANT}/users/{RILEY}");
    let read = server.call("GET", &path, None, None);
    assert_eq!(read.status, 200, "{}", read.text());
    let etag = read.header("etag").expect("an ETag").to_owned();
    let version: u64 = etag.trim_matches('"').parse().expect("a number");
    let mut document = read.json()["document"].clone();
    assert_eq!(document["passwordProfile"]["password"], "Harness-Pass-1!");
    document["displayName"] = json!("Riley Renamed");
    let body = json!({ "resource": document }).to_string();

    let stale = format!("\"{}\"", version + 1000);
    let refused = server.call("PUT", &path, Some(&stale), Some(&body));
    assert_eq!(refused.status, 412, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "PreconditionFailed");
    let message = refused.json()["error"]["message"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        message.contains(&format!("is at version {version}"))
            && message.contains(&format!("If-Match: {etag}")),
        "{message}"
    );

    let changed = server.call("PUT", &path, Some(&etag), Some(&body));
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(changed.json()["resource"]["displayName"], "Riley Renamed");
    assert_eq!(
        changed.json()["resource"]["passwordProfile"].get("password"),
        None
    );
    assert_eq!(
        changed.json()["document"]["passwordProfile"]["password"],
        "Harness-Pass-1!"
    );
    let new_etag = changed.header("etag").expect("an ETag").to_owned();
    assert_ne!(new_etag, etag);

    let output = server.run(&[
        "tenant",
        "resource",
        "delete",
        "--tenant",
        TENANT,
        "--collection",
        "users",
        "--id",
        RILEY,
        "--if-match",
        new_etag.trim_matches('"'),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.starts_with("InUse: The user 'Riley Renamed' (")
            && message.contains("Remove those references first"),
        "{message}"
    );
    let still = server.call("GET", &path, None, None);
    assert_eq!(still.status, 200, "{}", still.text());
    assert_eq!(still.header("etag"), Some(new_etag.as_str()));
}

/// Writes from a page on another origin are refused, as for every management operation, so a web
/// page can't plant a tenant in the directory.
#[test]
fn another_origin_cannot_import_a_tenant() {
    let server = Server::start();
    let body = std::fs::read_to_string(seed()).expect("the seed is readable");
    let body =
        json!({ "document": serde_json::from_str::<Value>(&body).expect("JSON") }).to_string();
    let refused = send(
        server.port(),
        "POST",
        "/api/management/tenants",
        &[
            ("Content-Type", "application/json"),
            ("Origin", "https://example.com"),
            ("Sec-Fetch-Site", "cross-site"),
        ],
        body.as_bytes(),
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    let listed = server.call("GET", "/api/management/tenants", None, None);
    assert_eq!(listed.json(), json!([]));
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// An instance started by a test, with the portal address from its first line. Dropping it kills
/// and reaps the process.
struct Server {
    child: Child,
    portal: String,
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
            .expect("azure-double starts");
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
        let ready: Value =
            serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        let portal = ready["endpoints"]["portal"]
            .as_str()
            .expect("a portal endpoint")
            .to_owned();
        Self { child, portal }
    }

    fn port(&self) -> u16 {
        self.portal
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{} is http://127.0.0.1:<port>/", self.portal))
    }

    /// Calls the management API the way a script does.
    fn call(&self, method: &str, path: &str, if_match: Option<&str>, body: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        if let Some(version) = if_match {
            headers.push(("If-Match", version));
        }
        send(
            self.port(),
            method,
            path,
            &headers,
            body.unwrap_or_default().as_bytes(),
        )
    }

    /// Runs a generated command against this instance.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .args(["--portal", &self.portal])
            .stdin(Stdio::null())
            .output()
            .expect("azure-double runs")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A response: the status code, the lowercase header block, and the body.
struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {}", self.text()))
    }

    fn text(&self) -> String {
        format!("{}\n\n{}", self.head, String::from_utf8_lossy(&self.body))
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.head
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
    }
}

/// Sends one HTTP/1.1 request with these headers and a `Host` header.
fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut lines = vec![
        format!("{method} {path} HTTP/1.1"),
        format!("Host: 127.0.0.1:{port}"),
    ];
    lines.extend(
        headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}")),
    );
    lines.push(format!("Content-Length: {}", body.len()));
    lines.push("Connection: close\r\n\r\n".to_owned());
    stream
        .write_all(lines.join("\r\n").as_bytes())
        .expect("the head is sent");
    stream.write_all(body).expect("the body is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("the listener answers");
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a header block");
    let head = String::from_utf8(response[..end].to_vec())
        .expect("text")
        .to_lowercase();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status code");
    Answer {
        status,
        head,
        body: response[end + 4..].to_vec(),
    }
}
