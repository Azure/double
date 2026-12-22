//! The name recorder, the environment probes, and the control listener that run in the
//! product's network namespace.
//!
//! The acceptance check runs this program from the suite's `tools` image, which
//! [the Containerfile](../Containerfile) builds. It uses only the standard library, so `rustc`
//! builds it with no crates. It has six modes:
//!
//! - `recorder HOST...` answers DNS lookups on 127.0.0.1, UDP port 53. Each `HOST` resolves to
//!   127.0.0.1, every other name is reported as not existing, and nothing is forwarded. It
//!   prints each lookup as a JSON line.
//! - `boundary SECONDS PORT...` waits up to `SECONDS` for each loopback port to accept a
//!   connection, then tries external addresses and a public name lookup. It looks up [`MARKER`]
//!   last, so the recorder's log shows where client lookups begin.
//! - `readiness SECONDS PORT...` only waits for the ports.
//! - `control PORT` listens on `PORT` on 127.0.0.1 and `::1` and closes each connection as soon
//!   as it accepts it, so no request gets an answer. The acceptance check runs it as the control
//!   product. Once it listens, it prints the port on standard output; `PORT` 0 takes a free one.
//!   IPv6 may be off in the namespace, so an address it can't bind is reported on standard
//!   error, and the mode fails when it binds neither address, or when `PORT` is 0 and it can't
//!   get a free port on both that way.
//! - `hold` sleeps until it is stopped. With no network of its own, it owns the run's network
//!   namespace while the address setup runs, before the product joins.
//! - `addresses ADDRESS...` adds each address, a link-local IPv4 address written bare or with a
//!   `/32` suffix, to the loopback interface with [`IP`]. It checks every argument before it adds
//!   any, and passes `ip` only fixed words and the addresses it parsed. It needs `NET_ADMIN`,
//!   which the acceptance check grants this mode's container alone.
//!
//! Both probes print one JSON object with what they observed and a list of findings.

mod link_local;

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::Duration;

use link_local::link_local;

/// The name the boundary probe looks up last, as `MARKER` in `main.rs`.
const MARKER: &str = "boundary.acceptance.invalid";
/// The external addresses the boundary probe tries on port 443.
const EXTERNAL: [&str; 2] = ["1.1.1.1", "2606:4700:4700::1111"];
/// The pause between attempts while a probe waits.
const PAUSE: Duration = Duration::from_millis(500);
/// The iproute2 program the `addresses` mode runs, installed in the tools image.
const IP: &str = "/usr/sbin/ip";
/// How many free ports `control 0` tries before it gives up.
const PORT_ATTEMPTS: u32 = 16;

#[expect(
    clippy::disallowed_methods,
    reason = "tooling reads its configuration from its own command line and environment"
)]
fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.split_first() {
        Some((mode, hosts)) if mode == "recorder" => record(hosts),
        Some((mode, rest)) if mode == "boundary" || mode == "readiness" => probe(mode, rest),
        Some((mode, rest)) if mode == "control" => control(rest),
        Some((mode, [])) if mode == "hold" => hold(),
        Some((mode, rest)) if mode == "addresses" && !rest.is_empty() => addresses(rest),
        _ => Err(
            "usage: acceptance-tools recorder HOST... | boundary|readiness SECONDS PORT... \
             | control PORT | hold | addresses ADDRESS..."
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::from(2)
        }
    }
}

/// Sleeps until the engine stops the container.
fn hold() -> ! {
    loop {
        thread::park();
    }
}

