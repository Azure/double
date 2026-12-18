//! Times the startup and the requests of a running `azure-double` executable.
//!
//! Each request opens a new connection and sends `Connection: close`, as a client without a
//! connection pool does. The benchmark reads the response until the listener closes the
//! connection, and accepts it only when it is complete, as its header declares, and has the
//! status the request expects.

use std::error::Error;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Measurements, Owned};

/// How long the executable may take to print its ready line.
const READY_LIMIT: Duration = Duration::from_secs(10);
/// How long one request may take, from connecting until the listener closes the connection.
const EXCHANGE_LIMIT: Duration = Duration::from_secs(10);

/// The measurement of each new tenant's first signing-keys request.
const FIRST_KEYS: &str = "request: authority signing keys, first for a new tenant";
/// A fictional tenant that the authority's request reads.
macro_rules! tenant {
    () => {
        "00000000-0000-4000-8000-000000000001"
    };
}

/// One request the benchmark times against a listener.
struct Request<'a> {
    name: &'static str,
    service: &'static str,
    path: &'a str,
    status: u16,
}

const REQUESTS: [Request<'static>; 6] = [
    Request {
        name: "request: portal status",
        service: "portal",
        path: "/api/status",
        status: 200,
    },
    Request {
        name: "request: authority OpenID configuration",
        service: "authority",
        path: concat!("/", tenant!(), "/v2.0/.well-known/openid-configuration"),
        status: 200,
    },
    Request {
        name: "request: authority signing keys",
        service: "authority",
        path: concat!("/", tenant!(), "/discovery/v2.0/keys"),
        status: 200,
    },
    Request {
        name: "request: Graph without a token",
        service: "graph",
        path: "/v1.0/users",
        status: 401,
    },
    Request {
        name: "request: Key Vault without a token",
        service: "keyVault",
        path: "/secrets/sample-secret?api-version=7.5",
        status: 401,
    },
    Request {
        name: "request: Resource Manager without a route",
        service: "resourceManager",
        path: "/",
        status: 501,
    },
];

/// A fictional tenant whose client signs in for the requests that carry a token, kept apart
/// from the tenant of `REQUESTS`.
const SIGNED_IN_TENANT: &str = "00000000-0000-4000-8000-000000000002";
/// The tenant's client application and its service principal.
const CLIENT: &str = "00000000-0000-4000-8000-000000000003";
const CLIENT_PRINCIPAL: &str = "00000000-0000-4000-8000-000000000004";
/// A fictional client secret.
const CLIENT_SECRET: &str = "fictional-client-secret";
/// Microsoft Graph's application ID and its `User.Read.All` application permission.
const GRAPH: &str = "00000003-0000-0000-c000-000000000000";
const USER_READ_ALL: &str = "df021288-bdef-4463-88db-98f22de89214";
/// The Azure Key Vault application ID, which the vault accepts as a token's audience.
const VAULT: &str = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";

/// The requests that carry a valid token, in the order each sample sends them. The first
/// request to each provider after the executable starts reads the authority's metadata. Key
/// Vault keeps that metadata for 300 seconds, so its second request reads none; Microsoft Graph
/// reads it for every request.
const SIGNED_IN: [Request<'static>; 4] = [
    Request {
        name: "request: Key Vault with a token, first",
        service: "keyVault",
        path: "/secrets/sample-secret?api-version=7.5",
        status: 404,
    },
    Request {
        name: "request: Key Vault with a token, second",
        service: "keyVault",
        path: "/secrets/sample-secret?api-version=7.5",
        status: 404,
    },
    Request {
        name: "request: Graph with a token, first",
        service: "graph",
        path: "/v1.0/users/00000000-0000-4000-8000-000000000005",
        status: 200,
    },
    Request {
        name: "request: Graph with a token, second",
        service: "graph",
        path: "/v1.0/users/00000000-0000-4000-8000-000000000005",
        status: 200,
    },
];

/// A moment of real time, which a benchmark measures between.
#[derive(Debug, Clone, Copy)]
struct Moment(Instant);

impl Moment {
    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark measures real elapsed time, which no injected clock models."
    )]
    fn now() -> Self {
        Self(Instant::now())
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "A benchmark measures real elapsed time, which no injected clock models."
    )]
    fn elapsed(self) -> Duration {
        self.0.elapsed()
    }

    /// The time from this moment until `end`.
    fn until(self, end: Self) -> Duration {
        end.0.saturating_duration_since(self.0)
    }
}

