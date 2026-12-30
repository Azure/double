//! One connection's state, section 2.4 to section 2.8 of the AMQP 1.0 transport specification and
//! section 5.3 of the security specification: the SASL exchange, the connection, its sessions and
//! links, and the transfers and dispositions on them.
//!
//! The state takes what arrived and collects the bytes to write, so it reads and writes no socket
//! itself.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use fe2o3_amqp_types::definitions::{
    AmqpError, ConnectionError, Error, Handle, LinkError, ReceiverSettleMode, Role,
    SenderSettleMode, SessionError,
};
use fe2o3_amqp_types::messaging::{DeliveryState, Outcome, Rejected, TargetArchetype};
use fe2o3_amqp_types::performatives::{
    Attach, Begin, ChannelMax, Close, Detach, Disposition, End, Flow, MaxFrameSize, Open,
    Performative, Transfer,
};
use fe2o3_amqp_types::primitives::{Array, Binary, Symbol};
use fe2o3_amqp_types::sasl::{SaslCode, SaslInit, SaslMechanisms, SaslOutcome};

use crate::frame::{self, AMQP_HEADER, Input, Kind, SASL_HEADER};
use crate::message::{Message, Outgoing};
use crate::{Delivery, Direction, Handler, Link, cbs, encoding, request};

/// The largest frame that Azure Double reads, which it states in its open.
pub(crate) const MAX_FRAME_SIZE: u32 = 256 * 1024;

/// The smallest maximum frame size a peer may state, section 2.7.1.
const MIN_MAX_FRAME_SIZE: u32 = 512;

/// The credit that Azure Double gives a client's sending link, and gives again when half is used.
const LINK_CREDIT: u32 = 100;

/// The most deliveries that one call asks the handler for, whatever credit the client gives, so a
/// large credit doesn't put all that it allows in memory at once.
const MAX_FETCH: u32 = 100;

/// How many replies may wait on a link for a client to give credit and a window for them.
const MAX_REPLIES: usize = 1000;

/// How many bytes of replies may wait on a link before the node takes no more requests for it.
const MAX_REPLY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    SaslHeader,
    SaslInit,
    AmqpHeader,
    Open,
    Opened,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Node {
    Service,
    CbsRequests,
    /// A request-response node, such as an entity's `$management` node, whose requests the handler
    /// answers.
    Requests,
    /// A link on which a `$cbs` or request-response node sends its replies.
    Replies,
}

#[derive(Debug)]
struct LinkState {
    link: Link,
    node: Node,
    /// Whether the handler accepted the link, so it learns when the link closes.
    handled: bool,
    delivery_count: u32,
    credit: u32,
    drain: bool,
    max_message_size: Option<u64>,
    /// The target address of a reply link, which a request names as its reply-to.
    reply_address: Option<String>,
    replies: VecDeque<Outgoing>,
}

#[derive(Debug)]
struct Partial {
    delivery_id: u32,
    format: u32,
    settled: bool,
    payload: Vec<u8>,
}

/// A transfer frame that waits for the client's window.
#[derive(Debug)]
struct Waiting {
    handle: u32,
    /// Whether the frame ends its delivery.
    last: bool,
    frame: Vec<u8>,
}

#[derive(Debug, Default)]
struct Session {
    next_delivery_id: u32,
    next_outgoing_id: u32,
    next_incoming_id: u32,
    /// How many transfer frames the client takes before its next flow.
    window: u32,
    /// The transfer frames that wait for the client's window.
    waiting: VecDeque<Waiting>,
    links: BTreeMap<u32, LinkState>,
    /// The deliveries Azure Double sent unsettled, by delivery ID, with the link and tag.
    unsettled: BTreeMap<u32, (Link, Vec<u8>)>,
    /// Transfers that span frames and haven't ended, by link handle.
    partial: BTreeMap<u32, Partial>,
    /// The handles of the links that Azure Double refused or detached with an error, whose
    /// transfers and flows it ignores until the client detaches them too.
    detached: BTreeSet<u32>,
}

impl Session {
    /// Collects the transfer frames that the client's window has room for.
    fn send_waiting(&mut self, output: &mut Vec<u8>) {
        while self.window > 0
            && let Some(Waiting { frame, .. }) = self.waiting.pop_front()
        {
            output.extend(frame);
            self.window -= 1;
            self.next_outgoing_id = self.next_outgoing_id.wrapping_add(1);
        }
    }

    /// Forgets the link with `handle`, the parts of its messages in both directions, and the
    /// deliveries on it that the client didn't settle.
    fn remove_link(&mut self, handle: u32) -> Option<LinkState> {
        self.partial.remove(&handle);
        self.waiting.retain(|waiting| waiting.handle != handle);
        self.unsettled.retain(|_, (link, _)| link.handle != handle);
        self.links.remove(&handle)
    }

    /// The error of the link with `handle` when its waiting replies leave no room for another: those
    /// that wait for the link's credit, and those with frames that wait for the client's window.
    fn full(&self, handle: u32) -> Option<Error> {
        let replies = &self.links[&handle].replies;
        let mut count = replies.len();
        let mut bytes: usize = replies.iter().map(|reply| reply.bare.len()).sum();
        for waiting in self.waiting.iter().filter(|frame| frame.handle == handle) {
            count += usize::from(waiting.last);
            bytes += waiting.frame.len();
        }
        (count >= MAX_REPLIES || bytes >= MAX_REPLY_BYTES).then(|| {
            let description = format!(
                "The link's {count} waiting replies, of {bytes} bytes, leave no room for another."
            );
            Error::new(AmqpError::ResourceLimitExceeded, Some(description), None)
        })
    }
}

