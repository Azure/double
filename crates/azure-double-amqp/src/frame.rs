//! Protocol headers and frames, as section 2.2 and section 2.3 of the AMQP 1.0 transport
//! specification define them.

use std::fmt;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, ReadBuf};

/// The header that starts an AMQP connection: `AMQP`, protocol ID 0, and version 1.0.0.
pub(crate) const AMQP_HEADER: [u8; 8] = *b"AMQP\x00\x01\x00\x00";

/// The header that starts the SASL layer: `AMQP`, protocol ID 3, and version 1.0.0.
pub(crate) const SASL_HEADER: [u8; 8] = *b"AMQP\x03\x01\x00\x00";

/// The size of a frame header, which also makes up a whole empty frame.
const FRAME_HEADER_SIZE: usize = 8;

/// The data offset of every frame Azure Double writes: a header of two 4-byte words.
const DATA_OFFSET: u8 = 2;

/// The type of a frame, its byte at offset 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An AMQP frame, type 0x00, which carries a performative.
    Amqp,
    /// A SASL frame, type 0x01, which carries a SASL frame body.
    Sasl,
}

impl Kind {
    const fn code(self) -> u8 {
        match self {
            Self::Amqp => 0x00,
            Self::Sasl => 0x01,
        }
    }
}

/// One frame as it arrived, with its extended header dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    pub(crate) kind: Kind,
    pub(crate) channel: u16,
    /// The frame body: empty for a heartbeat, or a performative followed by its payload.
    pub(crate) body: Vec<u8>,
}

/// What the reader takes from the connection next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Input {
    Header([u8; 8]),
    Frame(Frame),
}

/// Bytes that break the framing rules, which close the connection with `amqp:connection:framing-error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FramingError(pub(crate) String);

impl fmt::Display for FramingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Encodes one frame with `body`, which may be empty.
pub(crate) fn encode(kind: Kind, channel: u16, body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(FRAME_HEADER_SIZE + body.len())
        .expect("a frame body never exceeds the negotiated maximum frame size");
    let mut frame = Vec::with_capacity(FRAME_HEADER_SIZE + body.len());
    frame.extend_from_slice(&size.to_be_bytes());
    frame.push(DATA_OFFSET);
    frame.push(kind.code());
    frame.extend_from_slice(&channel.to_be_bytes());
    frame.extend_from_slice(body);
    frame
}

/// Reads protocol headers and frames from bytes that arrive in pieces. A read that stops partway
/// keeps what arrived, so the reader is safe to poll again after other work.
#[derive(Debug)]
pub(crate) struct Reader {
    buffer: Vec<u8>,
    max_frame_size: u32,
}

impl Reader {
    /// A reader that refuses a frame larger than `max_frame_size`.
    pub(crate) const fn new(max_frame_size: u32) -> Self {
        Self {
            buffer: Vec::new(),
            max_frame_size,
        }
    }

    /// Takes the next header when `header` is true, or the next frame, once all its bytes arrived.
    pub(crate) fn take(&mut self, header: bool) -> Result<Option<Input>, FramingError> {
        if header {
            let Some(bytes) = self.buffer.get(..8) else {
                return Ok(None);
            };
            let mut value = [0; 8];
            value.copy_from_slice(bytes);
            self.buffer.drain(..8);
            return Ok(Some(Input::Header(value)));
        }
        let Some(head) = self.buffer.get(..FRAME_HEADER_SIZE) else {
            return Ok(None);
        };
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        let offset = usize::from(head[4]) * 4;
        let kind = match head[5] {
            0x00 => Kind::Amqp,
            0x01 => Kind::Sasl,
            other => {
                return Err(FramingError(format!(
                    "The frame type {other:#04x} isn't AMQP or SASL."
                )));
            }
        };
        let channel = u16::from_be_bytes([head[6], head[7]]);
        if size > self.max_frame_size {
            return Err(FramingError(format!(
                "The frame of {size} bytes is larger than the maximum frame size of {} bytes.",
                self.max_frame_size
            )));
        }
        let size = usize::try_from(size).map_err(|error| FramingError(error.to_string()))?;
        if offset < FRAME_HEADER_SIZE || offset > size {
            return Err(FramingError(format!(
                "The data offset of {offset} bytes doesn't fit a frame of {size} bytes."
            )));
        }
        if self.buffer.len() < size {
            return Ok(None);
        }
        let body = self.buffer[offset..size].to_vec();
        self.buffer.drain(..size);
        Ok(Some(Input::Frame(Frame {
            kind,
            channel,
            body,
        })))
    }

    /// Takes the next header or frame from what arrived, reading more from `stream` while it's
    /// incomplete. `Ready(Ok(None))` means the peer closed the connection.
    pub(crate) fn poll_next<R: AsyncRead + Unpin>(
        &mut self,
        cx: &mut Context<'_>,
        mut stream: Pin<&mut R>,
        header: bool,
    ) -> Poll<io::Result<Option<Result<Input, FramingError>>>> {
        loop {
            match self.take(header) {
                Ok(Some(input)) => return Poll::Ready(Ok(Some(Ok(input)))),
                Ok(None) => {}
                Err(error) => return Poll::Ready(Ok(Some(Err(error)))),
            }
            let mut chunk = [0; 16 * 1024];
            let mut read = ReadBuf::new(&mut chunk);
            match stream.as_mut().poll_read(cx, &mut read) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) if read.filled().is_empty() => return Poll::Ready(Ok(None)),
                Poll::Ready(Ok(())) => self.buffer.extend_from_slice(read.filled()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_carry_the_protocol_id_and_version() {
        assert_eq!(&AMQP_HEADER, &[0x41, 0x4d, 0x51, 0x50, 0, 1, 0, 0]);
        assert_eq!(&SASL_HEADER, &[0x41, 0x4d, 0x51, 0x50, 3, 1, 0, 0]);
    }

    #[test]
    fn an_empty_frame_is_eight_bytes() {
        assert_eq!(encode(Kind::Amqp, 3, &[]), [0, 0, 0, 8, 2, 0, 0, 3]);
    }

    #[test]
    fn a_frame_arrives_in_pieces_and_skips_its_extended_header() {
        let mut reader = Reader::new(512);
        // Size 14, data offset 3 words, SASL, channel 0, a 4-byte extended header, a 2-byte body.
        let bytes = [0, 0, 0, 14, 3, 1, 0, 0, 9, 9, 9, 9, 0xab, 0xcd];
        reader.buffer.extend_from_slice(&bytes[..10]);
        assert_eq!(reader.take(false), Ok(None));
        reader.buffer.extend_from_slice(&bytes[10..]);
        assert_eq!(
            reader.take(false),
            Ok(Some(Input::Frame(Frame {
                kind: Kind::Sasl,
                channel: 0,
                body: vec![0xab, 0xcd]
            })))
        );
        assert_eq!(reader.buffer, []);
    }

    #[test]
    fn a_frame_larger_than_the_maximum_is_refused() {
        let mut reader = Reader::new(512);
        reader.buffer.extend_from_slice(&[0, 0, 2, 1, 2, 0, 0, 0]);
        reader.take(false).unwrap_err();
    }

    #[test]
    fn a_data_offset_inside_the_frame_header_is_refused() {
        let mut reader = Reader::new(512);
        reader.buffer.extend_from_slice(&[0, 0, 0, 8, 1, 0, 0, 0]);
        reader.take(false).unwrap_err();
    }
}