/// The status and body of a complete response, and the moment the listener closed its
/// connection.
struct Response {
    status: u16,
    body: Vec<u8>,
    ended: Moment,
}

/// A running `azure-double start` on free ports. Dropping it ends the process.
struct Instance {
    _process: Owned,
    hosts: Vec<Value>,
    /// The moment the whole ready line, with its line terminator, arrived.
    ready_at: Moment,
}

impl Instance {
    /// Starts the executable and waits for its ready line.
    fn start(executable: &Path) -> Result<Self, Box<dyn Error>> {
        let mut command = Command::new(executable);
        command
            .arg("start")
            .args(["--portal-port", "0", "--resource-manager-port", "0"])
            .args(["--authority-port", "0", "--graph-port", "0"])
            .args(["--key-vault-port", "0", "--output", "json"]);
        Self::ready(command, READY_LIMIT)
    }

    /// Starts the command and waits up to `limit` for its ready line, a line that ends with a
    /// line terminator. The process has ended when this returns an error.
    fn ready(mut command: Command, limit: Duration) -> Result<Self, Box<dyn Error>> {
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| {
                let program = command.get_program().display();
                format!("could not start {program}: {error}")
            })?;
        let mut process = Owned(child);
        let stdout = process
            .0
            .stdout
            .take()
            .ok_or("azure-double has no standard output")?;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read = BufReader::new(stdout).read_line(&mut line);
            // The time is taken as the line arrives, before anything parses it.
            let _ = sender.send(read.map(|_| (line, Moment::now())));
        });
        let (line, ready_at) = match receiver.recv_timeout(limit) {
            Ok(Ok((line, ready_at))) if line.ends_with('\n') => (line, ready_at),
            Ok(Ok((line, _))) if !line.is_empty() => {
                return Err("azure-double's ready line ends without a line terminator".into());
            }
            _ => {
                let limit = limit.as_millis();
                return Err(format!("azure-double printed no ready line in {limit} ms").into());
            }
        };
        let mut ready: Value = serde_json::from_str(&line)?;
        let Value::Array(hosts) = ready["hosts"].take() else {
            return Err("the ready line has no hosts".into());
        };
        Ok(Self {
            _process: process,
            hosts,
            ready_at,
        })
    }

    /// Returns the address a listener binds and the `Host` header that reaches it.
    fn listener(&self, service: &str) -> Result<(String, String), Box<dyn Error>> {
        let host = self
            .hosts
            .iter()
            .find(|host| host["service"] == service)
            .ok_or_else(|| format!("the ready line lists no {service} listener"))?;
        let port = host["port"].as_u64().ok_or("a listener has no port")?;
        let bind = host["bind"][0]
            .as_str()
            .ok_or("a listener has no address")?;
        let name = host["host"].as_str().ok_or("a listener has no host")?;
        Ok((format!("{bind}:{port}"), format!("{name}:{port}")))
    }

    /// Sends one request to a listener and returns its complete response.
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<Response, Box<dyn Error>> {
        // Only a request with a body declares one, so a GET sends no body headers.
        let headers = if body.is_empty() {
            String::new()
        } else {
            let length = body.len();
            format!("Content-Type: application/json\r\nContent-Length: {length}\r\n")
        };
        self.request(service, method, path, &headers, body)
    }

    /// Sends one request with `headers`, each ending with a line terminator, to a listener and
    /// returns its complete response.
    fn request(
        &self,
        service: &str,
        method: &str,
        path: &str,
        headers: &str,
        body: &str,
    ) -> Result<Response, Box<dyn Error>> {
        let (address, host) = self.listener(service)?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n{body}"
        );
        status(&address, request.as_bytes())
            .map_err(|error| format!("{method} {path} on {service}: {error}").into())
    }
}

/// Sends a request on a new connection and returns the complete response. The response's
/// moment is when the connection closed, before its framing and status are checked.
fn status(address: &str, request: &[u8]) -> Result<Response, Box<dyn Error>> {
    let (response, ended) = exchange(address, request, EXCHANGE_LIMIT)?;
    let status = complete(&response)?;
    // `complete` found the end of the header, so the body follows it.
    let body = response
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .map_or_else(Vec::new, |end| response[end + 4..].to_vec());
    Ok(Response {
        status,
        body,
        ended,
    })
}