/// What is left of `limit`, which the client counted from `seen`, now that the count is `sent`.
/// Nothing is left when more was sent than the limit allows, which happens when the client lowers
/// it while deliveries are on their way.
const fn remaining(seen: u32, limit: u32, sent: u32) -> u32 {
    limit.saturating_sub(sent.wrapping_sub(seen))
}

/// The format codes of an empty list, a list whose size fits one byte, any other list, and null.
const LIST0: u8 = 0x45;
const LIST8: u8 = 0xc0;
const LIST32: u8 = 0xd0;
const NULL: u8 = 0x40;

/// The state of one connection that a client opened.
#[derive(Debug)]
pub(crate) struct Connection<H> {
    handler: H,
    container_id: String,
    mechanisms: Vec<String>,
    max_message_size: Option<u64>,
    phase: Phase,
    output: Vec<u8>,
    remote_max_frame_size: u32,
    remote_idle_time_out: Option<Duration>,
    sessions: BTreeMap<u16, Session>,
    /// The channels of the sessions that Azure Double ended with an error, whose frames it ignores
    /// until the client ends them too.
    ended: BTreeSet<u16>,
}

fn send(output: &mut Vec<u8>, channel: u16, performative: &Performative, payload: &[u8]) {
    let mut body = encode_performative(performative);
    body.extend_from_slice(payload);
    output.extend(frame::encode(Kind::Amqp, channel, &body));
}

/// Encodes `performative` with every field that the specification lists for it. The encoder leaves
/// out the null fields at the end, as the specification allows, but the Python clients
/// azure-eventhub and azure-servicebus read fields by position and fail on a shorter list.
fn encode_performative(performative: &Performative) -> Vec<u8> {
    let fields: u8 = match performative {
        Performative::Open(_) => 10,
        Performative::Begin(_) => 8,
        Performative::Attach(_) => 14,
        Performative::Flow(_) | Performative::Transfer(_) => 11,
        Performative::Disposition(_) => 6,
        Performative::Detach(_) => 3,
        Performative::End(_) | Performative::Close(_) => 1,
    };
    let short =
        serde_amqp::to_vec(performative).expect("a performative this crate builds always encodes");
    // The descriptor, and then a list with a count of its fields, whose type depends on its size.
    let (descriptor, list) = short.split_at(3);
    let (count, items) = match list[0] {
        LIST0 => (0, &list[1..]),
        LIST8 => (list[2], &list[3..]),
        // A performative has far fewer than 256 fields, so the last byte of the count holds it.
        _ => (list[8], &list[9..]),
    };
    let missing = usize::from(fields.saturating_sub(count));
    let size = items.len() + missing;
    let mut full = descriptor.to_vec();
    if let Ok(size) = u8::try_from(size + 1) {
        full.extend([LIST8, size, fields]);
    } else {
        let size = u32::try_from(size + 4).expect("a performative fits a 32-bit size");
        full.push(LIST32);
        full.extend(size.to_be_bytes());
        full.extend(u32::from(fields).to_be_bytes());
    }
    full.extend_from_slice(items);
    full.resize(full.len() + missing, NULL);
    full
}

/// `error` with an empty map for its information when it has none. The Python clients azure-eventhub
/// and azure-servicebus read the information of the error that closes a connection or rejects a
/// message without checking that it's there.
fn with_information(error: Error) -> Error {
    Error {
        info: error.info.or_else(|| Some(Box::default())),
        ..error
    }
}

/// The state that tells the client `outcome`.
fn delivery_state(outcome: Outcome) -> DeliveryState {
    DeliveryState::from(match outcome {
        Outcome::Rejected(Rejected { error }) => Outcome::Rejected(Rejected {
            error: error.map(with_information),
        }),
        other => other,
    })
}

fn encode_transfer(transfer: &Transfer) -> Vec<u8> {
    encode_performative(&Performative::Transfer(transfer.clone()))
}

/// The attach that answers the client's, with the source or the target left out when the link
/// is refused, so the client expects the detach that follows, and with the largest message the
/// service accepts on the link, when the handler or the settings give one.
fn attach_reply(
    attach: Attach,
    direction: Direction,
    refused: bool,
    max_message_size: Option<u64>,
) -> Attach {
    Attach {
        name: attach.name,
        handle: attach.handle,
        role: opposite(direction),
        snd_settle_mode: attach.snd_settle_mode,
        rcv_settle_mode: match direction {
            Direction::FromClient => ReceiverSettleMode::First,
            Direction::ToClient => attach.rcv_settle_mode,
        },
        source: if refused && direction == Direction::ToClient {
            None
        } else {
            attach.source
        },
        target: if refused && direction == Direction::FromClient {
            None
        } else {
            attach.target
        },
        unsettled: None,
        incomplete_unsettled: false,
        initial_delivery_count: (direction == Direction::ToClient).then_some(0),
        max_message_size,
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    }
}

const fn opposite(direction: Direction) -> Role {
    match direction {
        Direction::FromClient => Role::Receiver,
        Direction::ToClient => Role::Sender,
    }
}

fn link_flow(session: &Session, state: &LinkState, echo: bool) -> Performative {
    Performative::Flow(Flow {
        next_incoming_id: Some(session.next_incoming_id),
        incoming_window: u32::MAX,
        next_outgoing_id: session.next_outgoing_id,
        outgoing_window: u32::MAX,
        handle: Some(Handle(state.link.handle)),
        delivery_count: Some(state.delivery_count),
        link_credit: Some(state.credit),
        available: None,
        drain: state.drain,
        echo,
        properties: None,
    })
}

