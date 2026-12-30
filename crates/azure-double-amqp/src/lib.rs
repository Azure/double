//! The AMQP 1.0 protocol, as the OASIS standard defines it, for services that answer AMQP clients
//! on a stream listener of their own.
//!
//! [`serve`] speaks the protocol on one connection: the SASL exchange (section 5.3 of the security
//! specification), the open, the sessions and links, transfers in as many frames as the client's
//! maximum frame size needs, flow control by link credit and by the client's session window,
//! dispositions, detach, end, and close (sections 2.2 to 2.8 of the transport specification), and
//! empty frames often enough for the client's idle timeout. It also answers claims-based
//! authorization on the `$cbs` node, the way the
//! [Service Bus AMQP protocol guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide#claims-based-authorization)
//! describes it, where a client puts a token after a SASL exchange without credentials. [`Claims`]
//! checks the shared access signatures a client puts there. The connection also carries requests
//! and responses on request-response nodes such as an entity's `$management` node, the way
//! [AMQP request/response messaging](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-request-response)
//! describes them: the service answers each request, and the connection sends the response on the
//! link that the request's reply-to names.
//!
//! The server does the TLS handshake before it gives a connection to a provider, so the stream
//! carries the protocol from its first header. A client that asks for TLS inside the connection,
//! with protocol ID 2, gets the SASL header back and the connection ends, as section 2.2 asks of a
//! server that doesn't support the requested protocol.
//!
//! What a service does is outside the protocol: the service implements [`Handler`], which decides
//! whether to accept a connection, a token, or a link, stores the messages that clients send,
//! chooses the messages and delivery tags it sends, decides the outcome of each settlement, and
//! answers the requests on request-response nodes.

mod cbs;
mod claims;
mod connection;
mod encoding;
mod frame;
mod message;
mod request;
mod values;

use std::future::{pending, poll_fn};
use std::pin::{Pin, pin};
use std::task::Poll;
use std::time::Duration;

pub use fe2o3_amqp_types as types;
pub use serde_amqp;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::watch;
use tokio::time::{Interval, MissedTickBehavior};
use types::definitions::Error;
use types::messaging::Outcome;

pub use cbs::{PutToken, Status};
pub use claims::{Claims, Grant, SigningRule, TOKEN_TYPES};
pub use encoding::DecodeError;
pub use message::{Message, Outgoing};
pub use request::{Response, StatusNames};
pub use values::{error, missing_entity, rejected, timestamp};

use connection::Connection;
use frame::Reader;

/// Which way a link carries messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// The client sends messages to the service on the link.
    FromClient,
    /// The service sends messages to the client on the link.
    ToClient,
}

/// A link that a client attached.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Link {
    /// The channel of the link's session.
    pub channel: u16,
    /// The link's handle in its session, which no other open link of the session has.
    pub handle: u32,
    /// The link's name.
    pub name: String,
    /// Which way the link carries messages.
    pub direction: Direction,
    /// The address of the node at the service's end: the target address of a link
    /// [`FromClient`](Direction::FromClient), and the source address of a link
    /// [`ToClient`](Direction::ToClient).
    pub address: Option<String>,
    /// Whether the client asked for deliveries that are settled when they are sent, which is how a
    /// client receives without locking.
    pub settled_on_send: bool,
    /// The names of the filters in the source of a link [`ToClient`](Direction::ToClient), such
    /// as `com.microsoft:session-filter`. The reply to an accepted attach repeats them, which
    /// tells the client that they apply, so a service refuses a link whose filters it doesn't
    /// apply.
    pub filters: Vec<String>,
    /// The value of each filter that [`filters`](Self::filters) names, in the same order. A value
    /// is usually described, such as a string described by `apache.org:selector-filter:string`,
    /// which a service reads to choose where the link starts.
    pub filter_values: Vec<serde_amqp::Value>,
    /// The properties of the client's attach with their names, such as `com.microsoft:epoch`.
    pub properties: Vec<(String, serde_amqp::Value)>,
    /// The extension capabilities that the client's attach asks for. The reply offers none of
    /// them, so a service refuses a link that can't work without one it lacks.
    pub desired_capabilities: Vec<String>,
}

impl Link {
    /// A link without a name, filters, properties, or capabilities, whose deliveries the client
    /// settles, for a test that calls a [`Handler`] without a connection.
    #[must_use]
    pub const fn new(
        channel: u16,
        handle: u32,
        direction: Direction,
        address: Option<String>,
    ) -> Self {
        Self {
            channel,
            handle,
            name: String::new(),
            direction,
            address,
            settled_on_send: false,
            filters: Vec::new(),
            filter_values: Vec::new(),
            properties: Vec::new(),
            desired_capabilities: Vec::new(),
        }
    }
}

/// A message that the service sends to a client.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Delivery {
    /// The delivery tag, at most 32 bytes, which the client returns when it settles the delivery.
    pub tag: Vec<u8>,
    /// The message.
    pub message: Outgoing,
}

