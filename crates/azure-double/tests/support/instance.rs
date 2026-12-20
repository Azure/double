//! An `azure-double start` process on free loopback ports, and the ways a test reaches it: the
//! management API, the generated commands, and a listener's routes.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::unseeded;

/// Bounds every wait, so a hung server fails the test instead of stalling the run.
pub const HANG_LIMIT: Duration = Duration::from_secs(10);

/// A running instance, stopped when dropped.
pub struct Instance {
    bin: &'static str,
    child: Child,
    pub ready: Value,
}

impl Instance {
    /// Starts `bin` with every listener on a free port, then `extra`. When `extra` names
    /// `--authority-origin`, that origin replaces the authority's free plain HTTP port, as `start`
    /// takes one or the other.
    pub fn start(bin: &'static str, extra: &[&str]) -> Self {
        Self::start_with(bin, extra, &[])
    }

    /// Starts `bin` as [`Instance::start`] does, with the environment variables `variables` set.
    pub fn start_with(bin: &'static str, extra: &[&str], variables: &[(&str, &OsStr)]) -> Self {
        let mut args = vec!["start"];
        let authority_origin = extra.contains(&"--authority-origin");
        for option in [
            "--portal-port",
            "--resource-manager-port",
            "--authority-port",
            "--graph-port",
            "--key-vault-port",
        ] {
            if option == "--authority-port" && authority_origin {
                continue;
            }
            args.extend([option, "0"]);
        }
        args.extend(extra);
        args.extend(["--output", "json"]);
        let mut child = unseeded::command(bin)
            .args(&args)
            .env_remove("AZURE_DOUBLE_GRAPH_AUTHORITY")
            .env_remove("AZURE_DOUBLE_GRAPH_SEED")
            .envs(variables.iter().copied())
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
        let ready = serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"));
        Self { bin, child, ready }
    }

    /// The endpoint `azure-double start` reports for `host`.
    pub fn endpoint(&self, host: &str) -> &str {
        self.ready["endpoints"][host]
            .as_str()
            .unwrap_or_else(|| panic!("an endpoint for {host}: {}", self.ready))
    }

    /// The port of the plain HTTP listener for `host`.
    pub fn port(&self, host: &str) -> u16 {
        let endpoint = self.endpoint(host);
        let address = if matches!(host, "portal" | "managedIdentity") {
            "127.0.0.1"
        } else {
            "localhost"
        };
        endpoint
            .strip_prefix(&format!("http://{address}:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{endpoint} is http://{address}:<port>/"))
    }

    /// Calls the management API the way a script does.
    pub fn call(
        &self,
        method: &str,
        path: &str,
        if_match: Option<&str>,
        body: Option<&str>,
    ) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        if let Some(version) = if_match {
            headers.push(("If-Match", version));
        }
        send(
            self.port("portal"),
            method,
            path,
            &headers,
            body.unwrap_or_default().as_bytes(),
        )
    }

    /// Runs a generated command against this instance.
    pub fn run(&self, args: &[&str]) -> Output {
        Command::new(self.bin)
            .args(args)
            .args(["--portal", self.endpoint("portal")])
            .stdin(Stdio::null())
            .output()
            .expect("azure-double runs")
    }

    /// Runs a generated command with `--output json`, checks it succeeded, and returns its JSON.
    pub fn run_json(&self, args: &[&str]) -> Value {
        let output = self.run(&[args, &["--output", "json"]].concat());
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)))
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A response: the status code, the header block, and the body.
pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {}", self.text()))
    }

    pub fn text(&self) -> String {
        format!("{}\n\n{}", self.head, String::from_utf8_lossy(&self.body))
    }

    /// The value of the header `name`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (field, value) = line.split_once(':')?;
            field.eq_ignore_ascii_case(name).then_some(value.trim())
        })
    }
}

/// Sends one HTTP/1.1 request with these headers and a `Host` header.
pub fn send(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Answer {
    send_to(
        "127.0.0.1",
        &format!("127.0.0.1:{port}"),
        port,
        method,
        path,
        headers,
        body,
    )
}

/// Sends one HTTP/1.1 request to `port` on `address`, with `host` in the `Host` header.
pub fn send_to(
    address: &str,
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let stream = TcpStream::connect((address, port)).expect("the listener accepts");
    send_on(stream, host, method, path, headers, body)
}

/// Sends one HTTP/1.1 request on `stream`, a connection already open, with `host` in the `Host`
/// header.
pub fn send_on(
    mut stream: TcpStream,
    host: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    stream
        .set_read_timeout(Some(HANG_LIMIT))
        .expect("the timeout is valid");
    let mut lines = vec![format!("{method} {path} HTTP/1.1"), format!("Host: {host}")];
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
    let head = String::from_utf8(response[..end].to_vec()).expect("text");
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