/// Sends a request on a new connection and returns everything the listener answers before it
/// closes the connection, and the moment it closed. Connecting, sending, and reading together
/// take at most `limit`.
fn exchange(
    address: &str,
    request: &[u8],
    limit: Duration,
) -> Result<(Vec<u8>, Moment), Box<dyn Error>> {
    let late = || format!("no complete response in {} ms", limit.as_millis());
    let started = Moment::now();
    let left = || {
        limit
            .checked_sub(started.elapsed())
            .filter(|left| !left.is_zero())
    };
    let socket = address
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| format!("{address} is no socket address"))?;
    let mut stream = TcpStream::connect_timeout(&socket, limit)?;
    stream.set_write_timeout(Some(left().ok_or_else(late)?))?;
    stream.write_all(request)?;
    let mut response = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        stream.set_read_timeout(Some(left().ok_or_else(late)?))?;
        match stream.read(&mut buffer) {
            Ok(0) => return Ok((response, Moment::now())),
            Ok(read) => response.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(late().into());
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Returns the status of an HTTP/1.1 response that ended when the listener closed the
/// connection. Fails unless the header is complete and the body is as long as its
/// `Content-Length` declares, or ends with the last chunk of a chunked body. A response that
/// declares neither ends when the connection closes, so its body is always complete.
fn complete(response: &[u8]) -> Result<u16, String> {
    let end = response
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .ok_or("the response ends before its header does")?;
    let head = String::from_utf8_lossy(&response[..end]);
    let body = &response[end + 4..];
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..5))
        .and_then(|status| status.parse().ok())
        .ok_or_else(|| format!("the response has no HTTP/1 status line: {status_line}"))?;
    let (mut length, mut chunked) = (None, false);
    for line in lines {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(
                value
                    .parse::<usize>()
                    .map_err(|error| format!("the response's Content-Length {value}: {error}"))?,
            );
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.to_ascii_lowercase().ends_with("chunked");
        }
    }
    if chunked {
        chunked_body(body)?;
    } else if let Some(length) = length
        && body.len() != length
    {
        return Err(format!(
            "the response declares a {length}-byte body and has {} bytes",
            body.len()
        ));
    }
    Ok(status)
}

/// Fails unless a chunked body ends with its last chunk, any trailer fields, and the empty line
/// after them, with nothing after that line.
fn chunked_body(mut body: &[u8]) -> Result<(), String> {
    let incomplete = || "the response's chunked body ends before its last chunk".to_owned();
    loop {
        let line = body
            .windows(2)
            .position(|bytes| bytes == b"\r\n")
            .ok_or_else(incomplete)?;
        let size = std::str::from_utf8(&body[..line])
            .ok()
            .and_then(|line| line.split(';').next())
            .and_then(|size| usize::from_str_radix(size.trim(), 16).ok())
            .ok_or_else(incomplete)?;
        body = &body[line + 2..];
        if size == 0 {
            break;
        }
        let end = size
            .checked_add(2)
            .filter(|&end| body.get(size..end) == Some(b"\r\n"))
            .ok_or_else(incomplete)?;
        body = &body[end..];
    }
    // Each trailer field is one line, and an empty line ends the body.
    loop {
        let line = body
            .windows(2)
            .position(|bytes| bytes == b"\r\n")
            .ok_or_else(incomplete)?;
        body = &body[line + 2..];
        if line == 0 {
            break;
        }
    }
    if body.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the response has {} bytes after its chunked body's last chunk",
            body.len()
        ))
    }
}

/// Times starting the executable until its ready line arrives, and until the portal's response
/// to its first request ends. Both times start as the task starts the process. The first ends
/// before the task parses the ready line. The second includes that parsing and sending the
/// request, and ends before the task checks the response.
pub(super) fn startup(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    for _ in 0..samples {
        let started = Moment::now();
        let instance = Instance::start(executable)?;
        let response = instance.send("portal", "GET", REQUESTS[0].path, "")?;
        expect(&REQUESTS[0], response.status)?;
        measurements.add("startup: ready line", started.until(instance.ready_at));
        measurements.add("startup: first response", started.until(response.ended));
    }
    Ok(())
}