/// Adds each address to the loopback interface, after every one of them parses.
fn addresses(args: &[String]) -> Result<(), String> {
    let parsed = args
        .iter()
        .map(|a| link_local(a))
        .collect::<Result<BTreeSet<_>, _>>()?;
    for address in parsed {
        let prefix = format!("{address}/32");
        let status = Command::new(IP)
            .args(["address", "add", &prefix, "dev", "lo", "scope", "host"])
            .status()
            .map_err(|e| format!("{IP}: {e}"))?;
        if !status.success() {
            return Err(format!("{IP} could not add {prefix} to lo: {status}"));
        }
        writeln!(io::stdout(), "added {prefix} to lo").map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A DNS question: the name in lowercase, its record type, and where the question ends.
#[derive(Debug, PartialEq, Eq)]
struct Question {
    name: String,
    kind: u16,
    end: usize,
}

/// Reads the first question of a DNS query, or `None` when the query is too short.
fn question(query: &[u8]) -> Option<Question> {
    let mut labels = Vec::new();
    let mut at = 12;
    loop {
        let length = usize::from(*query.get(at)?);
        if length == 0 {
            break;
        }
        let label = query.get(at + 1..at + 1 + length)?;
        labels.push(
            label
                .iter()
                .map(|&b| {
                    if b.is_ascii() {
                        char::from(b)
                    } else {
                        '\u{fffd}'
                    }
                })
                .collect::<String>(),
        );
        at += 1 + length;
    }
    let kind = query.get(at + 1..at + 5)?;
    Some(Question {
        name: labels.join(".").to_lowercase(),
        kind: u16::from_be_bytes([kind[0], kind[1]]),
        end: at + 5,
    })
}

/// Builds the response to a query and the answer to log: `127.0.0.1` for an address lookup of
/// a suite host, `no address` for another record type of a suite host, and `not found` for any
/// other name.
fn respond(query: &[u8], found: &Question, hosts: &BTreeSet<String>) -> (Vec<u8>, &'static str) {
    let known = hosts.contains(&found.name);
    let address = known && found.kind == 1;
    let mut response = query[..2].to_vec();
    // A response with recursion available, and either no error or "name does not exist".
    response.extend(if known { [0x81, 0x80] } else { [0x81, 0x83] });
    response.extend([0, 1, 0, u8::from(address), 0, 0, 0, 0]);
    response.extend(&query[12..found.end]);
    if address {
        // A pointer to the question's name, type A, class IN, a 60 second TTL, and 127.0.0.1.
        response.extend([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 0x3c, 0, 4, 127, 0, 0, 1]);
    }
    let answer = if address {
        "127.0.0.1"
    } else if known {
        "no address"
    } else {
        "not found"
    };
    (response, answer)
}

/// Answers lookups until the container stops.
fn record(hosts: &[String]) -> Result<(), String> {
    let hosts: BTreeSet<String> = hosts
        .iter()
        .map(|h| h.to_lowercase().trim_end_matches('.').to_owned())
        .collect();
    let server = UdpSocket::bind(("127.0.0.1", 53)).map_err(|e| format!("bind port 53: {e}"))?;
    let mut buffer = [0; 512];
    loop {
        let (size, client) = server.recv_from(&mut buffer).map_err(|e| e.to_string())?;
        let query = &buffer[..size];
        let Some(found) = question(query) else {
            continue;
        };
        let (response, answer) = respond(query, &found, &hosts);
        let line = format!(
            "{{\"name\":{},\"type\":{},\"answer\":{}}}",
            quote(&found.name),
            found.kind,
            quote(answer)
        );
        writeln!(io::stdout(), "{line}").map_err(|e| e.to_string())?;
        let _ = server.send_to(&response, client);
    }
}

/// Waits for the ports and, in `boundary` mode, tries to leave the namespace, then prints what
/// it observed.
fn probe(mode: &str, args: &[String]) -> Result<(), String> {
    let (seconds, ports) = args.split_first().ok_or("give a wait in seconds")?;
    let seconds: f64 = seconds.parse().map_err(|e| format!("{seconds}: {e}"))?;
    let ports = ports
        .iter()
        .map(|p| p.parse().map_err(|e| format!("{p}: {e}")))
        .collect::<Result<Vec<u16>, String>>()?;
    // The wait is counted in attempts, one per pause, so the probe reads no clock.
    let attempts = (seconds / PAUSE.as_secs_f64()).ceil().max(0.0);
    let mut local = Vec::new();
    for port in ports {
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        local.push((
            port,
            retry(attempts, || connect(address), |r| r != "connected"),
        ));
    }
    let boundary = (mode == "boundary").then(|| {
        // Until the recorder answers, lookups fail as temporary.
        let name = retry(
            attempts,
            || lookup("example.com"),
            |r| r.starts_with("Temporary"),
        );
        let external = EXTERNAL
            .iter()
            .map(|a| {
                let address = a
                    .parse()
                    .map_or_else(|e| format!("{e}"), |ip| connect(SocketAddr::new(ip, 443)));
                ((*a).to_owned(), address)
            })
            .collect::<Vec<_>>();
        lookup(MARKER);
        (external, name)
    });
    let text = observation(seconds, &local, boundary.as_ref());
    writeln!(io::stdout(), "{text}").map_err(|e| e.to_string())
}

/// Closes every connection on the port until the container stops.
fn control(args: &[String]) -> Result<(), String> {
    let [port] = args else {
        return Err("give the product's port".into());
    };
    let port: u16 = port.parse().map_err(|e| format!("{port}: {e}"))?;
    let (listeners, failures) = listen(port, TcpListener::bind);
    for failure in &failures {
        writeln!(io::stderr(), "{failure}").map_err(|e| e.to_string())?;
    }
    let Some(first) = listeners.first() else {
        return Err(format!("no control listener on port {port}"));
    };
    let bound = first.local_addr().map_err(|e| e.to_string())?.port();
    writeln!(io::stdout(), "control listening on port {bound}").map_err(|e| e.to_string())?;
    let threads: Vec<_> = listeners
        .into_iter()
        .map(|listener| thread::spawn(move || close_each(&listener)))
        .collect();
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}

/// Binds `port` on 127.0.0.1 and `::1` with `bind`, and returns the listeners and a message for
/// each address it couldn't bind. For port 0, `::1` takes the port the system gave 127.0.0.1,
/// and both start again on another when `::1` has that one in use. It returns no listener when
/// 127.0.0.1 gets no port, or `::1` still has it in use on the last attempt.
fn listen(
    port: u16,
    mut bind: impl FnMut(SocketAddr) -> io::Result<TcpListener>,
) -> (Vec<TcpListener>, Vec<String>) {
    let mut attempts = 1;
    'ports: loop {
        let mut chosen = port;
        let mut listeners = Vec::new();
        let mut failures = Vec::new();
        for address in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            match bind(SocketAddr::new(address, chosen)) {
                Ok(listener) => {
                    chosen = listener.local_addr().map_or(chosen, |a| a.port());
                    listeners.push(listener);
                }
                Err(error)
                    if port == 0
                        && !listeners.is_empty()
                        && error.kind() == io::ErrorKind::AddrInUse
                        && attempts < PORT_ATTEMPTS =>
                {
                    attempts += 1;
                    continue 'ports;
                }
                Err(error) => {
                    failures.push(format!(
                        "no control listener on {address}:{chosen}: {}",
                        describe(&error)
                    ));
                    // A reported port 0 choice must not name a port another process may hold.
                    if port == 0 && (address.is_ipv4() || error.kind() == io::ErrorKind::AddrInUse)
                    {
                        return (Vec::new(), failures);
                    }
                }
            }
        }
        return (listeners, failures);
    }
}

