//! Public HTTP regression tests for the provider's local backup codec.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

struct Server {
    child: Child,
    address: String,
}

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_azure-double"))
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
            .expect("the product starts");
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("server stdout"))
            .read_line(&mut line)
            .expect("server readiness");
        let ready: Value = serde_json::from_str(&line).expect("JSON readiness");
        let origin = ready["endpoints"]["keyVault"]
            .as_str()
            .expect("Key Vault endpoint");
        Self {
            child,
            address: origin
                .strip_prefix("http://")
                .expect("HTTP test endpoint")
                .trim_end_matches('/')
                .to_owned(),
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let body = body.to_string();
        let mut stream = TcpStream::connect(&self.address).expect("connect to the product");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .expect("bounded response read");
        write!(
            stream,
            "{method} {path}?api-version=7.5 HTTP/1.1\r\nHost: {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.address,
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
}

impl Drop for Server {
    fn drop(&mut self) {
        self.child.kill().expect("stop this test's server");
        self.child.wait().expect("reap this test's server");
    }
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
        for original in originals {
            let path = original["id"]
                .as_str()
                .expect("version identifier")
                .strip_prefix(&format!("http://{}", server.address))
                .expect("local identifier");
            let (status, restored) = server.request("GET", path, &json!({}));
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
