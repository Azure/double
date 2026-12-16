//! Times the startup and the requests of a running `azure-double` executable.
//!
//! Each request opens a new connection and sends `Connection: close`, as a client without a
//! connection pool does, and the benchmark checks its status, so it never times an error the
//! request wasn't meant to get.

use std::error::Error;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::{Measurements, Owned, Stopwatch};

/// How long the executable may take to print its ready line.
const READY_LIMIT: Duration = Duration::from_secs(10);
/// How long one request may take, from connecting until the listener closes the connection.
const EXCHANGE_LIMIT: Duration = Duration::from_secs(10);
/// A fictional tenant that the authority's request reads.
macro_rules! tenant {
    () => {
        "00000000-0000-4000-8000-000000000001"
    };
}

/// One request the benchmark repeats against a listener.
struct Request {
    name: &'static str,
    service: &'static str,
    path: &'static str,
    status: u16,
}

const REQUESTS: [Request; 6] = [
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

/// A running `azure-double start` on free ports. Dropping it ends the process.
struct Instance {
    _process: Owned,
    hosts: Vec<Value>,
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
        Self::ready(command)
    }

    /// Starts the command and waits for its ready line. The process ends when this returns an
    /// error.
    fn ready(mut command: Command) -> Result<Self, Box<dyn Error>> {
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
            let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
            let _ = sender.send(read);
        });
        let line = match receiver.recv_timeout(READY_LIMIT) {
            Ok(Ok(line)) if !line.is_empty() => line,
            _ => return Err("azure-double printed no ready line in 10 seconds".into()),
        };
        let mut ready: Value = serde_json::from_str(&line)?;
        let Value::Array(hosts) = ready["hosts"].take() else {
            return Err("the ready line has no hosts".into());
        };
        Ok(Self {
            _process: process,
            hosts,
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

    /// Sends one request to a listener and returns its status.
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<u16, Box<dyn Error>> {
        let (address, host) = self.listener(service)?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let response = exchange(&address, request.as_bytes(), EXCHANGE_LIMIT)
            .map_err(|error| format!("{method} {path} on {service}: {error}"))?;
        let head = String::from_utf8_lossy(&response[..response.len().min(32)]).into_owned();
        head.split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok())
            .ok_or_else(|| format!("{service} sent no HTTP status: {head}").into())
    }
}

/// Sends a request on a new connection and returns everything the listener answers before it
/// closes the connection. Connecting, sending, and reading together take at most `limit`.
fn exchange(address: &str, request: &[u8], limit: Duration) -> Result<Vec<u8>, Box<dyn Error>> {
    let late = || format!("no complete response in {} ms", limit.as_millis());
    let stopwatch = Stopwatch::start();
    let left = || {
        limit
            .checked_sub(stopwatch.elapsed())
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
            Ok(0) => return Ok(response),
            Ok(read) => response.extend_from_slice(&buffer[..read]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(late().into());
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Times starting the executable until it prints its ready line, and until the portal answers
/// its first request.
pub(super) fn startup(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    for _ in 0..samples {
        let stopwatch = Stopwatch::start();
        let instance = Instance::start(executable)?;
        measurements.add("startup: ready line", stopwatch.elapsed());
        expect(
            &REQUESTS[0],
            instance.send("portal", "GET", REQUESTS[0].path, "")?,
        )?;
        measurements.add("startup: first response", stopwatch.elapsed());
    }
    Ok(())
}

/// Something that sends one request to a listener and returns its status.
trait Listeners {
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<u16, Box<dyn Error>>;
}

impl Listeners for Instance {
    fn send(
        &self,
        service: &str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<u16, Box<dyn Error>> {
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
/// each request in `REQUESTS`, one sample of each in turn. The tenant's first keys request
/// creates its signing key, so no timed request does. Nothing is timed unless that first keys
/// request answers 200.
fn requests_to(
    listeners: &impl Listeners,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    import(listeners, tenant!())?;
    let keys = &REQUESTS[2];
    expect(keys, listeners.send(keys.service, "GET", keys.path, "")?)?;
    for _ in 0..samples {
        for request in &REQUESTS {
            let stopwatch = Stopwatch::start();
            let status = listeners.send(request.service, "GET", request.path, "")?;
            measurements.add(request.name, stopwatch.elapsed());
            expect(request, status)?;
        }
    }
    Ok(())
}

/// Times the first signing-keys request for each of `samples` new tenants, which creates the
/// tenant's signing key.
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
        let stopwatch = Stopwatch::start();
        let status = instance.send("authority", "GET", &path, "")?;
        measurements.add(
            "request: authority signing keys, first for a tenant",
            stopwatch.elapsed(),
        );
        if status != 200 {
            return Err(format!("GET {path} answered {status}, expected 200").into());
        }
    }
    Ok(())
}

/// Imports a tenant with only an organization ID.
fn import(instance: &impl Listeners, tenant: &str) -> Result<(), Box<dyn Error>> {
    let document = format!(r#"{{"document":{{"organization":{{"id":"{tenant}"}}}}}}"#);
    let status = instance.send("portal", "POST", "/api/management/tenants", &document)?;
    if status == 200 {
        Ok(())
    } else {
        Err(format!("importing tenant {tenant} answered {status}").into())
    }
}

fn expect(request: &Request, status: u16) -> Result<(), Box<dyn Error>> {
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

    #[test]
    fn an_exchange_returns_the_response_of_a_listener_that_closes() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = listener
            .local_addr()
            .expect("the bound address")
            .to_string();
        let answer = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            let mut request = [0; 18];
            stream
                .read_exact(&mut request)
                .expect("the request arrives");
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\n\r\n")
                .expect("the response is sent");
        });

        let response = exchange(&address, b"GET / HTTP/1.1\r\n\r\n", Duration::from_secs(5))
            .expect("the listener answers");

        assert_eq!(response, b"HTTP/1.1 204 No Content\r\n\r\n");
        answer.join().expect("the listener ends");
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
        ) -> Result<u16, Box<dyn Error>> {
            self.sent
                .borrow_mut()
                .push(format!("{method} {service} {path}"));
            if path == self.fails {
                return Ok(500);
            }
            let expected = REQUESTS.iter().find(|request| request.path == path);
            Ok(expected.map_or(200, |request| request.status))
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

        let error = Instance::ready(command)
            .err()
            .expect("the ready line is rejected");

        assert_eq!(error.to_string(), "the ready line has no hosts");
        assert!(!running(&process), "the process still runs");
    }
}