/// The target address of an attach from the client.
fn target_address(attach: &Attach) -> Option<String> {
    attach.target.as_deref().and_then(|target| match target {
        TargetArchetype::Target(target) => target.address.clone(),
        #[expect(
            unreachable_patterns,
            reason = "a coordinator target exists only with the transaction feature of fe2o3-amqp-types"
        )]
        _ => None,
    })
}

/// The link that an attach from the client opens.
fn link(channel: u16, attach: &Attach, direction: Direction) -> Link {
    let source = attach.source.as_ref();
    let (address, (filters, filter_values)) = match direction {
        Direction::FromClient => (target_address(attach), (Vec::new(), Vec::new())),
        Direction::ToClient => (
            source.and_then(|source| source.address.clone()),
            source
                .and_then(|source| source.filter.as_ref())
                .into_iter()
                .flat_map(|filters| filters.iter())
                .map(|(name, value)| (name.0.clone(), value.clone()))
                .unzip(),
        ),
    };
    Link {
        channel,
        handle: attach.handle.0,
        name: attach.name.clone(),
        direction,
        address,
        settled_on_send: attach.snd_settle_mode == SenderSettleMode::Settled,
        filters,
        filter_values,
        properties: attach
            .properties
            .iter()
            .flat_map(|properties| properties.iter())
            .map(|(name, value)| (name.0.clone(), value.clone()))
            .collect(),
        desired_capabilities: attach
            .desired_capabilities
            .iter()
            .flat_map(|capabilities| capabilities.0.iter())
            .map(|capability| capability.0.clone())
            .collect(),
    }
}

/// The node that a link with `address` going `direction` reaches.
fn node_of(address: Option<&str>, direction: Direction) -> Node {
    match (address, direction) {
        (Some(cbs::NODE), Direction::FromClient) => Node::CbsRequests,
        (Some(cbs::NODE), Direction::ToClient) => Node::Replies,
        (Some(address), Direction::FromClient) if request::is_node(address) => Node::Requests,
        (Some(address), Direction::ToClient) if request::is_node(address) => Node::Replies,
        _ => Node::Service,
    }
}

/// Gives `request`, which the client sent on `link` to `node`, to the node: the outcome that
/// settles its delivery, and the reply to send when the node answers it.
fn respond<H: Handler>(
    handler: &mut H,
    node: Node,
    link: &Link,
    request: &Message,
) -> (Outcome, Option<Outgoing>) {
    let accepted = Outcome::Accepted(fe2o3_amqp_types::messaging::Accepted {});
    if node == Node::CbsRequests {
        let status = match cbs::put_token(request) {
            Ok(token) => handler.put_token(token),
            Err(cbs::Refusal::Malformed(description)) => cbs::Status::new(400, description),
            Err(cbs::Refusal::Operation(name)) => {
                let description = format!("The $cbs node has no operation {name}.");
                return (rejected(AmqpError::NotImplemented, description), None);
            }
        };
        return (accepted, Some(cbs::reply(request, &status)));
    }
    let response = match handler.request(link, request) {
        Ok(response) => response,
        Err(error) => return (Outcome::Rejected(Rejected { error: Some(error) }), None),
    };
    match request::reply(request, &response) {
        Ok(reply) => (accepted, Some(reply)),
        Err(error) => {
            let description = format!("The response doesn't encode: {error}");
            (rejected(AmqpError::InternalError, description), None)
        }
    }
}

fn rejected(
    condition: impl Into<fe2o3_amqp_types::definitions::ErrorCondition>,
    description: String,
) -> Outcome {
    Outcome::Rejected(Rejected {
        error: Some(Error::new(condition, Some(description), None)),
    })
}

impl<H: Handler> Connection<H> {
    pub(crate) const fn new(
        handler: H,
        container_id: String,
        mechanisms: Vec<String>,
        max_message_size: Option<u64>,
    ) -> Self {
        Self {
            handler,
            container_id,
            mechanisms,
            max_message_size,
            phase: Phase::SaslHeader,
            output: Vec::new(),
            remote_max_frame_size: MIN_MAX_FRAME_SIZE,
            remote_idle_time_out: None,
            sessions: BTreeMap::new(),
            ended: BTreeSet::new(),
        }
    }

    /// Whether the next input is a protocol header rather than a frame.
    pub(crate) fn expects_header(&self) -> bool {
        matches!(self.phase, Phase::SaslHeader | Phase::AmqpHeader)
    }

    /// Whether the connection has ended, once the collected bytes are written.
    pub(crate) fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// How often to send an empty frame, so the client's idle timeout doesn't close the connection.
    pub(crate) fn heartbeat(&self) -> Option<Duration> {
        self.remote_idle_time_out.map(|idle| idle / 2)
    }

    /// The bytes to write, which the connection forgets.
    pub(crate) fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    /// Collects an empty frame.
    pub(crate) fn send_heartbeat(&mut self) {
        if self.phase == Phase::Opened {
            self.output.extend(frame::encode(Kind::Amqp, 0, &[]));
        }
    }

