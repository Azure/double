//! Runs `azure-double start` and manages its directory the way a person, an agent, or a test
//! harness does: imports the offline harness seed with `azure-double tenant import`, reads it back
//! through the commands and over HTTP, changes it at the version it read, and checks that every
//! refusal says what to do.

#[path = "support/unseeded.rs"]
mod unseeded;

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

/// The tenant summary, without its `etag`.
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
        "subscriptions": 0,
    })
}

/// The fields that importing the seed changes: its PEM certificate becomes base64 DER with a
/// thumbprint, and each `https://graph.microsoft.com/v1.0/...` member becomes a relative
/// `directoryObjects/<id>` reference.
fn seed_changes() -> Value {
    let mut changes = json!({
        "applications[0].keyCredentials[0].key": "changed",
        "applications[0].keyCredentials[0].customKeyIdentifier": "added",
    });
    for member in [
        "groups[0].members@odata.bind[0]",
        "groups[0].members@odata.bind[1]",
        "groups[1].members@odata.bind[0]",
        "groups[2].members@odata.bind[0]",
        "groups[2].members@odata.bind[1]",
        "groups[3].members@odata.bind[0]",
    ] {
        changes[member] = json!("changed");
    }
    changes
}

/// The import reply: the tenant summary and the changes, without its `etag`.
fn import_reply(changes: Value) -> Value {
    let mut reply = summary();
    reply["changes"] = changes;
    reply
}

fn read_seed() -> Value {
    let text = std::fs::read_to_string(seed()).expect("the seed is readable");
    serde_json::from_str(&text).expect("JSON")
}

/// Writes a tenant document to a file of its own in the system's temporary directory, and
/// removes it when dropped.
struct DocumentFile(PathBuf);

impl DocumentFile {
    #[expect(
        clippy::disallowed_methods,
        reason = "the test harness owns its environment, arguments, and scratch directories"
    )]
    fn new(name: &str, document: &Value) -> Self {
        let path = std::env::temp_dir().join(format!(
            "azure-double-tenant-{}-{name}.json",
            std::process::id()
        ));
        std::fs::write(&path, document.to_string()).expect("the document is written");
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().expect("the path is text")
    }
}

impl Drop for DocumentFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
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
    assert_eq!(imported, import_reply(seed_changes()));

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
            "SUBSCRIPTIONS",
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

