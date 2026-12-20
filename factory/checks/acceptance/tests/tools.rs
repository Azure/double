//! Runs the tools program's control and hold modes on this machine. They need no container.
//! Only the engine tests in `tests/acceptance.rs` run address setup, in a disposable namespace.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

/// Waits for the program to listen on `address`, trying 20 times; false if it exits first.
fn listening(program: &mut Child, address: SocketAddr) -> bool {
    for _ in 0..20 {
        if program
            .try_wait()
            .expect("read the program's status")
            .is_some()
        {
            return false;
        }
        if TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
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
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .expect("find a free port")
        .port();
    let mut control = Command::new(env!("CARGO_BIN_EXE_acceptance-tools"))
        .args(["control", &port.to_string()])
        .stdout(Stdio::null())
        .spawn()
        .expect("start the control listener");
    let addresses = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ]
    .map(|address| SocketAddr::new(address, port));
    // The listener binds 127.0.0.1 before ::1, so a connection to 127.0.0.1 doesn't show that
    // ::1 is ready.
    let ready = addresses
        .iter()
        .all(|&address| listening(&mut control, address));
    let answers = addresses.map(answer);
    let exited = control.try_wait().expect("read the listener's status");
    let _ = control.kill();
    let _ = control.wait();
    assert!(ready, "the control listener didn't listen: {exited:?}");
    assert_eq!(exited, None, "the control listener exited");
    assert_eq!(answers, ["closed", "closed"]);
}