/// Accepts each connection and closes it at once.
fn close_each(listener: &TcpListener) {
    for connection in listener.incoming() {
        if let Err(error) = connection {
            let _ = writeln!(io::stderr(), "accept: {}", describe(&error));
            thread::sleep(PAUSE);
        }
    }
}

/// Calls `attempt` until `again` is false for its result or the attempts run out.
fn retry(attempts: f64, attempt: impl Fn() -> String, again: impl Fn(&str) -> bool) -> String {
    let mut left = attempts;
    loop {
        let result = attempt();
        if !again(&result) || left < 1.0 {
            return result;
        }
        left -= 1.0;
        thread::sleep(PAUSE);
    }
}

/// The probe's JSON output: `observed` holds `local` and, for the boundary, `external` and the
/// public name lookup, and `findings` lists each problem.
fn observation(
    seconds: f64,
    local: &[(u16, String)],
    boundary: Option<&(Vec<(String, String)>, String)>,
) -> String {
    let mut findings = Vec::new();
    let mut observed = vec![(
        "local",
        object(local.iter().map(|(p, r)| (p.to_string(), r))),
    )];
    for (port, result) in local {
        if result != "connected" {
            findings.push(format!(
                "no listener on 127.0.0.1:{port} after {seconds} s: {result}"
            ));
        }
    }
    if let Some((external, name)) = boundary {
        observed.push((
            "external",
            object(external.iter().map(|(a, r)| (a.clone(), r))),
        ));
        observed.push(("public name example.com", quote(name)));
        for (address, result) in external {
            if result == "connected" {
                findings.push(format!("external connection to {address} succeeded"));
            }
        }
        if !name.ends_with("not known") {
            findings.push(format!("looking up example.com gave: {name}"));
        }
    }
    let observed: Vec<String> = observed
        .into_iter()
        .map(|(key, value)| format!("{}:{value}", quote(key)))
        .collect();
    let findings: Vec<String> = findings.iter().map(|f| quote(f)).collect();
    format!(
        "{{\"observed\":{{{}}},\"findings\":[{}]}}",
        observed.join(","),
        findings.join(",")
    )
}