    /// Takes one header or frame from the client.
    pub(crate) fn input(&mut self, input: Input) {
        match (self.phase, input) {
            (Phase::SaslHeader, Input::Header(header)) => {
                self.output.extend_from_slice(&SASL_HEADER);
                if header == SASL_HEADER {
                    let mechanisms = SaslMechanisms {
                        sasl_server_mechanisms: Array(
                            self.mechanisms
                                .iter()
                                .map(|name| Symbol::from(name.as_str()))
                                .collect(),
                        ),
                    };
                    self.send_sasl(
                        &serde_amqp::to_vec(&mechanisms).expect("symbols always encode"),
                    );
                    self.phase = Phase::SaslInit;
                } else {
                    self.phase = Phase::Done;
                }
            }
            (Phase::SaslInit, Input::Frame(frame)) if frame.kind == Kind::Sasl => {
                let init = encoding::value_len(&frame.body, 0)
                    .ok()
                    .and_then(|length| serde_amqp::from_slice(&frame.body[..length]).ok());
                let code = match init {
                    Some(SaslInit { mechanism, .. }) if self.mechanisms.contains(&mechanism.0) => {
                        SaslCode::Ok
                    }
                    _ => SaslCode::Auth,
                };
                self.phase = if code == SaslCode::Ok {
                    Phase::AmqpHeader
                } else {
                    Phase::Done
                };
                let outcome = SaslOutcome {
                    code,
                    additional_data: None,
                };
                self.send_sasl(&serde_amqp::to_vec(&outcome).expect("an outcome always encodes"));
            }
            (Phase::AmqpHeader, Input::Header(header)) => {
                self.output.extend_from_slice(&AMQP_HEADER);
                self.phase = if header == AMQP_HEADER {
                    Phase::Open
                } else {
                    Phase::Done
                };
            }
            (Phase::Open | Phase::Opened, Input::Frame(frame)) if frame.kind == Kind::Amqp => {
                if !frame.body.is_empty() {
                    self.frame(frame.channel, &frame.body);
                }
            }
            (Phase::Done, _) => {}
            _ => {
                self.framing_error(
                    "The frame or header isn't the one the connection expects next.",
                );
            }
        }
    }

    /// Ends the connection because its bytes break the framing rules.
    pub(crate) fn framing_error(&mut self, description: &str) {
        if self.phase == Phase::Opened {
            self.close(Some(Error::new(
                ConnectionError::FramingError,
                Some(description.to_owned()),
                None,
            )));
        } else {
            self.phase = Phase::Done;
        }
    }

    /// Ends the connection because the client went away, and detaches every link.
    pub(crate) fn ended(&mut self) {
        self.detach_all();
        self.phase = Phase::Done;
    }

    fn send_sasl(&mut self, body: &[u8]) {
        self.output.extend(frame::encode(Kind::Sasl, 0, body));
    }

    fn close(&mut self, error: Option<Error>) {
        self.detach_all();
        let error = error.map(with_information);
        send(
            &mut self.output,
            0,
            &Performative::Close(Close { error }),
            &[],
        );
        self.phase = Phase::Done;
    }

    fn detach_all(&mut self) {
        for session in std::mem::take(&mut self.sessions).into_values() {
            self.detach_links(session);
        }
    }

    fn detach_links(&mut self, session: Session) {
        for state in session.links.into_values() {
            if state.handled {
                self.handler.detach(&state.link);
            }
        }
    }

    fn frame(&mut self, channel: u16, body: &[u8]) {
        let decoded = encoding::value_len(body, 0).and_then(|length| {
            serde_amqp::from_slice::<Performative>(&body[..length])
                .map(|performative| (performative, &body[length..]))
                .map_err(|error| encoding::DecodeError(error.to_string()))
        });
        let (performative, payload) = match decoded {
            Ok(decoded) => decoded,
            Err(error) => {
                let error = Error::new(
                    AmqpError::DecodeError,
                    Some(format!("The performative doesn't decode: {error}")),
                    None,
                );
                return self.close(Some(error));
            }
        };
        match (self.phase, performative) {
            (Phase::Open, Performative::Open(open)) => self.open(&open),
            (Phase::Opened, Performative::Open(_)) => self.close(Some(Error::new(
                AmqpError::IllegalState,
                Some("The connection is already open.".to_owned()),
                None,
            ))),
            (Phase::Opened, Performative::Close(_)) => self.close(None),
            (Phase::Opened, Performative::Begin(begin)) => self.begin(channel, &begin),
            (Phase::Opened, performative) if self.ended.contains(&channel) => {
                if matches!(performative, Performative::End(_)) {
                    self.ended.remove(&channel);
                }
            }
            (Phase::Opened, performative) => {
                if !self.sessions.contains_key(&channel) {
                    let description = format!("The channel {channel} has no session.");
                    return self.close(Some(Error::new(
                        ConnectionError::FramingError,
                        Some(description),
                        None,
                    )));
                }
                match performative {
                    Performative::Attach(attach) => self.attach(channel, attach),
                    Performative::Flow(flow) => self.flow(channel, &flow),
                    Performative::Transfer(transfer) => self.transfer(channel, &transfer, payload),
                    Performative::Disposition(disposition) => {
                        self.disposition(channel, &disposition);
                    }
                    Performative::Detach(detach) => self.detach(channel, &detach),
                    Performative::End(_) => self.end(channel),
                    Performative::Open(_) | Performative::Begin(_) | Performative::Close(_) => {
                        unreachable!("the outer match handles these")
                    }
                }
            }
            _ => self.close(Some(Error::new(
                AmqpError::IllegalState,
                Some("The connection must open before anything else.".to_owned()),
                None,
            ))),
        }
    }

