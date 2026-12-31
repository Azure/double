//! Listener ports that a test chooses before it starts the server.

use std::net::{Ipv4Addr, SocketAddr};

use socket2::{Domain, Socket, Type};

/// A free loopback port below every operating system's ephemeral range. Other tests bind port 0
/// while this one runs, so a port released from a port 0 bind could go to one of their listeners
/// before the server takes it, and the first connection would reach that listener instead. Tests
/// that run at the same time pass different values of `lane`, so their searches start far apart
/// and they don't choose the same port.
pub fn free_port_outside_the_ephemeral_range(lane: u16) -> u16 {
    const FIRST: u16 = 20_000;
    const END: u16 = 32_768;
    const LANE_GAP: u32 = 4_000;
    let offset = (std::process::id() + u32::from(lane) * LANE_GAP) % u32::from(END - FIRST);
    let start = FIRST + u16::try_from(offset).expect("a small offset");
    (start..END)
        .chain(FIRST..start)
        .find(|&port| claim(port).is_ok())
        .expect("a free port below the ephemeral range")
}

/// A socket bound to `port` on 127.0.0.1 that never listens. The bind fails while another socket
/// listens on the port, so it shows the port is free. A listening probe wouldn't do: a process
/// another test spawns at that moment holds a copy of the probe until it runs its program, and
/// until then the copy accepts connections to the port, then resets them when it closes. With
/// `SO_REUSEADDR` on both sockets, as the server sets it, a copy of this probe doesn't keep the
/// server from listening on the port either.
pub fn claim(port: u16) -> std::io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None)?;
    #[cfg(not(windows))]
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)).into())?;
    Ok(socket)
}