/// Something that sends one request to a listener and returns its complete response.
trait Listeners {
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<Response, Box<dyn Error>>;
}

impl Listeners for Instance {
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<Response, Box<dyn Error>> {
        Instance::send(self, service, method, path, body)
    }
}

/// Times each request in `REQUESTS` against one running instance.
pub(super) fn requests(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    requests_to(&Instance::start(executable)?, samples, measurements)
}

/// Imports the tenant, requests its signing keys once without timing it, and only then times
/// each request in `REQUESTS`, one sample of each in turn. Whatever work the tenant's first
/// keys request does, no timed request is that first one. Nothing is timed unless that first
/// keys request answers 200. Each time ends when the listener closes the connection, before
/// the task checks the response.
fn requests_to(
    listeners: &impl Listeners,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    import(listeners, tenant!())?;
    let keys = &REQUESTS[2];
    let response = listeners.send(keys.service, "GET", keys.path, "")?;
    expect(keys, response.status)?;
    for _ in 0..samples {
        for request in &REQUESTS {
            timed(listeners, request, measurements)?;
        }
    }
    Ok(())
}

/// Times the first signing-keys request for each of `samples` tenants, each imported just
/// before its request.
pub(super) fn first_keys(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    let instance = Instance::start(executable)?;
    for sample in 0..samples {
        let tenant = format!("00000000-0000-4000-9000-{sample:012x}");
        import(&instance, &tenant)?;
        let path = format!("/{tenant}/discovery/v2.0/keys");
        let request = Request {
            name: FIRST_KEYS,
            service: "authority",
            path: &path,
            status: 200,
        };
        timed(&instance, &request, measurements)?;
    }
    Ok(())
}

/// Times each request in `SIGNED_IN`, in a new process for each sample. Before it times
/// anything, a sample imports the signed-in tenant, points the vault at the process's
/// authority, and gets a client-credentials token for Key Vault and one for Microsoft Graph, so
/// the tenant's signing key exists and no timed request signs in.
pub(super) fn signed_in(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    for _ in 0..samples {
        let instance = Instance::start(executable)?;
        let document = json!({ "document": signed_in_tenant() }).to_string();
        let response = instance.send("portal", "POST", "/api/management/tenants", &document)?;
        succeeded("importing the signed-in tenant", &response)?;
        let (_, authority) = instance.listener("authority")?;
        let configuration = json!({ "document": {
            "tenant": SIGNED_IN_TENANT,
            "authority": format!("http://{authority}/"),
            "grants": { CLIENT_PRINCIPAL: ["get"] },
        }})
        .to_string();
        let path = "/api/management/key-vault/configuration";
        let response = instance.send("portal", "PUT", path, &configuration)?;
        succeeded("configuring the vault", &response)?;
        let vault = token(&instance, &format!("{VAULT}/.default"))?;
        let graph = token(&instance, "https://graph.microsoft.com/.default")?;
        for (request, token) in SIGNED_IN.iter().zip([&vault, &vault, &graph, &graph]) {
            let headers = format!("Authorization: Bearer {token}\r\n");
            let started = Moment::now();
            let response = instance.request(request.service, "GET", request.path, &headers, "")?;
            expect(request, response.status)?;
            measurements.add(request.name, started.until(response.ended));
        }
    }
    Ok(())
}

/// The signed-in tenant: one member user, and a client that holds Microsoft Graph's
/// `User.Read.All` application role and a client secret.
fn signed_in_tenant() -> Value {
    json!({
        "organization": { "id": SIGNED_IN_TENANT,
            "verifiedDomains": [{ "name": "tenant.example" }] },
        "users": [{ "id": "00000000-0000-4000-8000-000000000005", "accountEnabled": true,
            "userType": "Member", "displayName": "Fictional Member",
            "userPrincipalName": "member@tenant.example" }],
        "applications": [{ "id": CLIENT, "appId": CLIENT, "passwordCredentials": [{
            "keyId": "00000000-0000-4000-8000-000000000006", "secretText": CLIENT_SECRET,
            "startDateTime": "2020-01-01T00:00:00Z", "endDateTime": "2099-01-01T00:00:00Z" }] }],
        "servicePrincipals": [
            { "id": CLIENT_PRINCIPAL, "appId": CLIENT },
            { "id": "00000000-0000-4000-8000-000000000007", "appId": VAULT },
            { "id": "00000000-0000-4000-8000-000000000008", "appId": GRAPH,
                "servicePrincipalNames":
                    [GRAPH, "https://graph.microsoft.com", "https://graph.microsoft.com/"],
                "appRoles": [{ "id": USER_READ_ALL, "value": "User.Read.All", "isEnabled": true,
                    "allowedMemberTypes": ["Application"] }] }],
        "appRoleAssignments": [{ "id": "graph-reader", "principalId": CLIENT_PRINCIPAL,
            "resourceId": "00000000-0000-4000-8000-000000000008", "appRoleId": USER_READ_ALL }]
    })
}

