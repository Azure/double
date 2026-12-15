//! Starts a server on ports no listener uses, for tests that put several hosts on one port.
//! Include it next to `support/https.rs` as `support`.

use std::net::TcpListener;

use super::support::{Scratch, Server, refuses_https};

/// Ports no listener uses right now, each a different one. Port 0 can't be shared, since the
/// operating system picks a different port for each listener given it.
pub fn free_ports<const N: usize>() -> [u16; N] {
    let listeners = [(); N].map(|()| TcpListener::bind(("127.0.0.1", 0)).expect("a free port"));
    listeners.map(|listener| listener.local_addr().expect("an address").port())
}

/// Starts a server with the arguments `args` makes from `N` free ports. Another process can bind
/// a free port before the server does, such as another test's server or a client, so when the
/// server reports a port already in use, this starts it again with new ports, up to five starts
/// in all. Where Azure Double serves no HTTPS, it checks that `start` refuses and returns `None`.
#[expect(
    clippy::print_stderr,
    reason = "a start tried again shows in the test's captured output"
)]
pub fn start_on_free_ports<const N: usize>(
    state: &Scratch,
    args: impl Fn([u16; N]) -> Vec<String>,
) -> Option<(Server, [u16; N])> {
    for _ in 1..5 {
        let ports = free_ports();
        let args = args(ports);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if refuses_https(state, &args) {
            return None;
        }
        match Server::try_start(state, &args) {
            Ok(server) => return Some((server, ports)),
            Err(error) if error.contains("is already in use") => {
                eprintln!("starting again with new ports: {error}");
            }
            Err(error) => panic!("{error}"),
        }
    }
    let ports = free_ports();
    let args = args(ports);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Server::start_https(state, &args).map(|server| (server, ports))
}

/// `args` as owned strings.
pub fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|&arg| arg.to_owned()).collect()
}