impl Delivery {
    /// A delivery of `message` with `tag`.
    #[must_use]
    pub const fn new(tag: Vec<u8>, message: Outgoing) -> Self {
        Self { tag, message }
    }
}

/// What a service does on one connection. The connection calls it with each thing a client asks
/// for, and never while another call runs, so it needs no lock. A call must return without
/// blocking.
pub trait Handler: Send {
    /// The client opened the connection, naming `hostname`. An error closes the connection with it.
    ///
    /// # Errors
    ///
    /// The error to close the connection with.
    fn open(&mut self, hostname: Option<&str>) -> Result<(), Error>;

    /// The client put a token on the `$cbs` node. The status is the reply.
    fn put_token(&mut self, token: PutToken) -> Status;

    /// The client attached `link` to a node other than `$cbs`. An error refuses the link: the
    /// connection detaches it with the error. A link to or from a request-response node, whose
    /// address is `$management` or ends with `/$management` in any letter case, with or without a
    /// trailing slash, carries requests to
    /// [`request`](Handler::request) or their responses, and is never given to
    /// [`transfer`](Handler::transfer) or [`fetch`](Handler::fetch).
    ///
    /// # Errors
    ///
    /// The error to detach the link with.
    fn attach(&mut self, link: &Link) -> Result<(), Error>;

    /// The most bytes that a message on `link`, which [`attach`](Self::attach) accepted, may have.
    /// The attach reply states it, and a larger message from the client detaches the link. `Some(0)`
    /// is no limit. `None` keeps the limit that [`Settings::with_max_message_size`] gives.
    fn max_message_size(&self, _link: &Link) -> Option<u64> {
        None
    }

    /// Whether `link`, which [`attach`](Self::attach) accepted, may stay open. The connection asks
    /// about each link before it sends deliveries, at the times that [`fetch`](Self::fetch) lists.
    /// An error detaches the link with it, which is how a service ends a link after the attach,
    /// such as when its queue is deleted or its token expires.
    ///
    /// # Errors
    ///
    /// The error to detach the link with.
    fn check(&mut self, _link: &Link) -> Result<(), Error> {
        Ok(())
    }

    /// The client sent `message` on `link`. The outcome settles the delivery.
    fn transfer(&mut self, link: &Link, message: Message) -> Outcome;

    /// Whether a request on `link`, a link to a request-response node, may have no body, for a
    /// service whose requests carry everything in their application properties. By default the
    /// connection rejects one with `amqp:decode-error`, as it does any message without a body.
    fn takes_requests_without_a_body(&self, _link: &Link) -> bool {
        false
    }

    /// The client sent `request` on `link`, a link to a request-response node. The response goes,
    /// correlated by the request's message ID, to the client's link from the node whose target
    /// address the request names as its reply-to, or, for a request that names none, to the only
    /// link from the node in its session. That link always attaches with the sender settle mode
    /// `settled`, whatever mode the client asks for, and the response is sent settled, so the client
    /// never settles it. The connection rejects a request without such a link, and one whose link
    /// has no room for another reply, before this call, so neither takes effect. It also rejects a
    /// request without a body, unless
    /// [`takes_requests_without_a_body`](Self::takes_requests_without_a_body) allows it. An error
    /// rejects the request's delivery instead of answering it. A service that answers no requests
    /// refuses the links in [`attach`](Handler::attach); without that, every request is rejected as
    /// not implemented.
    ///
    /// # Errors
    ///
    /// The error to reject the request's delivery with.
    fn request(&mut self, link: &Link, request: &Message) -> Result<Response, Error> {
        let _ = request;
        let description = format!(
            "The node {} answers no requests.",
            link.address.as_deref().unwrap_or_default()
        );
        Err(Error::new(
            types::definitions::AmqpError::NotImplemented,
            Some(description),
            None,
        ))
    }

    /// The client has credit, and room in its session's window, for up to `credit` messages on
    /// `link`. The connection sends the deliveries returned, and calls again when the client gives
    /// more of either, when the client sends anything, when the service's changes signal, when the
    /// recheck interval passes, or when the last call returned the most that one call asks for.
    fn fetch(&mut self, link: &Link, credit: u32) -> Vec<Delivery>;

    /// The client settled the delivery with `tag` that the service sent unsettled on `link`,
    /// proposing `outcome`. The returned outcome is the one the service sends back.
    fn settle(&mut self, link: &Link, tag: &[u8], outcome: Outcome) -> Outcome;

    /// `link` closed: the client detached it or ended its session, the connection detached it with
    /// an error, such as one from [`check`](Self::check), or the connection ended.
    fn detach(&mut self, link: &Link);
}

/// How [`serve`] speaks the protocol on a connection.
#[derive(Debug, Clone)]
pub struct Settings {
    container_id: String,
    mechanisms: Vec<String>,
    max_message_size: Option<u64>,
    changes: Option<watch::Receiver<()>>,
    recheck: Option<Duration>,
}

