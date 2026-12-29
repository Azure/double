//! Runs the tools program's control and hold modes on this machine. They need no container.
//! Only the engine tests in `tests/acceptance.rs` run address setup, in a disposable namespace.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::panic;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// A started tools program. Dropping it stops the program, so a failed test leaves none behind.
struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the forced-failure test unwinds with, so it can tell its own failure from any other.
struct Injected;

/// The port the control listener reports, which it listens on by then; `None` if it exits or
/// reports nothing within 10 seconds.
fn reported_port(program: &mut Child) -> Option<u16> {
    let output = program.stdout.take()?;
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(output).read_line(&mut line);
        let _ = send.send(line);
    });
    let line = receive.recv_timeout(Duration::from_secs(10)).ok()?;
    line.trim_end()
        .strip_prefix("control listening on port ")?
        .parse()
        .ok()
}

/// Connects to `address`, sends a request, and says what the listener did with the connection.
fn answer(address: SocketAddr) -> String {
    let mut stream = match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(stream) => stream,
        Err(error) => return format!("no connection: {error}"),
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("set a read timeout");
    // The listener may close the connection before the request arrives.
    let _ = stream.write_all(b"GET / HTTP/1.1\r\nHost: product\r\n\r\n");
    let mut buffer = [0; 64];
    match stream.read(&mut buffer) {
        Ok(0) => "closed".into(),
        Ok(size) => format!("answered {size} bytes"),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) =>
        {
            "closed".into()
        }
        Err(error) => format!("left open: {error}"),
    }
}

#[test]
fn hold_mode_runs_until_stopped() {
    let mut hold = Command::new(env!("CARGO_BIN_EXE_acceptance-tools"))
        .arg("hold")
        .stdout(Stdio::null())
        .spawn()
        .expect("start the hold mode");
    thread::sleep(Duration::from_secs(1));
    let exited = hold.try_wait().expect("read the holder's status");
    let _ = hold.kill();
    let _ = hold.wait();
    assert_eq!(exited, None, "the holder exited");
}

#[test]
fn control_mode_closes_each_connection_on_both_loopback_addresses() {
    // The listener chooses its own port: one chosen here could be taken before it binds.
    let control = Command::new(env!("CARGO_BIN_EXE_acceptance-tools"))
        .args(["control", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the control listener");
    let mut control = Stopped(control);
    let answers = reported_port(&mut control.0).map(|port| {
        [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ]
        .map(|address| answer(SocketAddr::new(address, port)))
    });
    let exited = control.0.try_wait().expect("read the listener's status");
    drop(control);
    assert_eq!(exited, None, "the control listener exited");
    assert_eq!(
        answers.expect("the control listener reported no port"),
        ["closed", "closed"]
    );
}

#[test]
fn a_failed_test_stops_the_program() {
    let mut output = None;
    let failed = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        let hold = Command::new(env!("CARGO_BIN_EXE_acceptance-tools"))
            .arg("hold")
            .stdout(Stdio::piped())
            .spawn()
            .expect("start the hold mode");
        let mut hold = Stopped(hold);
        output = hold.0.stdout.take();
        // This unwinds like a failed assertion and prints no message.
        panic::resume_unwind(Box::new(Injected));
    }));
    let failure = failed.expect_err("the test body fails");
    assert!(failure.is::<Injected>(), "the program never started");
    // The pipe ends once the program, which held its other end, has exited.
    let mut output = output.expect("the holder's output is piped");
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = output.read_to_string(&mut text);
        let _ = send.send(());
    });
    assert!(
        receive.recv_timeout(Duration::from_secs(10)).is_ok(),
        "the holder still runs"
    );
}
