//! The start of an AMQP 1.0 connection as a client sees it: protocol headers, frames, and the SASL
//! sign-in.

use std::io::{Read, Write};

use azure_double_amqp::serde_amqp;
use azure_double_amqp::types::primitives::Symbol;
use azure_double_amqp::types::sasl::{SaslCode, SaslInit, SaslOutcome};

const AMQP: [u8; 8] = *b"AMQP\x00\x01\x00\x00";
const SASL: [u8; 8] = *b"AMQP\x03\x01\x00\x00";

/// Signs in to `host` with `mechanism`, and starts the AMQP protocol that follows the sign-in.
pub fn sign_in(stream: &mut (impl Read + Write), host: &str, mechanism: &str) {
    write(stream, &SASL);
    assert_eq!(header(stream), SASL);
    let (kind, _, _) = frame(stream);
    assert_eq!(kind, 1, "the listener offers its SASL mechanisms");
    let init = SaslInit {
        mechanism: Symbol::from(mechanism),
        initial_response: None,
        hostname: Some(host.to_owned()),
    };
    let init = serde_amqp::to_vec(&init).expect("the value encodes");
    send_frame(stream, 1, &init);
    let (kind, _, body) = frame(stream);
    assert_eq!(kind, 1);
    let outcome: SaslOutcome = serde_amqp::from_slice(&body).expect("a SASL outcome");
    assert_eq!(outcome.code, SaslCode::Ok, "{mechanism}");
    write(stream, &AMQP);
    assert_eq!(header(stream), AMQP);
}

fn write(stream: &mut impl Write, bytes: &[u8]) {
    stream
        .write_all(bytes)
        .expect("the listener reads the client's bytes");
    stream.flush().expect("the bytes are sent");
}

fn header(stream: &mut impl Read) -> [u8; 8] {
    let mut header = [0; 8];
    stream
        .read_exact(&mut header)
        .expect("the listener sends a protocol header");
    header
}

/// Reads one frame: its type, channel, and body.
pub fn frame(stream: &mut impl Read) -> (u8, u16, Vec<u8>) {
    let mut head = [0; 8];
    stream
        .read_exact(&mut head)
        .expect("the listener sends a frame");
    let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let offset = usize::from(head[4]) * 4;
    let mut rest = vec![0; size - 8];
    stream
        .read_exact(&mut rest)
        .expect("the listener sends a whole frame");
    let body = rest.split_off(offset - 8);
    (head[5], u16::from_be_bytes([head[6], head[7]]), body)
}

/// Sends `body` in a frame of the type `kind` on channel 0.
pub fn send_frame(stream: &mut impl Write, kind: u8, body: &[u8]) {
    let mut frame = u32::try_from(body.len() + 8)
        .expect("the frame fits a 32-bit size")
        .to_be_bytes()
        .to_vec();
    frame.extend_from_slice(&[2, kind, 0, 0]);
    frame.extend_from_slice(body);
    write(stream, &frame);
}
