//! An `azure-double start` process on free loopback ports, and the ways a test reaches it: the
//! management API, the generated commands, and a listener's routes.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Command, ExitStatus, Output, Stdio};

use serde_json::Value;

use super::child::{Child, HANG_LIMIT};
use super::unseeded;

/// A running instance, stopped when dropped.
pub struct Instance {
    bin: &'static str,
    #[cfg_attr(
        not(unix),
        expect(
            dead_code,
            reason = "held so that dropping the instance stops the process"
        )
    )]
    child: Child,
    pub ready: Value,
}

impl Instance {
    /// Starts `bin` with every listener on a free port, then `extra`. When `extra` names a
    /// listener's origin option, such as `--authority-origin`, that origin replaces the
    /// listener's free plain HTTP port, as `start` takes one or the other.
    pub fn start(bin: &'static str, extra: &[&str]) -> Self {
        Self::start_with(bin, extra, &[])
    }

    /// Starts `bin` as [`Instance::start`] does, with the environment variables `variables` set.
    pub fn start_with(bin: &'static str, extra: &[&str], variables: &[(&str, &OsStr)]) -> Self {
        let mut child = Child::spawn(
            start_command(bin, extra)
                .args(["--output", "json"])
                .env_remove("AZURE_DOUBLE_GRAPH_AUTHORITY")
                .env_remove("AZURE_DOUBLE_GRAPH_SEED")
                .env_remove("AZURE_DOUBLE_NETWORK_ADDRESS")
                .env_remove("AZURE_DOUBLE_SHOW_SECRETS")
                .envs(variables.iter().copied()),
        );
        let ready = child.ready();
        Self { bin, child, ready }
    }

    /// Stops the instance and returns what it wrote to standard error.
    #[cfg(unix)]
    pub fn stop(mut self) -> String {
        self.child.stop()
    }

    /// The endpoint `azure-double start` reports for `host`.
    pub fn endpoint(&self, host: &str) -> &str {
        self.ready["endpoints"][host]
            .as_str()
            .unwrap_or_else(|| panic!("an endpoint for {host}: {}", self.ready))
    }

    /// The port of the plain HTTP listener for `host`, which is on `127.0.0.1` or `localhost`.
    pub fn port(&self, host: &str) -> u16 {
        let endpoint = self.endpoint(host);
        endpoint
            .strip_prefix("http://127.0.0.1:")
            .or_else(|| endpoint.strip_prefix("http://localhost:"))
            .and_then(|rest| rest.strip_suffix('/'))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("{endpoint} is a loopback HTTP endpoint with a port"))
    }

    /// Sends a request with no body to the listener of `host`.
    pub fn send(&self, host: &str, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        send(self.port(host), method, path, headers, b"")
    }

    /// Calls Microsoft Graph the way a client does, with an `Authorization` header when it has a
    /// token.
    pub fn graph(&self, method: &str, path: &str, authorization: Option<&str>) -> Answer {
        let mut headers = vec![("Accept", "application/json")];
        if let Some(authorization) = authorization {
            headers.push(("Authorization", authorization));
        }
        self.send("graph", method, path, &headers)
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

    /// What the resource inventory holds of type `kind`: the count that `service list` gives
    /// under `service`, and the `id` and `type` of each resource that `resource list` filtered to
    /// `kind` lists.
    pub fn inventory(&self, service: &str, kind: &str) -> (u64, Vec<(String, String)>) {
        let services = self.call("GET", "/api/management/services", None, None);
        assert_eq!(services.status, 200, "{}", services.text());
        let services = services.json();
        let entry = services
            .as_array()
            .expect("a list of services")
            .iter()
            .find(|entry| entry["name"] == service)
            .unwrap_or_else(|| panic!("{service} is listed: {services}"))["resourceTypes"]
            .as_array()
            .expect("a running service lists its types")
            .iter()
            .find(|entry| {
                entry["type"]
                    .as_str()
                    .is_some_and(|listed| listed.eq_ignore_ascii_case(kind))
            })
            .unwrap_or_else(|| panic!("{service} lists {kind}: {services}"))
            .clone();
        let count = entry["count"].as_u64().expect("a count");
        let resources = self.call(
            "GET",
            &format!(
                "/api/management/resources?type={}",
                kind.replace('/', "%2F")
            ),
            None,
            None,
        );
        assert_eq!(resources.status, 200, "{}", resources.text());
        let listed = resources
            .json()
            .as_array()
            .expect("a list of resources")
            .iter()
            .map(|resource| {
                (
                    resource["id"].as_str().expect("an id").to_owned(),
                    resource["type"].as_str().expect("a type").to_owned(),
                )
            })
            .collect();
        (count, listed)
    }
}

/// The `start` command for `bin` with every listener on a free port, then `extra`. A listener that
/// `extra` gives a port, or an origin such as `--authority-origin`, doesn't get a free port, as
/// `start` takes one or the other.
pub fn start_command(bin: &str, extra: &[&str]) -> Command {
    let mut command = unseeded::command(bin);
    command.arg("start");
    for (port, origin) in [
        ("--portal-port", None),
        ("--resource-manager-port", Some("--resource-manager-origin")),
        ("--authority-port", Some("--authority-origin")),
        ("--graph-port", Some("--graph-origin")),
        ("--key-vault-port", Some("--key-vault-origin")),
    ] {
        if !extra.contains(&port) && origin.is_none_or(|origin| !extra.contains(&origin)) {
            command.args([port, "0"]);
        }
    }
    command.args(extra);
    command
}

/// Runs `start` as [`start_command`] builds it, for a command that's expected to stop before it's
/// ready, and returns its status, standard output, and standard error.
pub fn run_start(bin: &str, extra: &[&str]) -> (ExitStatus, String, String) {
    Child::spawn(&mut start_command(bin, extra)).exit_within(HANG_LIMIT)
}

/// The standard error of `output`, as text.
pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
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