    fn open(&mut self, open: &Open) {
        self.remote_max_frame_size = open.max_frame_size.0.max(MIN_MAX_FRAME_SIZE);
        self.remote_idle_time_out = open
            .idle_time_out
            .filter(|idle| *idle > 0)
            .map(|idle| Duration::from_millis(u64::from(idle)));
        let ours = Open {
            container_id: self.container_id.clone(),
            hostname: None,
            max_frame_size: MaxFrameSize(MAX_FRAME_SIZE),
            channel_max: ChannelMax::default(),
            idle_time_out: None,
            outgoing_locales: None,
            incoming_locales: None,
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        send(&mut self.output, 0, &Performative::Open(ours), &[]);
        self.phase = Phase::Opened;
        if let Err(error) = self.handler.open(open.hostname.as_deref()) {
            self.close(Some(error));
        }
    }

    fn begin(&mut self, channel: u16, begin: &Begin) {
        if begin.remote_channel.is_some()
            || self.sessions.contains_key(&channel)
            || self.ended.contains(&channel)
        {
            let description =
                format!("The channel {channel} already has a session, or the begin answers one.");
            return self.close(Some(Error::new(
                AmqpError::IllegalState,
                Some(description),
                None,
            )));
        }
        let session = Session {
            next_incoming_id: begin.next_outgoing_id,
            window: begin.incoming_window,
            ..Session::default()
        };
        let ours = Begin {
            remote_channel: Some(channel),
            next_outgoing_id: session.next_outgoing_id,
            incoming_window: u32::MAX,
            outgoing_window: u32::MAX,
            // One below the default, because the encoder writes a default as null and the Python
            // clients azure-eventhub and azure-servicebus compare this field with a number.
            handle_max: Handle(u32::MAX - 1),
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        send(&mut self.output, channel, &Performative::Begin(ours), &[]);
        self.sessions.insert(channel, session);
    }

    fn attach(&mut self, channel: u16, attach: Attach) {
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        let direction = match attach.role {
            Role::Sender => Direction::FromClient,
            Role::Receiver => Direction::ToClient,
        };
        let link = link(channel, &attach, direction);
        let reply_address = target_address(&attach);
        let node = node_of(link.address.as_deref(), direction);
        if session.links.contains_key(&link.handle) || session.detached.contains(&link.handle) {
            let description = format!("The handle {} is in use.", link.handle);
            let error = Error::new(SessionError::HandleInUse, Some(description), None);
            return self.close(Some(error));
        }
        let handled = link.address.as_deref() != Some(cbs::NODE);
        let result = if handled {
            self.handler.attach(&link)
        } else {
            Ok(())
        };
        let refused = result.is_err();
        let max_message_size = (handled && !refused)
            .then(|| self.handler.max_message_size(&link))
            .flatten()
            .or(self.max_message_size);
        let initial_delivery_count = attach.initial_delivery_count;
        let mut reply = attach_reply(attach, direction, refused, max_message_size);
        if node == Node::Replies {
            // Whatever the client asked for, each reply is sent settled.
            reply.snd_settle_mode = SenderSettleMode::Settled;
        }
        send(&mut self.output, channel, &Performative::Attach(reply), &[]);
        if let Err(error) = result {
            session.detached.insert(link.handle);
            let detach = Detach {
                handle: Handle(link.handle),
                closed: true,
                error: Some(error),
            };
            return send(
                &mut self.output,
                channel,
                &Performative::Detach(detach),
                &[],
            );
        }
        let state = LinkState {
            node,
            handled,
            delivery_count: match direction {
                Direction::FromClient => initial_delivery_count.unwrap_or(0),
                Direction::ToClient => 0,
            },
            credit: match direction {
                Direction::FromClient => LINK_CREDIT,
                Direction::ToClient => 0,
            },
            drain: false,
            max_message_size,
            reply_address,
            replies: VecDeque::new(),
            link,
        };
        if direction == Direction::FromClient {
            send(
                &mut self.output,
                channel,
                &link_flow(session, &state, false),
                &[],
            );
        }
        session.links.insert(state.link.handle, state);
    }

    fn flow(&mut self, channel: u16, flow: &Flow) {
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        if let Some(Handle(handle)) = flow.handle
            && !session.links.contains_key(&handle)
            && !session.detached.contains(&handle)
        {
            return self.end_without_link(channel, handle);
        }
        // The field is left out only before the client knows the first ID, which is 0.
        session.window = remaining(
            flow.next_incoming_id.unwrap_or(0),
            flow.incoming_window,
            session.next_outgoing_id,
        );
        let Some(Handle(handle)) = flow.handle else {
            if flow.echo {
                let ours = Flow {
                    next_incoming_id: Some(session.next_incoming_id),
                    incoming_window: u32::MAX,
                    next_outgoing_id: session.next_outgoing_id,
                    outgoing_window: u32::MAX,
                    handle: None,
                    delivery_count: None,
                    link_credit: None,
                    available: None,
                    drain: false,
                    echo: false,
                    properties: None,
                };
                send(&mut self.output, channel, &Performative::Flow(ours), &[]);
            }
            return;
        };
        let Some(state) = session.links.get_mut(&handle) else {
            return;
        };
        if state.link.direction == Direction::ToClient {
            // The field is left out only before the client knows the first count, which is 0.
            let delivery_count = flow.delivery_count.unwrap_or(0);
            state.credit = remaining(
                delivery_count,
                flow.link_credit.unwrap_or(0),
                state.delivery_count,
            );
            state.drain = flow.drain;
        }
        if flow.echo {
            let state = &session.links[&handle];
            send(
                &mut self.output,
                channel,
                &link_flow(session, state, false),
                &[],
            );
        }
    }

    fn transfer(&mut self, channel: u16, transfer: &Transfer, payload: &[u8]) {
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        session.next_incoming_id = session.next_incoming_id.wrapping_add(1);
        let handle = transfer.handle.0;
        if session.detached.contains(&handle) {
            return;
        }
        if !session.links.contains_key(&handle) {
            return self.end_without_link(channel, handle);
        }
        let Some(state) = session
            .links
            .get_mut(&handle)
            .filter(|state| state.link.direction == Direction::FromClient)
        else {
            let description = format!("The handle {handle} isn't a link that receives transfers.");
            return self.close(Some(Error::new(
                AmqpError::IllegalState,
                Some(description),
                None,
            )));
        };
        let partial = session.partial.entry(handle).or_insert_with(|| Partial {
            delivery_id: transfer.delivery_id.unwrap_or(0),
            format: transfer.message_format.unwrap_or(0),
            settled: false,
            payload: Vec::new(),
        });
        partial.settled |= transfer.settled.unwrap_or(false);
        let size = (partial.payload.len() + payload.len()) as u64;
        if let Some(limit) = state.max_message_size
            && limit > 0
            && size > limit
            && !transfer.aborted
        {
            let description = format!("The message is larger than the link's {limit} bytes.");
            let error = Error::new(LinkError::MessageSizeExceeded, Some(description), None);
            return self.detach_with(channel, handle, error);
        }
        partial.payload.extend_from_slice(payload);
        if transfer.more && !transfer.aborted {
            return;
        }
        let partial = session
            .partial
            .remove(&handle)
            .expect("the transfer added it");
        state.delivery_count = state.delivery_count.wrapping_add(1);
        state.credit = state.credit.saturating_sub(1);
        if transfer.aborted {
            return self.renew_credit(channel, handle);
        }
        let decoded = if state.node == Node::Requests
            && self.handler.takes_requests_without_a_body(&state.link)
        {
            Message::decode_request(&partial.payload)
        } else {
            Message::decode(&partial.payload)
        };
        let (outcome, full) = match decoded {
            Err(error) => (rejected(AmqpError::DecodeError, error.0), None),
            Ok(mut message) => {
                message.format = partial.format;
                self.take(channel, handle, message)
            }
        };
        if !partial.settled {
            let disposition = Disposition {
                role: Role::Receiver,
                first: partial.delivery_id,
                last: None,
                settled: true,
                state: Some(delivery_state(outcome)),
                batchable: false,
            };
            send(
                &mut self.output,
                channel,
                &Performative::Disposition(disposition),
                &[],
            );
        }
        self.renew_credit(channel, handle);
        if let Some((reply_channel, reply_handle, error)) = full {
            self.detach_with(reply_channel, reply_handle, error);
        }
    }

    /// Gives the client more credit to send on the link with `handle` once half of it is used.
    fn renew_credit(&mut self, channel: u16, handle: u32) {
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        let state = session
            .links
            .get_mut(&handle)
            .expect("the caller checked the link");
        if state.credit <= LINK_CREDIT / 2 {
            state.credit = LINK_CREDIT;
            let state = &session.links[&handle];
            send(
                &mut self.output,
                channel,
                &link_flow(session, state, false),
                &[],
            );
        }
    }

    /// Takes `message`, which the client sent on the link with `handle`: the outcome that settles
    /// its delivery, and the reply link to detach, with its error, when too many replies wait on
    /// it for the client's credit or window. A request takes effect only when its reply has a link
    /// to go to with room for it.
    fn take(
        &mut self,
        channel: u16,
        handle: u32,
        message: Message,
    ) -> (Outcome, Option<(u16, u32, Error)>) {
        let state = &self.sessions[&channel].links[&handle];
        if matches!(state.node, Node::Service | Node::Replies) {
            return (self.handler.transfer(&state.link, message), None);
        }
        let node = state.link.address.as_deref();
        let reply_to = message
            .properties
            .as_ref()
            .and_then(|properties| properties.reply_to.as_deref());
        let Some((reply_channel, reply_handle)) = self.reply_link(channel, node, reply_to) else {
            let node = node.unwrap_or_default();
            let description = reply_to.map_or_else(
                || format!("The request names no reply-to, and its session doesn't have exactly one link from {node}."),
                |to| format!("The connection has no link from {node} to the request's reply-to {to}."),
            );
            return (rejected(AmqpError::NotFound, description), None);
        };
        if let Some(error) = self.sessions[&reply_channel].full(reply_handle) {
            let refused = Outcome::Rejected(Rejected {
                error: Some(error.clone()),
            });
            return (refused, Some((reply_channel, reply_handle, error)));
        }
        let (outcome, reply) = respond(&mut self.handler, state.node, &state.link, &message);
        let replies = self
            .sessions
            .get_mut(&reply_channel)
            .and_then(|session| session.links.get_mut(&reply_handle))
            .map(|state| &mut state.replies);
        if let (Some(replies), Some(reply)) = (replies, reply) {
            replies.push_back(reply);
        }
        (outcome, None)
    }

    /// The link from the node at `node` that carries the reply to a request on `channel`: one
    /// whose target address is `reply_to`, first in the request's session. A request without a
    /// reply-to gets its reply on the only link from the node in its session. The released Python
    /// clients send such requests to `$cbs`, and `azure-eventhub` 5.15.1 also to `$management`
    /// ([`execute_operation`](https://github.com/Azure/azure-sdk-for-python/blob/62bd691144ac1269e2a081a6baddaefab913e16c/sdk/eventhub/azure-eventhub/azure/eventhub/_pyamqp/management_link.py#L234-L236)).
    fn reply_link(
        &self,
        channel: u16,
        node: Option<&str>,
        reply_to: Option<&str>,
    ) -> Option<(u16, u32)> {
        let from_node = |session: &Session| -> Vec<u32> {
            let links = session.links.values().filter(|state| {
                state.node == Node::Replies
                    && request::same_node(state.link.address.as_deref(), node)
                    && (reply_to.is_none() || state.reply_address.as_deref() == reply_to)
            });
            links.map(|state| state.link.handle).collect()
        };
        let own = from_node(self.sessions.get(&channel)?);
        if reply_to.is_none() {
            return (own.len() == 1).then(|| (channel, own[0]));
        }
        own.first().map(|handle| (channel, *handle)).or_else(|| {
            self.sessions
                .iter()
                .find_map(|(other, session)| Some((*other, *from_node(session).first()?)))
        })
    }

    fn disposition(&mut self, channel: u16, disposition: &Disposition) {
        if disposition.role != Role::Receiver {
            return;
        }
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        let first = disposition.first;
        let last = disposition.last.unwrap_or(first);
        // Delivery IDs are serial numbers, so the ones after the largest start again from 0.
        if last.wrapping_sub(first) > u32::MAX / 2 {
            let description = format!("The disposition's last, {last}, is before its {first}.");
            let error = Error::new(AmqpError::InvalidField, Some(description), None);
            return self.close(Some(error));
        }
        let range = |ids| session.unsettled.range(ids).map(|(id, _)| *id);
        let ids: Vec<u32> = if first <= last {
            range(first..=last).collect()
        } else {
            range(first..=u32::MAX).chain(range(0..=last)).collect()
        };
        let outcome = match &disposition.state {
            Some(DeliveryState::Accepted(accepted)) => Outcome::Accepted(accepted.clone()),
            Some(DeliveryState::Rejected(rejected)) => Outcome::Rejected(rejected.clone()),
            Some(DeliveryState::Released(released)) => Outcome::Released(released.clone()),
            Some(DeliveryState::Modified(modified)) => Outcome::Modified(modified.clone()),
            _ if disposition.settled && !ids.is_empty() => {
                let error = Error::new(
                    AmqpError::NotImplemented,
                    Some("Azure Double settles a delivery only with an outcome.".to_owned()),
                    None,
                );
                return self.close(Some(error));
            }
            _ => return,
        };
        for id in ids {
            let (link, tag) = session.unsettled.remove(&id).expect("the range found it");
            let decided = self.handler.settle(&link, &tag, outcome.clone());
            if !disposition.settled {
                let reply = Disposition {
                    role: Role::Sender,
                    first: id,
                    last: None,
                    settled: true,
                    state: Some(delivery_state(decided)),
                    batchable: false,
                };
                send(
                    &mut self.output,
                    channel,
                    &Performative::Disposition(reply),
                    &[],
                );
            }
        }
    }

    fn detach(&mut self, channel: u16, detach: &Detach) {
        let session = self
            .sessions
            .get_mut(&channel)
            .expect("the caller checked the channel");
        if session.detached.remove(&detach.handle.0) {
            return;
        }
        let Some(state) = session.remove_link(detach.handle.0) else {
            return self.end_without_link(channel, detach.handle.0);
        };
        if state.handled {
            self.handler.detach(&state.link);
        }
        let reply = Detach {
            handle: detach.handle.clone(),
            closed: detach.closed,
            error: None,
        };
        send(&mut self.output, channel, &Performative::Detach(reply), &[]);
    }

    /// Detaches the link with `handle` because of `error`.
    fn detach_with(&mut self, channel: u16, handle: u32, error: Error) {
        let Some(session) = self.sessions.get_mut(&channel) else {
            return;
        };
        let Some(state) = session.remove_link(handle) else {
            return;
        };
        session.detached.insert(handle);
        if state.handled {
            self.handler.detach(&state.link);
        }
        let detach = Detach {
            handle: Handle(handle),
            closed: true,
            error: Some(error),
        };
        send(
            &mut self.output,
            channel,
            &Performative::Detach(detach),
            &[],
        );
    }

    fn end(&mut self, channel: u16) {
        let session = self
            .sessions
            .remove(&channel)
            .expect("the caller checked the channel");
        self.detach_links(session);
        send(
            &mut self.output,
            channel,
            &Performative::End(End { error: None }),
            &[],
        );
    }

    /// Ends the session on `channel`, whose client sent a frame for a link on `handle`, which has
    /// none.
    fn end_without_link(&mut self, channel: u16, handle: u32) {
        let description = format!("The handle {handle} has no link.");
        let error = Error::new(SessionError::UnattachedHandle, Some(description), None);
        let session = self
            .sessions
            .remove(&channel)
            .expect("the caller checked the channel");
        self.detach_links(session);
        self.ended.insert(channel);
        let end = End { error: Some(error) };
        send(&mut self.output, channel, &Performative::End(end), &[]);
    }

    /// Detaches each link that the handler no longer keeps open.
    fn check_links(&mut self) {
        let mut ended = Vec::new();
        for (channel, session) in &self.sessions {
            for (handle, state) in &session.links {
                if state.handled
                    && let Err(error) = self.handler.check(&state.link)
                {
                    ended.push((*channel, *handle, error));
                }
            }
        }
        for (channel, handle, error) in ended {
            self.detach_with(channel, handle, error);
        }
    }

    /// Detaches the links that the handler ends, then sends what each link that sends to the
    /// client has credit for, and the client's window has room for: the replies of `$cbs` and of
    /// request-response nodes, and the deliveries that the handler has. Returns whether a link got
    /// [`MAX_FETCH`] of them, so the handler may have more for it.
    pub(crate) fn pump(&mut self) -> bool {
        let mut more = false;
        if self.phase != Phase::Opened {
            return more;
        }
        self.check_links();
        for (channel, session) in &mut self.sessions {
            session.send_waiting(&mut self.output);
            let handles: Vec<u32> = session.links.keys().copied().collect();
            for handle in handles {
                let state = session.links.get_mut(&handle).expect("the link is there");
                if state.link.direction != Direction::ToClient {
                    continue;
                }
                // Each delivery takes at least one frame, so asking for no more than the window has
                // room for keeps the rest with the service, where another client can get them.
                let room = if session.waiting.is_empty() {
                    state.credit.min(session.window).min(MAX_FETCH)
                } else {
                    0
                };
                let credit = state.credit;
                let mut deliveries = Vec::new();
                if state.node == Node::Replies {
                    let count = state.replies.len().min(room as usize);
                    let sent = state.delivery_count;
                    for (index, reply) in (0_u32..).zip(state.replies.drain(..count)) {
                        let tag = sent.wrapping_add(index);
                        deliveries.push(Delivery::new(tag.to_be_bytes().to_vec(), reply));
                    }
                } else if room > 0 {
                    deliveries = self.handler.fetch(&state.link, room);
                    deliveries.truncate(room as usize);
                }
                more |= deliveries.len() == MAX_FETCH as usize;
                // More may wait only when the room is less than the credit, and all of it is used. A
                // window of 0 can't tell, so a drain then waits for the window.
                let limited = room < credit && deliveries.len() == room as usize;
                let settled = state.node == Node::Replies || state.link.settled_on_send;
                for delivery in deliveries {
                    let id = session.next_delivery_id;
                    session.next_delivery_id = id.wrapping_add(1);
                    state.delivery_count = state.delivery_count.wrapping_add(1);
                    state.credit -= 1;
                    let payload = delivery
                        .message
                        .encode()
                        .expect("message annotations always encode");
                    let transfer = Transfer {
                        handle: Handle(handle),
                        delivery_id: Some(id),
                        delivery_tag: Some(Binary::from(delivery.tag.clone())),
                        message_format: Some(0),
                        settled: Some(settled),
                        more: false,
                        rcv_settle_mode: None,
                        state: None,
                        resume: false,
                        aborted: false,
                        batchable: false,
                    };
                    let frames =
                        transfer_frames(self.remote_max_frame_size, *channel, transfer, &payload);
                    let end = frames.len() - 1;
                    session
                        .waiting
                        .extend(
                            frames
                                .into_iter()
                                .enumerate()
                                .map(|(index, frame)| Waiting {
                                    handle,
                                    last: index == end,
                                    frame,
                                }),
                        );
                    if !settled {
                        let unsettled = (state.link.clone(), delivery.tag);
                        session.unsettled.insert(id, unsettled);
                    }
                }
                session.send_waiting(&mut self.output);
                let state = session.links.get_mut(&handle).expect("the link is there");
                if state.drain && !limited && session.waiting.is_empty() {
                    state.delivery_count = state.delivery_count.wrapping_add(state.credit);
                    state.credit = 0;
                    let state = &session.links[&handle];
                    send(
                        &mut self.output,
                        *channel,
                        &link_flow(session, state, false),
                        &[],
                    );
                    if let Some(state) = session.links.get_mut(&handle) {
                        state.drain = false;
                    }
                }
            }
        }
        more
    }
}

/// The frames of one delivery, as many as the client's maximum frame size needs.
fn transfer_frames(
    max_frame_size: u32,
    channel: u16,
    transfer: Transfer,
    payload: &[u8],
) -> Vec<Vec<u8>> {
    let room = max_frame_size as usize - 8;
    let last = encode_transfer(&transfer);
    let more = encode_transfer(&Transfer {
        more: true,
        ..transfer
    });
    let mut frames = Vec::new();
    let mut rest = payload;
    while last.len() + rest.len() > room {
        let (now, later) = rest.split_at(room - more.len());
        frames.push(frame::encode(
            Kind::Amqp,
            channel,
            &[more.as_slice(), now].concat(),
        ));
        rest = later;
    }
    frames.push(frame::encode(
        Kind::Amqp,
        channel,
        &[last.as_slice(), rest].concat(),
    ));
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list whose size fits one byte is encoded with one, and any other with four, also when the
    /// null fields at the end are what makes the size too large for one byte.
    #[test]
    fn a_performative_with_all_its_fields_decodes_at_each_side_of_the_short_list_limit() {
        for (size, code) in [(254_usize, LIST8), (255, LIST8), (256, LIST32)] {
            // The size counts one byte for the number of fields, two before the text of the
            // container's ID, and one for each of the other nine fields, which are null.
            let open = Performative::Open(Open {
                container_id: "c".repeat(size - 12),
                hostname: None,
                max_frame_size: MaxFrameSize::default(),
                channel_max: ChannelMax::default(),
                idle_time_out: None,
                outgoing_locales: None,
                incoming_locales: None,
                offered_capabilities: None,
                desired_capabilities: None,
                properties: None,
            });
            let encoded = encode_performative(&open);
            assert_eq!(encoded[3], code, "{size}");
            let (length, fields) = if code == LIST8 {
                (5 + usize::from(encoded[4]), u32::from(encoded[5]))
            } else {
                let number = |at: usize| {
                    u32::from_be_bytes(encoded[at..at + 4].try_into().expect("four bytes"))
                };
                (8 + number(4) as usize, number(8))
            };
            assert_eq!((length, fields), (encoded.len(), 10), "{size}");
            let decoded: Performative = serde_amqp::from_slice(&encoded).expect("the list decodes");
            assert_eq!(format!("{decoded:?}"), format!("{open:?}"));
        }
    }
}