/// A subscription seeded with its tenant reads back in ARM's shape through the management API and
/// through the commands generated from the same declaration, and both give the same answer.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn seeded_subscriptions_read_back_the_same_through_the_api_and_the_commands() {
    const SUBSCRIPTION: &str = "3f2b8c1e-5a47-4d0b-9c6e-2a8f71d4e905";
    let text = std::fs::read_to_string(seed()).expect("the seed is readable");
    let mut document: Value = serde_json::from_str(&text).expect("JSON");
    document["subscriptions"] = json!([{
        "subscriptionId": SUBSCRIPTION.to_ascii_uppercase(),
        "displayName": "Contoso Harness Subscription",
        "subscriptionPolicies": {
            "locationPlacementId": "Internal_2014-09-01",
            "quotaId": "Internal_2014-09-01",
            "spendingLimit": "Off"
        }
    }]);
    let path = std::env::temp_dir().join(format!(
        "azure-double-subscriptions-{}.json",
        std::process::id()
    ));
    std::fs::write(&path, document.to_string()).expect("the document is written");
    let server = Server::start();
    let output = server.run(&[
        "tenant",
        "import",
        "--document",
        path.to_str().expect("the path is text"),
        "--output",
        "json",
    ]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let imported: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(imported["subscriptions"], 1);
    // The import names each field it filled or stored in another form.
    for (field, change) in [
        ("subscriptions[0].id", "added"),
        ("subscriptions[0].tenantId", "added"),
        ("subscriptions[0].state", "added"),
        ("subscriptions[0].subscriptionId", "changed"),
    ] {
        assert_eq!(imported["changes"][field], change, "{field}: {imported}");
    }

    let expected = json!({
        "id": format!("/subscriptions/{SUBSCRIPTION}"),
        "subscriptionId": SUBSCRIPTION,
        "displayName": "Contoso Harness Subscription",
        "tenantId": TENANT,
        "state": "Enabled",
        "subscriptionPolicies": {
            "locationPlacementId": "Internal_2014-09-01",
            "quotaId": "Internal_2014-09-01",
            "spendingLimit": "Off"
        }
    });
    let list = format!("/api/management/tenants/{TENANT}/subscriptions");
    let listed = server.call("GET", &list, None, None);
    assert_eq!(listed.status, 200, "{}", listed.text());
    let items = listed.json();
    assert_eq!(items.as_array().map(Vec::len), Some(1), "{items}");
    assert_eq!(items[0]["id"], SUBSCRIPTION);
    assert_eq!(items[0]["displayName"], "Contoso Harness Subscription");
    assert_eq!(items[0]["resource"], expected);

    let shown = server.call("GET", &format!("{list}/{SUBSCRIPTION}"), None, None);
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["resource"], expected);
    assert_eq!(
        shown.header("etag"),
        shown.json()["etag"].as_str(),
        "the body's etag is the header's"
    );

    // The commands send the same requests, so they print the same JSON.
    for (verb, id, answer) in [
        ("list", None, &listed),
        ("show", Some(SUBSCRIPTION), &shown),
    ] {
        let mut command = vec![
            "tenant",
            "resource",
            verb,
            "--tenant",
            TENANT,
            "--collection",
            "subscriptions",
            "--output",
            "json",
        ];
        command.extend(id.map(|id| ["--id", id]).into_iter().flatten());
        let output = server.run(&command);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let printed: Value = serde_json::from_slice(&output.stdout).expect("JSON");
        assert_eq!(printed, answer.json(), "{command:?}");
    }

    let missing = server.call(
        "GET",
        &format!("{list}/5c1e7f20-9a3b-4e6d-8f12-7b4c0d9e2a61"),
        None,
        None,
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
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

/// A member written as Microsoft Graph's documented `https://graph.microsoft.com/v1.0/...` URL or
/// as a URL on the local Microsoft Graph listener reads back as a relative `directoryObjects/<id>`
/// reference, so `tenant show` and `tenant resource show` hand back no URL that leaves the machine,
/// and the document they hand back imports again without changes.
#[test]
fn members_read_back_as_relative_references() {
    let server = Server::start();
    let mut document = read_seed();
    let nora = "d812a5cc-e55c-4c24-8182-de5ed43b6b9b";
    document["groups"][1]["members@odata.bind"] = json!([format!(
        "http://127.0.0.1:7403/v1.0/directoryObjects/{nora}"
    )]);
    let file = DocumentFile::new("members", &document);
    let output = server.run(&["tenant", "import", "--document", file.path()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let output = server.run(&["tenant", "show", "--tenant", TENANT, "--output", "json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let shown: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let members: Vec<(&str, &Value)> = shown["document"]["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|group| {
            (
                group["displayName"].as_str().unwrap_or_default(),
                &group["members@odata.bind"],
            )
        })
        .collect();
    let admins = "4d743db0-1f43-4957-a6f2-97959524a0d9";
    let operators = "9caa7b50-ff88-4143-8b22-fb01d9f08078";
    assert!(
        members.contains(&(
            "Portal Admins",
            &json!([
                format!("directoryObjects/{admins}"),
                format!("directoryObjects/{operators}")
            ])
        )),
        "{members:?}"
    );
    assert!(
        members.contains(&(
            "Portal Operators",
            &json!([format!("directoryObjects/{nora}")])
        )),
        "{members:?}"
    );
    assert!(
        members.iter().all(
            |(_, urls)| urls.as_array().is_some_and(|urls| urls.iter().all(|url| url
                .as_str()
                .is_some_and(|url| url.starts_with("directoryObjects/"))))
        ),
        "{members:?}"
    );

    let output = server.run(&[
        "tenant",
        "resource",
        "show",
        "--tenant",
        TENANT,
        "--collection",
        "groups",
        "--id",
        operators,
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let group: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        group["document"]["members@odata.bind"],
        json!([format!("directoryObjects/{nora}")])
    );
    assert_eq!(group["resource"].get("members@odata.bind"), None);

    let etag = shown["etag"].as_str().expect("an etag").trim_matches('"');
    let again = DocumentFile::new("members-again", &shown["document"]);
    let output = server.run(&[
        "tenant",
        "import",
        "--document",
        again.path(),
        "--if-match",
        etag,
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let reply: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(reply["changes"], json!({}));
}

/// The import reply lists, by path, each field the stored tenant holds in another form than the
/// document sent: in the JSON output and in the text output.
#[test]
fn the_import_lists_each_field_it_changes() {
    let mut document = read_seed();
    document["users"][2]["id"] = json!(RILEY.to_ascii_uppercase());
    document["applications"][1]["passwordCredentials"] = json!([{
        "keyId": "C9A5E5B2-3B7A-4E0B-9F43-5E3C1B2D4A10",
        "displayName": "harness",
        "secretText": "Harness-Secret-1"
    }]);
    let file = DocumentFile::new("changes", &document);
    let mut expected = seed_changes();
    for (path, change) in [
        ("users[2].id", "changed"),
        ("applications[1].passwordCredentials[0].keyId", "changed"),
        ("applications[1].passwordCredentials[0].hint", "added"),
    ] {
        expected[path] = json!(change);
    }

    let server = Server::start();
    let output = server.run(&[
        "tenant",
        "import",
        "--document",
        file.path(),
        "--output",
        "json",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let mut reply: Value = serde_json::from_slice(&output.stdout).expect("JSON");
    reply.as_object_mut().and_then(|reply| reply.remove("etag"));
    assert_eq!(reply, import_reply(expected.clone()));

    let server = Server::start();
    let output = server.run(&["tenant", "import", "--document", file.path()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).expect("UTF-8");
    let (_, listed) = text
        .split_once("\nchanges:\n")
        .unwrap_or_else(|| panic!("the text has the changes: {text}"));
    let listed: Value =
        serde_json::from_str(listed).unwrap_or_else(|error| panic!("{error}: {text}"));
    assert_eq!(listed, expected, "{text}");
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

/// The most bytes a management request can send, as docs/providers.md documents.
const BODY_LIMIT: usize = 16 * 1024 * 1024;

/// `azure-double directory check` gives the same answer as `tenant import` at the management API's
/// body limit: the import sends `{"document": ...}` as compact JSON, so a document whose request
/// is one byte over the limit fails both, and one exactly at the limit passes both.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test harness owns its environment, arguments, and scratch directories"
)]
fn directory_check_and_import_agree_at_the_body_limit() {
    let text = std::fs::read_to_string(seed()).expect("the seed is readable");
    let mut document: Value = serde_json::from_str(&text).expect("JSON");
    document["organization"]["displayName"] = json!("");
    let unpadded = json!({ "document": document }).to_string().len();
    let server = Server::start();
    for (extra, code) in [(1, 1), (0, 0)] {
        document["organization"]["displayName"] = json!("a".repeat(BODY_LIMIT - unpadded + extra));
        assert_eq!(
            json!({ "document": document }).to_string().len(),
            BODY_LIMIT + extra
        );
        let path = std::env::temp_dir().join(format!(
            "azure-double-body-limit-{}-{extra}.json",
            std::process::id()
        ));
        std::fs::write(&path, document.to_string()).expect("the document is written");
        let file = path.to_str().expect("the path is text");

        let checked = Command::new(BIN)
            .args(["directory", "check", file])
            .output()
            .expect("azure-double runs");
        let imported = server.run(&["tenant", "import", "--document", file]);
        let _ = std::fs::remove_file(&path);

        assert_eq!(imported.status.code(), Some(code), "{}", stderr(&imported));
        assert_eq!(checked.status.code(), Some(code), "{}", stderr(&checked));
        if code == 1 {
            assert!(
                stderr(&imported).starts_with("TooLarge: "),
                "{}",
                stderr(&imported)
            );
            let report: Value = serde_json::from_slice(&checked.stderr).expect("JSON");
            assert_eq!(report["errors"][0]["path"], "document", "{report}");
            assert!(
                report["errors"][0]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("16 MiB")),
                "{report}"
            );
        }
    }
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
        let mut child = unseeded::command(BIN)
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
