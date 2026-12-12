//! Public HTTP regression tests for the provider's local backup codec.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

struct Server {
    _child: Running,
    address: String,
    token: String,
    _issuer: Running,
    _scratch: Scratch,
}

static SCRATCH_NUMBER: AtomicUsize = AtomicUsize::new(0);

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "azure-double-key-vault-{}-{}",
            std::process::id(),
            SCRATCH_NUMBER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).expect("create this test's scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove only this test's scratch directory");
    }
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        if self
            .0
            .try_wait()
            .expect("inspect this test's child")
            .is_none()
        {
            self.0.kill().expect("stop this test's child");
        }
        self.0.wait().expect("reap this test's child");
    }
}

impl Server {
    fn start() -> Self {
        let mut child = Running(
            Command::new(env!("CARGO_BIN_EXE_azure-double"))
                .args([
                    "start",
                    "--portal-port",
                    "0",
                    "--resource-manager-port",
                    "0",
                    "--authority-port",
                    "0",
                    "--graph-port",
                    "0",
                    "--key-vault-port",
                    "0",
                    "--output",
                    "json",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("the product starts"),
        );
        let mut line = String::new();
        BufReader::new(child.0.stdout.take().expect("server stdout"))
            .read_line(&mut line)
            .expect("server readiness");
        let ready: Value = serde_json::from_str(&line).expect("JSON readiness");
        let origin = ready["endpoints"]["keyVault"]
            .as_str()
            .expect("Key Vault endpoint");
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/acceptance/key-vault");
        let scratch = Scratch::new();
        for directory in ["issuer", "dotnet"] {
            std::fs::create_dir(scratch.0.join(directory)).expect("create test source directory");
        }
        for file in [
            "issuer/Issuer.csproj",
            "issuer/Program.cs",
            "dotnet/Authority.cs",
        ] {
            std::fs::copy(source.join(file), scratch.0.join(file))
                .expect("copy test issuer source");
        }
        let project = scratch.0.join("issuer/Issuer.csproj");
        let built = Command::new("dotnet")
            .args([
                "build",
                "--nologo",
                "--verbosity",
                "quiet",
                "--property:UseAppHost=false",
            ])
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .arg(&project)
            .output()
            .expect("the .NET 10 SDK builds the in-memory test issuer");
        assert!(
            built.status.success(),
            "{}{}",
            String::from_utf8_lossy(&built.stderr),
            String::from_utf8_lossy(&built.stdout)
        );
        let assembly = project
            .parent()
            .expect("issuer directory")
            .join("bin/Debug/net10.0/Issuer.dll");
        let mut issuer = Running(
            Command::new("dotnet")
                .arg(assembly)
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("the test issuer starts"),
        );
        let mut issuer_line = String::new();
        BufReader::new(issuer.0.stdout.take().expect("issuer stdout"))
            .read_line(&mut issuer_line)
            .expect("issuer readiness");
        let authority: Value = serde_json::from_str(&issuer_line).expect("issuer JSON");
        let token = mint(&authority);
        let server = Self {
            _child: child,
            address: origin
                .strip_prefix("http://")
                .expect("HTTP test endpoint")
                .trim_end_matches('/')
                .to_owned(),
            token,
            _issuer: issuer,
            _scratch: scratch,
        };
        let portal = ready["endpoints"]["portal"]
            .as_str()
            .expect("portal origin")
            .strip_prefix("http://")
            .expect("HTTP portal")
            .trim_end_matches('/');
        configure(portal, &authority);
        server
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        request_at(
            &self.address,
            method,
            &format!("{path}?api-version=7.5"),
            body,
            Some(&self.token),
        )
    }
}

fn configure(portal: &str, authority: &Value) {
    let tenant = "11111111-1111-4111-8111-111111111111";
    let principal = "33333333-3333-4333-8333-333333333333";
    assert_eq!(request_at(portal, "POST", "/api/management/tenants", &json!({
            "document": {
                "organization": {"id": tenant, "displayName": "Synthetic Tenant"},
                "servicePrincipals": [{"id": principal, "appId": "22222222-2222-4222-8222-222222222222"}]
            }
        }), None).0, 200);
    assert_eq!(request_at(portal, "PUT", "/api/management/key-vault/configuration", &json!({
            "document": {
                "tenant": tenant, "authority": authority["origin"], "authorityCertificate": authority["root"],
                "time": 1_800_000_000,
                "grants": {principal: ["set", "get", "list", "delete", "recover", "purge", "backup", "restore"]}
            }
        }), None).0, 200);
}

fn request_at(
    address: &str,
    method: &str,
    path: &str,
    body: &Value,
    token: Option<&str>,
) -> (u16, Value) {
    let body = body.to_string();
    let mut stream = TcpStream::connect(address).expect("connect to the product");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("bounded response read");
    write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\n\
             {}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            token.map_or_else(String::new, |token| format!("Authorization: Bearer {token}\r\n")),
            body.len()
        )
        .expect("send HTTP request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read HTTP response");
    let (headers, body) = response.split_once("\r\n\r\n").expect("HTTP response");
    let status = headers
        .split_whitespace()
        .nth(1)
        .expect("HTTP status")
        .parse()
        .expect("numeric HTTP status");
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(body).expect("JSON response body")
    };
    (status, body)
}