/// Gets a client-credentials token for `scope` from the instance's authority for the signed-in
/// tenant.
fn token(instance: &Instance, scope: &str) -> Result<String, Box<dyn Error>> {
    let scope = scope.replace(':', "%3A").replace('/', "%2F");
    let body = format!(
        "grant_type=client_credentials&client_id={CLIENT}&client_secret={CLIENT_SECRET}&scope={scope}"
    );
    let length = body.len();
    let headers =
        format!("Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {length}\r\n");
    let path = format!("/{SIGNED_IN_TENANT}/oauth2/v2.0/token");
    let response = instance.request("authority", "POST", &path, &headers, &body)?;
    succeeded("getting a token", &response)?;
    let answer: Value = serde_json::from_slice(&response.body)
        .map_err(|error| format!("the token response isn't JSON: {error}"))?;
    answer["access_token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "the token response has no access token".into())
}

/// Fails unless `response` answered 200, naming `what` and its body.
fn succeeded(what: &str, response: &Response) -> Result<(), Box<dyn Error>> {
    if response.status == 200 {
        Ok(())
    } else {
        let status = response.status;
        let body = String::from_utf8_lossy(&response.body);
        Err(format!("{what} answered {status}: {body}").into())
    }
}

/// Sends `request` as a `GET`, checks its status, and only then adds the time from sending it
/// until the listener closed the connection.
fn timed(
    listeners: &impl Listeners,
    request: &Request<'_>,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    let started = Moment::now();
    let response = listeners.send(request.service, "GET", request.path, "")?;
    expect(request, response.status)?;
    measurements.add(request.name, started.until(response.ended));
    Ok(())
}

/// Imports a tenant with only an organization ID.
fn import(instance: &impl Listeners, tenant: &str) -> Result<(), Box<dyn Error>> {
    let document = format!(r#"{{"document":{{"organization":{{"id":"{tenant}"}}}}}}"#);
    let response = instance.send("portal", "POST", "/api/management/tenants", &document)?;
    let status = response.status;
    if status == 200 {
        Ok(())
    } else {
        Err(format!("importing tenant {tenant} answered {status}").into())
    }
}

fn expect(request: &Request<'_>, status: u16) -> Result<(), Box<dyn Error>> {
    if status == request.status {
        Ok(())
    } else {
        Err(format!(
            "{}: GET {} answered {status}, expected {}",
            request.name, request.path, request.status
        )
        .into())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::net::TcpListener;

    use super::*;
    use crate::bench::tests::{running, shell};

    /// Starts a loopback listener that reads one request, sends `response`, and closes the
    /// connection, and returns the status the benchmark reads from it.
    fn answer(response: &'static [u8]) -> Result<u16, String> {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener
            .local_addr()
            .expect("the bound address")
            .to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            let mut request = [0; 18];
            stream
                .read_exact(&mut request)
                .expect("the request arrives");
            stream.write_all(response).expect("the response is sent");
        });
        let status = status(&address, b"GET / HTTP/1.1\r\n\r\n")
            .map(|response| response.status)
            .map_err(|error| error.to_string());
        server.join().expect("the listener ends");
        status
    }

    #[test]
    fn a_complete_response_gives_its_status() {
        assert_eq!(answer(b"HTTP/1.1 204 No Content\r\n\r\n"), Ok(204));
        assert_eq!(
            answer(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc"),
            Ok(200)
        );
    }

    #[test]
    fn a_response_that_closes_before_its_body_ends_fails() {
        assert_eq!(
            answer(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc"),
            Err("the response declares a 10-byte body and has 3 bytes".to_owned())
        );
        assert_eq!(
            answer(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\n"),
            Err("the response ends before its header does".to_owned())
        );
    }

    #[test]
    fn a_chunked_body_is_complete_only_with_its_last_chunk() {
        let head = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
        let truncated = Err("the response's chunked body ends before its last chunk".to_owned());
        for (body, expected) in [
            ("3\r\nabc\r\n0\r\n\r\n", Ok(200)),
            ("3;name=value\r\nabc\r\n0\r\nTrailer: x\r\n\r\n", Ok(200)),
            ("3\r\nabc\r\n", truncated.clone()),
            ("5\r\nabc", truncated.clone()),
            ("0\r\n", truncated.clone()),
            ("0\r\nTrailer: x\r\n", truncated.clone()),
            ("ffffffffffffffff\r\nabc", truncated.clone()),
        ] {
            let response = format!("{head}{body}");
            assert_eq!(complete(response.as_bytes()), expected, "{body:?}");
        }
    }

    #[test]
    fn an_exchange_with_a_listener_that_never_answers_ends_at_its_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener
            .local_addr()
            .expect("the bound address")
            .to_string();

        let error = exchange(
            &address,
            b"GET / HTTP/1.1\r\n\r\n",
            Duration::from_millis(200),
        )
        .expect_err("no response arrives");

        assert_eq!(error.to_string(), "no complete response in 200 ms");
    }

    #[test]
    fn an_exchange_with_a_listener_that_answers_too_slowly_ends_at_its_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener
            .local_addr()
            .expect("the bound address")
            .to_string();
        let slow = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            // Each write arrives within the limit, and together they exceed it.
            while stream.write_all(b"H").is_ok() {
                thread::sleep(Duration::from_millis(50));
            }
        });

        let error = exchange(
            &address,
            b"GET / HTTP/1.1\r\n\r\n",
            Duration::from_millis(300),
        )
        .expect_err("the response never completes");

        assert_eq!(error.to_string(), "no complete response in 300 ms");
        slow.join()
            .expect("the listener stops once the connection closes");
    }

    /// Writes an executable shell script. A child process writes it, so no process that another
    /// test thread starts holds the file open for writing when the script runs.
    fn script(path: &Path, text: &str) {
        let mut writer = Command::new("/bin/sh")
            .args(["-c", r#"cat > "$0" && chmod 700 "$0""#])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .expect("the shell starts");
        writer
            .stdin
            .take()
            .expect("the shell reads the script")
            .write_all(text.as_bytes())
            .expect("the script is sent");
        assert!(writer.wait().expect("the shell ends").success());
    }

    /// Removes a temporary directory when dropped, also when an assertion fails.
    struct TempDir(std::path::PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn startup_fails_when_the_portal_answers_with_another_status() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("the bound address").port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a connection");
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            while reader.read_line(&mut line).expect("the request arrives") > 2 {
                line.clear();
            }
            (&stream)
                .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n")
                .expect("the response is sent");
        });
        let dir = TempDir(
            std::env::temp_dir().join(format!("xtask-bench-{}-portal-500", std::process::id())),
        );
        std::fs::create_dir_all(&dir.0).expect("a temporary directory");
        let executable = dir.0.join("azure-double");
        // The stand-in prints a ready line whose portal is the listener above, then waits.
        let ready = serde_json::json!({"hosts": [{
            "service": "portal",
            "port": port,
            "bind": ["127.0.0.1"],
            "host": "localhost",
        }]});
        script(
            &executable,
            &format!("#!/bin/sh\necho '{ready}'\nexec sleep 600\n"),
        );

        let error = startup(&executable, 1, &mut Measurements::default())
            .expect_err("the portal answers 500");

        assert_eq!(
            error.to_string(),
            "request: portal status: GET /api/status answered 500, expected 200"
        );
        server.join().expect("the listener ends");
    }

    #[test]
    fn a_chunked_body_with_data_after_its_last_chunk_fails() {
        let head = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";
        for (body, extra) in [
            ("3\r\nabc\r\n0\r\n\r\nextra", 5),
            ("0\r\nTrailer: x\r\n\r\n\r\n", 2),
            ("0\r\n\r\nHTTP/1.1 200 OK\r\n\r\n", 19),
        ] {
            let response = format!("{head}{body}");
            assert_eq!(
                complete(response.as_bytes()),
                Err(format!(
                    "the response has {extra} bytes after its chunked body's last chunk"
                )),
                "{body:?}"
            );
        }
    }

    #[test]
    fn a_process_that_prints_no_ready_line_in_time_is_ended() {
        // The line has no terminator, and the process keeps its output open.
        let (command, process) = shell("no-ready-line", r#"printf '{"hosts":[]}'; exec sleep 600"#);

        let error = Instance::ready(command, Duration::from_millis(200))
            .err()
            .expect("no ready line arrives");

        assert_eq!(
            error.to_string(),
            "azure-double printed no ready line in 200 ms"
        );
        assert!(!running(&process), "the process still runs");
    }

    #[test]
    fn a_ready_line_without_a_line_terminator_is_rejected() {
        let (command, process) = shell("unterminated", r#"printf '{"hosts":[]}'"#);

        let error = Instance::ready(command, READY_LIMIT)
            .err()
            .expect("the ready line is rejected");

        assert_eq!(
            error.to_string(),
            "azure-double's ready line ends without a line terminator"
        );
        assert!(!running(&process), "the process still runs");
    }

    /// Records each request in order and answers it with the status its request expects, except
    /// that requests for `fails` answer 500.
    struct Recorder {
        sent: std::cell::RefCell<Vec<String>>,
        fails: &'static str,
    }

    impl Recorder {
        fn failing(fails: &'static str) -> Self {
            Self {
                sent: std::cell::RefCell::default(),
                fails,
            }
        }
    }

    impl Listeners for Recorder {
        fn send(
            &self,
            service: &str,
            method: &str,
            path: &str,
            _: &str,
        ) -> Result<Response, Box<dyn Error>> {
            self.sent
                .borrow_mut()
                .push(format!("{method} {service} {path}"));
            let expected = REQUESTS.iter().find(|request| request.path == path);
            let status = if path == self.fails {
                500
            } else {
                expected.map_or(200, |request| request.status)
            };
            Ok(Response {
                status,
                body: Vec::new(),
                ended: Moment::now(),
            })
        }
    }

    const KEYS: &str = concat!("GET authority /", tenant!(), "/discovery/v2.0/keys");

    #[test]
    fn the_tenant_is_imported_and_its_keys_requested_before_any_timed_request() {
        let recorder = Recorder::failing("");
        let mut measurements = Measurements::default();

        requests_to(&recorder, 2, &mut measurements).expect("every request answers as expected");

        let round: Vec<String> = REQUESTS
            .iter()
            .map(|request| format!("GET {} {}", request.service, request.path))
            .collect();
        let mut expected = vec![
            "POST portal /api/management/tenants".to_owned(),
            KEYS.to_owned(),
        ];
        expected.extend(round.iter().cloned());
        expected.extend(round);
        assert_eq!(*recorder.sent.borrow(), expected);
        // The request before the first round is not a sample.
        let samples: Vec<usize> = measurements
            .0
            .iter()
            .map(|measurement| measurement.samples.len())
            .collect();
        assert_eq!(samples, [2; REQUESTS.len()]);
    }

    #[test]
    fn nothing_is_timed_when_the_first_keys_request_fails() {
        let recorder = Recorder::failing(REQUESTS[2].path);
        let mut measurements = Measurements::default();

        let error = requests_to(&recorder, 2, &mut measurements).expect_err("the keys answer 500");

        assert!(
            error.to_string().contains("answered 500, expected 200"),
            "{error}"
        );
        assert_eq!(
            *recorder.sent.borrow(),
            ["POST portal /api/management/tenants", KEYS]
        );
        assert!(measurements.0.is_empty());
    }

    #[test]
    fn a_process_whose_ready_line_has_no_hosts_is_ended() {
        let (command, process) = shell("ready-line", "echo '{}'; exec sleep 600");

        let error = Instance::ready(command, READY_LIMIT)
            .err()
            .expect("the ready line is rejected");

        assert_eq!(error.to_string(), "the ready line has no hosts");
        assert!(!running(&process), "the process still runs");
    }
}