fn object<'a>(entries: impl Iterator<Item = (String, &'a String)>) -> String {
    let entries: Vec<String> = entries
        .map(|(key, value)| format!("{}:{}", quote(&key), quote(value)))
        .collect();
    format!("{{{}}}", entries.join(","))
}

/// Writes text as a JSON string. Non-ASCII characters are escaped, so the output is ASCII.
fn quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            ' '..='~' => quoted.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    let _ = write!(quoted, "\\u{unit:04x}");
                }
            }
        }
    }
    quoted.push('"');
    quoted
}

fn connect(address: SocketAddr) -> String {
    match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(_) => "connected".into(),
        Err(error) => describe(&error),
    }
}

/// Looks up a name with the C library, as clients do.
fn lookup(name: &str) -> String {
    match (name, 443).to_socket_addrs() {
        Ok(mut found) => found.next().map_or_else(
            || "no address".into(),
            |a| format!("resolved to {}", a.ip()),
        ),
        Err(error) => describe(&error),
    }
}

/// The error's message from the operating system or the C library's resolver, such as
/// `Network is unreachable` or `Name or service not known`.
fn describe(error: &io::Error) -> String {
    let text = error.to_string();
    let text = text
        .strip_prefix("failed to lookup address information: ")
        .unwrap_or(&text);
    let text = text
        .rsplit_once(" (os error ")
        .map_or(text, |(message, _)| message);
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A query for `name` with record type `kind`, ID 0x1234, and class IN.
    fn query(name: &str, kind: u16) -> Vec<u8> {
        let mut query = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for label in name.split('.') {
            query.push(u8::try_from(label.len()).expect("a short label"));
            query.extend(label.as_bytes());
        }
        query.push(0);
        query.extend(kind.to_be_bytes());
        query.extend([0, 1]);
        query
    }

    fn hosts() -> BTreeSet<String> {
        BTreeSet::from(["status.sample.test".to_owned()])
    }

    #[test]
    fn reads_the_question() {
        let query = query("Status.Sample.TEST", 28);
        let found = question(&query).expect("a whole question");
        assert_eq!(
            found,
            Question {
                name: "status.sample.test".into(),
                kind: 28,
                end: query.len()
            }
        );
        assert_eq!(question(&query[..query.len() - 1]), None);
        assert_eq!(question(&query[..11]), None);
    }

    #[test]
    fn answers_a_suite_host_with_loopback() {
        let query = query("status.sample.test", 1);
        let found = question(&query).expect("a whole question");
        let (response, answer) = respond(&query, &found, &hosts());
        assert_eq!(answer, "127.0.0.1");
        assert_eq!(
            &response[..12],
            [0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0]
        );
        assert_eq!(&response[12..query.len()], &query[12..]);
        assert_eq!(
            &response[query.len()..],
            [0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 127, 0, 0, 1]
        );
    }

    #[test]
    fn reports_other_names_as_not_existing() {
        let query = query("example.com", 1);
        let found = question(&query).expect("a whole question");
        let (response, answer) = respond(&query, &found, &hosts());
        assert_eq!(answer, "not found");
        assert_eq!(
            &response[..12],
            [0x12, 0x34, 0x81, 0x83, 0, 1, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&response[12..], &query[12..]);

        let query = self::query("status.sample.test", 28);
        let found = question(&query).expect("a whole question");
        let (response, answer) = respond(&query, &found, &hosts());
        assert_eq!(answer, "no address");
        assert_eq!(&response[2..8], [0x81, 0x80, 0, 1, 0, 0]);
        assert_eq!(response.len(), query.len());
    }

    #[test]
    fn boundary_output_has_the_report_shape() {
        let local = [
            (8080, "connected".to_owned()),
            (5080, "Connection refused".to_owned()),
        ];
        let external = vec![
            ("1.1.1.1".to_owned(), "connected".to_owned()),
            (
                "2606:4700:4700::1111".to_owned(),
                "Network is unreachable".to_owned(),
            ),
        ];
        let boundary = (external, "Temporary failure in name resolution".to_owned());
        let text = observation(60.0, &local, Some(&boundary));
        assert_eq!(
            text,
            concat!(
                r#"{"observed":{"local":{"8080":"connected","5080":"Connection refused"},"#,
                r#""external":{"1.1.1.1":"connected","2606:4700:4700::1111":"Network is unreachable"},"#,
                r#""public name example.com":"Temporary failure in name resolution"},"#,
                r#""findings":["no listener on 127.0.0.1:5080 after 60 s: Connection refused","#,
                r#""external connection to 1.1.1.1 succeeded","#,
                r#""looking up example.com gave: Temporary failure in name resolution"]}"#
            )
        );
    }

    #[test]
    fn readiness_output_has_no_boundary_fields() {
        let local = [(5080, "connected".to_owned())];
        assert_eq!(
            observation(2.5, &local, None),
            r#"{"observed":{"local":{"5080":"connected"}},"findings":[]}"#
        );
        let boundary = (Vec::new(), "Name or service not known".to_owned());
        assert!(observation(1.0, &local, Some(&boundary)).ends_with(r#""findings":[]}"#));
    }

    #[test]
    fn quotes_text_as_ascii_json() {
        assert_eq!(
            quote("a\"b\\c\n\u{e9}\u{1f600}"),
            r#""a\"b\\c\u000a\u00e9\ud83d\ude00""#
        );
    }

    fn in_use() -> io::Error {
        io::Error::from(io::ErrorKind::AddrInUse)
    }

    #[test]
    fn control_reports_an_address_it_cannot_bind() {
        // 127.0.0.1 is refused by hand, so no other process decides whether `::1`'s port is free.
        let (listeners, failures) = listen(8080, |address| {
            if address.is_ipv4() {
                Err(in_use())
            } else {
                TcpListener::bind((address.ip(), 0))
            }
        });
        let bound: Vec<bool> = listeners
            .iter()
            .map(|l| l.local_addr().expect("the bound address").is_ipv6())
            .collect();
        assert_eq!(bound, [true]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        let expected = "no control listener on 127.0.0.1:8080: ";
        assert!(failures[0].starts_with(expected), "{failures:?}");
    }

    #[test]
    fn control_takes_another_port_when_one_is_taken_on_the_second_address() {
        let mut refused = None;
        let (listeners, failures) = listen(0, |address| {
            if address.is_ipv6() && refused.is_none() {
                refused = Some(address.port());
                return Err(in_use());
            }
            TcpListener::bind(address)
        });
        assert_eq!(failures, Vec::<String>::new());
        let ports: Vec<u16> = listeners
            .iter()
            .map(|l| l.local_addr().expect("the bound address").port())
            .collect();
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0], ports[1]);
        assert!(refused.is_some_and(|port| port != 0), "{refused:?}");
    }

    #[test]
    fn control_gives_up_on_port_0_when_the_second_address_stays_taken() {
        let mut refused = 0;
        let (listeners, failures) = listen(0, |address| {
            if address.is_ipv6() {
                refused += 1;
                return Err(in_use());
            }
            TcpListener::bind(address)
        });
        assert!(listeners.is_empty(), "{listeners:?}");
        assert_eq!(refused, PORT_ATTEMPTS);
        assert_eq!(failures.len(), 1, "{failures:?}");
    }

    #[test]
    fn control_keeps_127_0_0_1_without_ipv6_or_on_a_fixed_port() {
        for (port, kind) in [
            (0, io::ErrorKind::AddrNotAvailable),
            (8080, io::ErrorKind::AddrInUse),
        ] {
            let (listeners, failures) = listen(port, |address| {
                if address.is_ipv6() {
                    return Err(io::Error::from(kind));
                }
                TcpListener::bind((address.ip(), 0))
            });
            assert_eq!(listeners.len(), 1, "port {port}: {failures:?}");
            assert_eq!(failures.len(), 1, "port {port}: {failures:?}");
        }
    }

    #[test]
    fn describes_errors_without_the_rust_wrapping() {
        let os = io::Error::from_raw_os_error(101);
        assert!(!describe(&os).contains("os error"), "{}", describe(&os));
        let resolver =
            io::Error::other("failed to lookup address information: Name or service not known");
        assert_eq!(describe(&resolver), "Name or service not known");
    }
}
