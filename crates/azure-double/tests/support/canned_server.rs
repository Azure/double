//! A server on loopback that gives every request the same answer. A test uses it as the portal
//! when it needs an answer that Azure Double's own portal doesn't give.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

/// A server that runs until the test drops it. The drop waits for the server's thread, which owns
/// the listener, so the port is closed afterward. It fails the test when the server failed or
/// nothing asked it.
pub struct CannedServer {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    /// The server's thread, which gives the number of requests it answered.
    thread: Option<JoinHandle<usize>>,
}

impl CannedServer {
    /// The server's URL.
    pub fn url(&self) -> String {
        format!("http://{}/", self.address)
    }
}

impl Drop for CannedServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wakes the server when it waits for a connection. A server that failed has closed its
        // listener, so this can't connect to it.
        let _ = TcpStream::connect(self.address);
        let answered = self.thread.take().map(JoinHandle::join);
        // A second panic while the test fails would hide the first.
        if !thread::panicking() {
            let answered = answered
                .expect("the server is dropped once")
                .expect("the server answers each request");
            assert_ne!(answered, 0, "the test asks the server");
        }
    }
}

/// A server that reads each request, then sends `answer` as it is and closes the connection.
pub fn answering(answer: impl Into<String>) -> CannedServer {
    let answer = answer.into();
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let address = listener.local_addr().expect("the bound address");
    let stopping = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&stopping);
    let thread = thread::spawn(move || {
        let mut answered = 0;
        for connection in listener.incoming() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            answer_request(connection.expect("a connection"), &answer);
            answered += 1;
        }
        answered
    });
    CannedServer {
        address,
        stopping,
        thread: Some(thread),
    }
}

/// Reads the request on `connection`, then sends `answer`.
fn answer_request(mut connection: TcpStream, answer: &str) {
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = connection.read(&mut buffer).expect("the request");
        assert_ne!(read, 0, "the request ends with a blank line");
        request.extend_from_slice(&buffer[..read]);
    }
    connection
        .write_all(answer.as_bytes())
        .expect("the answer is sent");
}

/// A server that answers each request with 200 and `body` as JSON.
pub fn answering_json(body: &str) -> CannedServer {
    answering(format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    ))
}