fn mint(authority: &Value) -> String {
    let origin = authority["origin"].as_str().expect("authority origin");
    let address = origin
        .strip_prefix("http://")
        .expect("local regression-test issuer")
        .trim_end_matches('/');
    let mut stream = TcpStream::connect(address).expect("connect to issuer");
    write!(stream, "POST /mint HTTP/1.1\r\nHost: {address}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}")
        .expect("send token request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read token in memory");
    let (_, body) = response
        .split_once("\r\n\r\n")
        .expect("HTTP token response");
    let response: Value = serde_json::from_str(body).expect("token JSON");
    response["token"].as_str().expect("signed token").to_owned()
}

#[test]
fn backup_restores_each_version_and_its_optional_properties() {
    let server = Server::start();
    for (name, values) in [
        ("sample-secret", ["synthetic-first", "synthetic-second"]),
        ("other-secret", ["synthetic-third", "synthetic-fourth"]),
    ] {
        let mut originals = Vec::new();
        for (index, value) in values.iter().enumerate() {
            let input = if index == 0 {
                json!({"value": value})
            } else {
                json!({
                    "value": value,
                    "contentType": "text/plain",
                    "tags": {"purpose": "roundtrip", "name": name},
                    "attributes": {"enabled": false, "nbf": 1_700_000_000, "exp": 1_800_000_000}
                })
            };
            let (status, original) = server.request("PUT", &format!("/secrets/{name}"), &input);
            assert_eq!(status, 200);
            originals.push(original);
        }
        let (status, backup) =
            server.request("POST", &format!("/secrets/{name}/backup"), &json!({}));
        assert_eq!(status, 200);
        let decoded = URL_SAFE_NO_PAD
            .decode(backup["value"].as_str().expect("base64url backup"))
            .expect("valid base64url");
        assert_ne!(decoded.len(), 0);
        assert_eq!(
            server
                .request("DELETE", &format!("/secrets/{name}"), &json!({}))
                .0,
            200
        );
        assert_eq!(
            server
                .request("DELETE", &format!("/deletedsecrets/{name}"), &json!({}))
                .0,
            204
        );
        assert_eq!(
            server
                .request("GET", &format!("/secrets/{name}"), &json!({}))
                .0,
            404
        );
        assert_eq!(server.request("POST", "/secrets/restore", &backup).0, 200);
        for mut original in originals {
            let path = original["id"]
                .as_str()
                .expect("version identifier")
                .strip_prefix(&format!("http://{}", server.address))
                .expect("local identifier")
                .to_owned();
            if original["attributes"]["enabled"] == false {
                assert_eq!(server.request("GET", &path, &json!({})).0, 403);
                assert_eq!(
                    server
                        .request("PATCH", &path, &json!({"attributes":{"enabled":true}}))
                        .0,
                    200
                );
                original["attributes"]["enabled"] = json!(true);
            }
            let (status, restored) = server.request("GET", &path, &json!({}));
            assert_eq!(status, 200);
            assert_eq!(restored, original);
        }
    }
}

#[test]
fn malformed_backup_does_not_create_a_secret() {
    let server = Server::start();
    for document in [
        json!({"name": "sample-secret", "versions": [{"version": "1", "value": "synthetic"}]}),
        json!({"name": "sample-secret", "versions": [{
            "version": "1", "value": "synthetic", "content_type": null, "enabled": true,
            "not_before": null, "expires": null, "tags": {"purpose": 42}
        }]}),
    ] {
        let encoded = URL_SAFE_NO_PAD.encode(document.to_string());
        assert_eq!(
            server
                .request("POST", "/secrets/restore", &json!({"value": encoded}))
                .0,
            400
        );
        let (status, collection) = server.request("GET", "/secrets", &json!({}));
        assert_eq!(status, 200);
        assert_eq!(collection["value"], json!([]));
    }
}