impl Settings {
    /// Settings that state `container_id` in the open and offer the SASL `mechanisms`, each of
    /// which the connection accepts without checking credentials.
    #[must_use]
    pub fn new(container_id: impl Into<String>, mechanisms: &[&str]) -> Self {
        Self {
            container_id: container_id.into(),
            mechanisms: mechanisms.iter().map(|name| (*name).to_owned()).collect(),
            max_message_size: None,
            changes: None,
            recheck: None,
        }
    }

    /// States `bytes` as the max-message-size in the attach that answers each of the client's, the
    /// largest message the service accepts on the link. A link that gets a larger message from the
    /// client is detached with `amqp:link:message-size-exceeded`. Without it, the attach leaves the
    /// field out. The AMQP 1.0 transport specification reads that, and 0, as no limit. Both hold
    /// unless [`Handler::max_message_size`] gives the link its own limit.
    ///
    /// Nothing limits what the service sends. The specification forbids a message larger than the
    /// max-message-size in the client's own attach, but Service Bus and Event Hubs in Azure send
    /// it anyway, so the connection does too.
    #[must_use]
    pub const fn with_max_message_size(mut self, bytes: u64) -> Self {
        self.max_message_size = Some(bytes);
        self
    }

    /// Asks the handler for deliveries again each time `changes` signals a change.
    #[must_use]
    pub fn with_changes(mut self, changes: watch::Receiver<()>) -> Self {
        self.changes = Some(changes);
        self
    }

    /// Asks the handler for deliveries again each `interval`, for changes that time makes.
    #[must_use]
    pub fn with_recheck(mut self, interval: Duration) -> Self {
        self.recheck = Some(interval);
        self
    }
}

enum Event {
    Input(std::io::Result<Option<Result<frame::Input, frame::FramingError>>>),
    Heartbeat,
    Recheck,
    ChangesClosed,
}

/// Waits for the next change that `changes` signals, or forever without it.
async fn next_change(changes: Option<&mut watch::Receiver<()>>) -> Event {
    match changes {
        Some(receiver) => match receiver.changed().await {
            Ok(()) => Event::Recheck,
            Err(_) => Event::ChangesClosed,
        },
        None => pending().await,
    }
}

fn interval(period: Duration) -> Interval {
    let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

/// Speaks AMQP 1.0 with the client on `stream` until the connection ends, calling `handler` for
/// what the client asks for.
///
/// When the work is dropped before the connection ends, the handler isn't told that its links
/// closed.
pub async fn serve<S, H>(stream: S, handler: H, settings: Settings)
where
    S: AsyncRead + AsyncWrite + Unpin,
    H: Handler,
{
    let Settings {
        container_id,
        mechanisms,
        max_message_size,
        mut changes,
        recheck,
    } = settings;
    let (mut read, mut write) = tokio::io::split(stream);
    let mut reader = Reader::new(connection::MAX_FRAME_SIZE);
    let mut connection = Connection::new(handler, container_id, mechanisms, max_message_size);
    let mut recheck = recheck.map(interval);
    let mut heartbeat: Option<Interval> = None;
    let mut more = false;
    loop {
        let output = connection.take_output();
        if !output.is_empty()
            && (write.write_all(&output).await.is_err() || write.flush().await.is_err())
        {
            connection.ended();
            return;
        }
        if connection.is_done() {
            // The connection already ended, so a failed shutdown changes nothing.
            let _ = write.shutdown().await;
            return;
        }
        if heartbeat.is_none() {
            heartbeat = connection.heartbeat().map(interval);
        }
        let header = connection.expects_header();
        let event = {
            // The wait lasts as long as this poll does, because a wait that is dropped wakes nothing.
            let mut change = pin!(next_change(changes.as_mut()));
            poll_fn(|cx| {
                if let Poll::Ready(input) = reader.poll_next(cx, Pin::new(&mut read), header) {
                    return Poll::Ready(Event::Input(input));
                }
                if heartbeat
                    .as_mut()
                    .is_some_and(|ticks| ticks.poll_tick(cx).is_ready())
                {
                    return Poll::Ready(Event::Heartbeat);
                }
                if recheck
                    .as_mut()
                    .is_some_and(|ticks| ticks.poll_tick(cx).is_ready())
                {
                    return Poll::Ready(Event::Recheck);
                }
                if more {
                    return Poll::Ready(Event::Recheck);
                }
                change.as_mut().poll(cx)
            })
            .await
        };
        match event {
            Event::Input(Ok(Some(Ok(input)))) => connection.input(input),
            Event::Input(Ok(Some(Err(error)))) => connection.framing_error(&error.0),
            Event::Input(Ok(None) | Err(_)) => {
                connection.ended();
                return;
            }
            Event::Heartbeat => connection.send_heartbeat(),
            Event::Recheck => {}
            Event::ChangesClosed => changes = None,
        }
        more = connection.pump();
    }
}
