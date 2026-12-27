//! Drives `serve` over an in-memory stream the way an AMQP 1.0 client does, frame by frame.

use std::sync::mpsc;
use std::time::Duration;

use azure_double_amqp::serde_amqp::described::Described;
use azure_double_amqp::serde_amqp::descriptor::Descriptor;
use azure_double_amqp::types::definitions::{
    AmqpError, Error, ErrorCondition, Handle, LinkError, ReceiverSettleMode, Role,
    SenderSettleMode, SessionError,
};
use azure_double_amqp::types::messaging::annotations::OwnedKey;
use azure_double_amqp::types::messaging::{
    Accepted, AmqpValue, ApplicationProperties, Data, DeliveryState, Header, MessageAnnotations,
    MessageId, Outcome, Properties, Rejected, Source, Target, TargetArchetype,
};
use azure_double_amqp::types::performatives::{
    Attach, Begin, ChannelMax, Close, Detach, Disposition, End, Flow, MaxFrameSize, Open,
    Performative, Transfer,
};
use azure_double_amqp::types::primitives::{Array, Binary, OrderedMap, SimpleValue, Symbol, Value};
use azure_double_amqp::types::sasl::{SaslCode, SaslInit, SaslMechanisms, SaslOutcome};
use azure_double_amqp::{
    Delivery, Handler, Link, Message, Outgoing, PutToken, Response, Settings, Status, StatusNames,
    serve,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};

const AMQP: [u8; 8] = *b"AMQP\x00\x01\x00\x00";
const SASL: [u8; 8] = *b"AMQP\x03\x01\x00\x00";
const LOCK_TOKEN: [u8; 16] = [0x5a; 16];
const REFUSED: &str = "refused.servicebus.example";
const BODY_NEEDED: &str = "/body-needed/$management";

/// A queue that keeps the bare messages it receives and refuses every settlement as lock-lost,
/// so a test sees the outcome the service decides rather than the one the client proposed. It
/// refuses a connection to [`REFUSED`] and a message in a format other than 0, and gives out the
/// messages that a test sends to `later`. It answers the request `large` with 1 MiB,
/// and `READ` with a property of its own. No call may ask it for more than 100 messages. It refuses
/// a link to `/describe` with what the attach carries, and ends a link to `/ends` once it stores a
/// message. A message on a link to `/small` may have at most 205 bytes. A request may have no body,
/// except on a link to [`BODY_NEEDED`].
struct Queue {
    events: mpsc::Sender<String>,
    stored: Vec<Vec<u8>>,
    later: mpsc::Receiver<Vec<u8>>,
}

impl Handler for Queue {
    fn open(&mut self, hostname: Option<&str>) -> Result<(), Error> {
        self.events
            .send(format!("open {}", hostname.unwrap_or("-")))
            .expect("the test reads the events");
        if hostname == Some(REFUSED) {
            let description = Some("The namespace doesn't exist.".to_owned());
            return Err(Error::new(AmqpError::NotFound, description, None));
        }
        Ok(())
    }

    fn put_token(&mut self, token: PutToken) -> Status {
        self.events
            .send(format!(
                "put-token {} {} {}",
                token.audience, token.token_type, token.token
            ))
            .expect("the test reads the events");
        if token.token == "good" {
            Status::new(200, "OK")
        } else {
            Status::new(401, "Unauthorized")
        }
    }

    fn attach(&mut self, link: &Link) -> Result<(), Error> {
        if link.address.as_deref() == Some("/missing") {
            return Err(Error::new(
                AmqpError::NotFound,
                Some("The queue doesn't exist.".to_owned()),
                None,
            ));
        }
        if link.address.as_deref() == Some("/describe") {
            let description = format!(
                "{:?} {:?} {:?} {:?}",
                link.filters, link.filter_values, link.properties, link.desired_capabilities
            );
            return Err(Error::new(AmqpError::NotFound, Some(description), None));
        }
        if !link.filters.is_empty() {
            return Err(Error::new(
                AmqpError::NotImplemented,
                Some(format!("Filters: {}.", link.filters.join(", "))),
                None,
            ));
        }
        Ok(())
    }

    fn max_message_size(&self, link: &Link) -> Option<u64> {
        (link.address.as_deref() == Some("/small")).then_some(205)
    }

    fn check(&mut self, link: &Link) -> Result<(), Error> {
        let ends = matches!(link.address.as_deref(), Some("/ends" | "/ends/$management"));
        if ends && !self.stored.is_empty() {
            let description = Some("The link's time is over.".to_owned());
            return Err(Error::new(LinkError::DetachForced, description, None));
        }
        Ok(())
    }

    fn transfer(&mut self, _link: &Link, message: Message) -> Outcome {
        if message.format != 0 {
            let description = Some(format!("Format {:#x}.", message.format));
            let error = Error::new(AmqpError::NotImplemented, description, None);
            return Outcome::Rejected(Rejected { error: Some(error) });
        }
        self.stored.push(message.bare().to_vec());
        Outcome::Accepted(Accepted {})
    }

    fn takes_requests_without_a_body(&self, link: &Link) -> bool {
        link.address.as_deref() != Some(BODY_NEEDED)
    }

    fn request(&mut self, link: &Link, request: &Message) -> Result<Response, Error> {
        self.events
            .send(format!(
                "request {} {}",
                link.address.as_deref().unwrap_or("-"),
                request.operation().unwrap_or("-")
            ))
            .expect("the test reads the events");
        if request.operation() == Some("large") {
            let body = Value::Binary(Binary::from(vec![b'w'; 1024 * 1024]));
            return Ok(Response::new(200, body));
        }
        if request.operation() == Some("READ") {
            return Ok(Response::new(200, Value::Null).with_names(StatusNames::Hyphenated));
        }
        if request.operation() != Some("com.microsoft:peek-message") {
            return Err(Error::new(AmqpError::NotImplemented, None, None));
        }
        let mut body = OrderedMap::new();
        body.insert(
            Value::String("messages".to_owned()),
            Value::List(Vec::new()),
        );
        Ok(Response::new(204, Value::Map(body)).with_description("No messages"))
    }

    fn fetch(&mut self, _link: &Link, credit: u32) -> Vec<Delivery> {
        assert!(credit <= 100, "one call asks for {credit} deliveries");
        self.stored.extend(self.later.try_iter());
        let count = self.stored.len().min(credit as usize);
        let deliver = |bare| {
            let mut annotations = OrderedMap::new();
            annotations.insert(
                OwnedKey::Symbol(Symbol::from("x-opt-sequence-number")),
                Value::Long(1),
            );
            let message = Outgoing::new(Header::default(), bare)
                .with_annotations(MessageAnnotations(annotations));
            Delivery::new(LOCK_TOKEN.to_vec(), message)
        };
        self.stored.drain(..count).map(deliver).collect()
    }

    fn settle(&mut self, _link: &Link, tag: &[u8], outcome: Outcome) -> Outcome {
        self.events
            .send(format!("settle {} {}", tag.len(), outcome.is_accepted()))
            .expect("the test reads the events");
        let error = Error::new(lock_lost(), None, None);
        Outcome::Rejected(Rejected { error: Some(error) })
    }

    fn detach(&mut self, link: &Link) {
        self.events
            .send(format!("detach {}", link.address.as_deref().unwrap_or("-")))
            .expect("the test reads the events");
    }
}

fn lock_lost() -> ErrorCondition {
    ErrorCondition::Custom(Symbol::from("com.microsoft:message-lock-lost"))
}

struct Client {
    stream: DuplexStream,
}

impl Client {
    async fn write(&mut self, bytes: &[u8]) {
        self.stream
            .write_all(bytes)
            .await
            .expect("the server reads the client\'s bytes");
    }

    async fn header(&mut self) -> [u8; 8] {
        let mut header = [0; 8];
        self.stream
            .read_exact(&mut header)
            .await
            .expect("the server sends a frame");
        header
    }

    /// Reads one frame: its type, channel, and body.
    async fn frame(&mut self) -> (u8, u16, Vec<u8>) {
        let mut head = [0; 8];
        self.stream
            .read_exact(&mut head)
            .await
            .expect("the server sends a frame");
        let size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        assert_eq!(head[4], 2, "Azure Double writes no extended header");
        let mut body = vec![0; size - 8];
        self.stream
            .read_exact(&mut body)
            .await
            .expect("the server sends a frame");
        (head[5], u16::from_be_bytes([head[6], head[7]]), body)
    }

    async fn send_frame(&mut self, kind: u8, channel: u16, body: &[u8]) {
        let mut frame = u32::try_from(body.len() + 8)
            .expect("the frame fits a 32-bit size")
            .to_be_bytes()
            .to_vec();
        frame.extend_from_slice(&[2, kind]);
        frame.extend_from_slice(&channel.to_be_bytes());
        frame.extend_from_slice(body);
        self.write(&frame).await;
    }

    async fn send(&mut self, channel: u16, performative: Performative, payload: &[u8]) {
        let mut body = serde_amqp::to_vec(&performative).expect("the value encodes");
        body.extend_from_slice(payload);
        self.send_frame(0, channel, &body).await;
    }

    /// Reads the next performative that isn't an empty frame, with its channel and payload.
    async fn receive(&mut self) -> (u16, Performative, Vec<u8>) {
        loop {
            let (kind, channel, body) = self.frame().await;
            assert_eq!(kind, 0);
            if body.is_empty() {
                continue;
            }
            let performative: Performative =
                serde_amqp::from_slice(&body).expect("the server\'s frame decodes");
            let (fields, length) = list(&body[3..]);
            assert_eq!(fields, all_fields(&performative), "{performative:?}");
            let length = 3 + length;
            return (channel, performative, body[length..].to_vec());
        }
    }

    async fn sasl(&mut self, mechanism: &str) -> SaslOutcome {
        self.write(&SASL).await;
        assert_eq!(self.header().await, SASL);
        let (kind, _, body) = self.frame().await;
        assert_eq!(kind, 1);
        let mechanisms: SaslMechanisms =
            serde_amqp::from_slice(&body).expect("the server\'s frame decodes");
        assert_eq!(
            mechanisms.sasl_server_mechanisms.0,
            [Symbol::from("MSSBCBS"), Symbol::from("ANONYMOUS")]
        );
        let init = SaslInit {
            mechanism: Symbol::from(mechanism),
            initial_response: None,
            hostname: None,
        };
        self.send_frame(1, 0, &serde_amqp::to_vec(&init).expect("the value encodes"))
            .await;
        let (kind, _, body) = self.frame().await;
        assert_eq!(kind, 1);
        serde_amqp::from_slice(&body).expect("the server\'s frame decodes")
    }

    /// Signs in to the connection and sends an open that names `hostname`.
    async fn send_open(&mut self, hostname: &str, max_frame_size: u32, idle_time_out: Option<u32>) {
        assert_eq!(self.sasl("MSSBCBS").await.code, SaslCode::Ok);
        self.write(&AMQP).await;
        assert_eq!(self.header().await, AMQP);
        let open = Open {
            container_id: "client".to_owned(),
            hostname: Some(hostname.to_owned()),
            max_frame_size: MaxFrameSize(max_frame_size),
            channel_max: ChannelMax::default(),
            idle_time_out,
            outgoing_locales: None,
            incoming_locales: None,
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        self.send(0, Performative::Open(open), &[]).await;
        let (_, performative, _) = self.receive().await;
        assert!(matches!(performative, Performative::Open(open) if open.container_id == "double"));
    }

    async fn open(&mut self, max_frame_size: u32, idle_time_out: Option<u32>) {
        self.send_open("ns.servicebus.example", max_frame_size, idle_time_out)
            .await;
        self.begin().await;
    }

    /// Begins a session on channel 0.
    async fn begin(&mut self) {
        self.send(0, begin(), &[]).await;
        let (channel, performative, _) = self.receive().await;
        assert_eq!(channel, 0);
        let Performative::Begin(begin) = performative else {
            panic!("expected a begin, not {performative:?}");
        };
        assert_eq!(begin.remote_channel, Some(0));
        // The encoder writes the default as null, which the Python clients can't compare.
        assert_ne!(begin.handle_max, Handle::default());
    }

    async fn attach(&mut self, handle: u32, role: Role, address: &str) -> Attach {
        let source = Source {
            address: Some(address.to_owned()),
            ..Source::default()
        };
        self.attach_source(handle, role, address, source).await
    }

    async fn attach_source(
        &mut self,
        handle: u32,
        role: Role,
        address: &str,
        source: Source,
    ) -> Attach {
        self.attach_limited(handle, role, address, source, None)
            .await
    }

    /// Attaches a link whose attach states `max_message_size`.
    async fn attach_limited(
        &mut self,
        handle: u32,
        role: Role,
        address: &str,
        source: Source,
        max_message_size: Option<u64>,
    ) -> Attach {
        let mut limited = attach(handle, role, address, source);
        limited.max_message_size = max_message_size;
        self.send_attach(limited).await
    }

    async fn send_attach(&mut self, attach: Attach) -> Attach {
        self.send(0, Performative::Attach(attach), &[]).await;
        let (_, Performative::Attach(reply), _) = self.receive().await else {
            panic!("the reply to an attach is an attach");
        };
        reply
    }

    /// Attaches a link from `node` with the target address `reply_to`, and gives the server's role.
    /// The client asks for unsettled transfers, and the server answers that it settles each one.
    async fn attach_replies(&mut self, handle: u32, node: &str, reply_to: &str) -> Role {
        let source = Source {
            address: Some(node.to_owned()),
            ..Source::default()
        };
        let attach = self
            .attach_source(handle, Role::Receiver, reply_to, source)
            .await;
        assert_eq!(attach.snd_settle_mode, SenderSettleMode::Settled);
        attach.role
    }

    async fn credit(&mut self, handle: u32, credit: u32, drain: bool) {
        self.flow(Flow {
            drain,
            ..flow(handle, credit)
        })
        .await;
    }

    async fn flow(&mut self, flow: Flow) {
        self.send(0, Performative::Flow(flow), &[]).await;
    }

    /// Attaches a link that sends to `/q`, and takes the credit for it.
    async fn attach_sender(&mut self, handle: u32) {
        self.attach(handle, Role::Sender, "/q").await;
        assert!(matches!(self.receive().await.1, Performative::Flow(_)));
    }

    /// Sends `count` messages on the link with `handle`, and takes their outcomes.
    async fn store(&mut self, handle: u32, count: u32) {
        for id in 0..count {
            self.transfer(handle, id, &data(1), false).await;
            assert!(matches!(
                self.receive().await.1,
                Performative::Disposition(_)
            ));
        }
    }

    /// Reads a transfer, and gives its delivery ID and whether more of the delivery follows.
    async fn delivery(&mut self) -> (Option<u32>, bool) {
        let (_, Performative::Transfer(transfer), _) = self.receive().await else {
            panic!("a transfer")
        };
        (transfer.delivery_id, transfer.more)
    }

    /// Checks that the server has nothing to send, by asking for a session flow and getting only
    /// that.
    async fn expect_nothing(&mut self, next_incoming_id: u32, incoming_window: u32) {
        self.flow(Flow {
            next_incoming_id: Some(next_incoming_id),
            incoming_window,
            handle: None,
            delivery_count: None,
            link_credit: None,
            echo: true,
            ..flow(0, 0)
        })
        .await;
        assert!(
            matches!(self.receive().await.1, Performative::Flow(flow) if flow.handle.is_none())
        );
    }

    async fn settle(&mut self, first: u32, last: u32, settled: bool, state: Option<DeliveryState>) {
        let disposition = Disposition {
            role: Role::Receiver,
            first,
            last: Some(last),
            settled,
            state,
            batchable: false,
        };
        self.send(0, Performative::Disposition(disposition), &[])
            .await;
    }

    async fn detach(&mut self, handle: u32) {
        let detach = Detach {
            handle: Handle(handle),
            closed: true,
            error: None,
        };
        self.send(0, Performative::Detach(detach), &[]).await;
    }

    /// Checks that the server detaches the link with `handle` because of `condition`.
    async fn expect_detach(&mut self, handle: u32, condition: impl Into<ErrorCondition>) {
        let (_, Performative::Detach(detach), _) = self.receive().await else {
            panic!("a detach")
        };
        assert_eq!((detach.handle, detach.closed), (Handle(handle), true));
        assert_eq!(detach.error.expect("an error").condition, condition.into());
    }

    /// Checks that the server closes the connection with `condition`.
    async fn expect_close(&mut self, condition: impl Into<ErrorCondition>) {
        let (_, Performative::Close(close), _) = self.receive().await else {
            panic!("a close")
        };
        let error = close.error.expect("an error");
        assert_eq!(error.condition, condition.into());
        // The Python clients read the information of this error without checking that it's there.
        assert!(error.info.is_some());
    }

    async fn transfer(&mut self, handle: u32, delivery_id: u32, payload: &[u8], more: bool) {
        let transfer = Transfer {
            handle: Handle(handle),
            delivery_id: Some(delivery_id),
            delivery_tag: Some(Binary::from(vec![1])),
            message_format: Some(0),
            settled: Some(false),
            more,
            rcv_settle_mode: None,
            state: None,
            resume: false,
            aborted: false,
            batchable: false,
        };
        self.send(0, Performative::Transfer(transfer), payload)
            .await;
    }
}

/// The number of items in the list that `bytes` start with, and its encoded length.
fn list(bytes: &[u8]) -> (usize, usize) {
    match bytes[0] {
        0x45 => (0, 1),
        0xc0 => (usize::from(bytes[2]), 2 + usize::from(bytes[1])),
        0xd0 => {
            let number =
                |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
            (number(5) as usize, 5 + number(1) as usize)
        }
        code => panic!("{code:#x} isn't a list"),
    }
}

/// How many fields the specification lists for `performative`. The Python clients read
/// fields by position, so the server sends each of them, null or not.
fn all_fields(performative: &Performative) -> usize {
    match performative {
        Performative::Open(_) => 10,
        Performative::Begin(_) => 8,
        Performative::Attach(_) => 14,
        Performative::Flow(_) | Performative::Transfer(_) => 11,
        Performative::Disposition(_) => 6,
        Performative::Detach(_) => 3,
        Performative::End(_) | Performative::Close(_) => 1,
    }
}

fn begin() -> Performative {
    Performative::Begin(Begin {
        remote_channel: None,
        next_outgoing_id: 1,
        incoming_window: u32::MAX,
        outgoing_window: u32::MAX,
        handle_max: Handle::default(),
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    })
}

/// The attach of a link to or from `source` whose target is `address`.
fn attach(handle: u32, role: Role, address: &str, source: Source) -> Attach {
    let target = Target {
        address: Some(address.to_owned()),
        ..Target::default()
    };
    let initial_delivery_count = (role == Role::Sender).then_some(0);
    Attach {
        name: format!("link-{handle}"),
        handle: Handle(handle),
        role,
        snd_settle_mode: SenderSettleMode::Unsettled,
        rcv_settle_mode: ReceiverSettleMode::First,
        source: Some(Box::new(source)),
        target: Some(Box::new(TargetArchetype::Target(target))),
        unsettled: None,
        incomplete_unsettled: false,
        initial_delivery_count,
        max_message_size: None,
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    }
}

fn flow(handle: u32, credit: u32) -> Flow {
    Flow {
        next_incoming_id: Some(0),
        incoming_window: u32::MAX,
        next_outgoing_id: 1,
        outgoing_window: u32::MAX,
        handle: Some(Handle(handle)),
        delivery_count: Some(0),
        link_credit: Some(credit),
        available: None,
        drain: false,
        echo: false,
        properties: None,
    }
}

/// A message whose body is `size` bytes.
fn data(size: usize) -> Vec<u8> {
    serde_amqp::to_vec(&Data(Binary::from(vec![b'w'; size]))).expect("the value encodes")
}

fn run(test: impl AsyncFnOnce(Client, mpsc::Receiver<String>)) {
    run_with(settings(), test);
}

fn run_with(settings: Settings, test: impl AsyncFnOnce(Client, mpsc::Receiver<String>)) {
    run_queue(settings, mpsc::channel().1, test);
}

fn run_queue(
    settings: Settings,
    later: mpsc::Receiver<Vec<u8>>,
    test: impl AsyncFnOnce(Client, mpsc::Receiver<String>),
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the runtime starts");
    runtime.block_on(async {
        let (client, server) = tokio::io::duplex(1 << 20);
        let (events, received) = mpsc::channel();
        let queue = Queue {
            events,
            stored: Vec::new(),
            later,
        };
        let serving = tokio::spawn(serve(server, queue, settings));
        tokio::time::timeout(
            Duration::from_secs(10),
            test(Client { stream: client }, received),
        )
        .await
        .expect("the server answers");
        tokio::time::timeout(Duration::from_secs(5), serving)
            .await
            .expect("the server finishes")
            .expect("the server task completes");
    });
}

fn message_payload() -> Vec<u8> {
    let properties = Properties {
        message_id: Some(MessageId::String("m-1".to_owned())),
        ..Properties::default()
    };
    let mut application = OrderedMap::new();
    application.insert("color".to_owned(), SimpleValue::String("blue".to_owned()));
    let mut payload = serde_amqp::to_vec(&properties).expect("the value encodes");
    payload.extend(
        serde_amqp::to_vec(&ApplicationProperties(application)).expect("the value encodes"),
    );
    payload.extend(
        serde_amqp::to_vec(&Data(Binary::from(vec![b'w'; 1500]))).expect("the value encodes"),
    );
    payload
}

fn put_token_payload(token: &str) -> Vec<u8> {
    cbs_payload("put-token", Some("jwt"), token)
}

fn cbs_payload(operation: &str, token_type: Option<&str>, token: &str) -> Vec<u8> {
    let properties = Properties {
        message_id: Some(MessageId::Ulong(9)),
        reply_to: Some("cbs-reply".to_owned()),
        ..Properties::default()
    };
    let mut application = OrderedMap::new();
    for (name, value) in [
        ("operation", Some(operation)),
        ("type", token_type),
        ("name", Some("sb://ns.servicebus.example/q")),
    ] {
        let Some(value) = value else { continue };
        application.insert(name.to_owned(), SimpleValue::String(value.to_owned()));
    }
    let mut payload = serde_amqp::to_vec(&properties).expect("the value encodes");
    payload.extend(
        serde_amqp::to_vec(&ApplicationProperties(application)).expect("the value encodes"),
    );
    payload.extend(serde_amqp::to_vec(&AmqpValue(token.to_owned())).expect("the value encodes"));
    payload
}

async fn close(client: &mut Client) {
    client
        .send(0, Performative::End(End { error: None }), &[])
        .await;
    assert!(matches!(client.receive().await.1, Performative::End(_)));
    client
        .send(0, Performative::Close(Close { error: None }), &[])
        .await;
    assert!(matches!(
        client.receive().await.1,
        Performative::Close(Close { error: None })
    ));
}

/// Attaches the $cbs request and reply links, and checks that a put-token gets its answer on the
/// reply link.
async fn sign_in(client: &mut Client, events: &mpsc::Receiver<String>) {
    let requests = client.attach(0, Role::Sender, "$cbs").await;
    assert_eq!(requests.role, Role::Receiver);
    assert!(
        matches!(client.receive().await.1, Performative::Flow(flow) if flow.link_credit == Some(100))
    );
    assert_eq!(
        client.attach_replies(1, "$cbs", "cbs-reply").await,
        Role::Sender
    );
    client.credit(1, 1, false).await;
    client
        .transfer(0, 0, &put_token_payload("good"), false)
        .await;
    let (_, Performative::Disposition(accepted), _) = client.receive().await else {
        panic!("a disposition")
    };
    assert_eq!(accepted.state, Some(DeliveryState::Accepted(Accepted {})));
    assert_eq!(
        events.recv().expect("the queue sees the put-token"),
        "put-token sb://ns.servicebus.example/q jwt good"
    );
    let (_, Performative::Transfer(reply), payload) = client.receive().await else {
        panic!("a reply")
    };
    assert_eq!(reply.handle, Handle(1));
    let reply = Message::decode(&payload).expect("the reply decodes");
    assert_eq!(
        reply
            .properties
            .expect("the reply has properties")
            .correlation_id,
        Some(MessageId::Ulong(9))
    );
    let status = reply
        .application_properties
        .expect("the reply has a status");
    assert_eq!(status.0.get("status-code"), Some(&SimpleValue::Int(200)));
}

#[test]
fn a_client_signs_in_sends_receives_and_settles() {
    run(async |mut client, events| {
        client.open(512, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");

        sign_in(&mut client, &events).await;

        // A message in more than one frame, which the queue keeps.
        assert_eq!(
            client.attach(2, Role::Sender, "/q").await.role,
            Role::Receiver
        );
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        let payload = message_payload();
        let (first, second) = payload.split_at(800);
        client.transfer(2, 1, first, true).await;
        client.transfer(2, 1, second, false).await;
        let (_, Performative::Disposition(stored), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!((stored.first, stored.settled), (1, true));

        // The message back, split for the client's 512-byte frames, with a 16-byte tag and a
        // header whose delivery count is present though it's 0.
        client.attach(3, Role::Receiver, "/q").await;
        client.credit(3, 1, false).await;
        let mut received = Vec::new();
        loop {
            let (_, Performative::Transfer(transfer), payload) = client.receive().await else {
                panic!("a transfer")
            };
            assert_eq!(transfer.delivery_tag.as_deref(), Some(&LOCK_TOKEN.to_vec()));
            assert_eq!(transfer.settled, Some(false));
            received.extend(payload);
            if !transfer.more {
                break;
            }
        }
        assert_eq!(
            &received[..16],
            [
                0x00, 0x53, 0x70, 0xc0, 11, 5, 0x42, 0x50, 4, 0x40, 0x42, 0x70, 0, 0, 0, 0
            ]
        );
        let message = Message::decode(&received).unwrap();
        assert_eq!(message.bare(), payload);
        assert!(message.annotations.is_some());

        // The client proposes accepted, and the service decides.
        let disposition = Disposition {
            role: Role::Receiver,
            first: 1,
            last: None,
            settled: false,
            state: Some(DeliveryState::Accepted(Accepted {})),
            batchable: false,
        };
        client
            .send(0, Performative::Disposition(disposition), &[])
            .await;
        let (_, Performative::Disposition(decided), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!(events.recv().unwrap(), "settle 16 true");
        assert_eq!(
            (decided.role, decided.first, decided.settled),
            (Role::Sender, 1, true)
        );
        let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = decided.state else {
            panic!("rejected")
        };
        assert_eq!(error.condition, lock_lost());
        // The Python clients read the information of a rejection without checking that it's there.
        assert!(error.info.is_some());

        // Detaching a link tells the service, and so does ending the session for the rest.
        client.detach(3).await;
        assert!(matches!(client.receive().await.1, Performative::Detach(detach) if detach.closed));
        assert_eq!(events.recv().unwrap(), "detach /q");
        close(&mut client).await;
        assert_eq!(events.recv().unwrap(), "detach /q");
    });
}

#[test]
fn an_attach_reply_leaves_out_the_max_message_size_without_one() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        let reply = client.attach(0, Role::Sender, "/q").await;
        assert_eq!(reply.max_message_size, None);
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        close(&mut client).await;
    });
}

#[test]
fn an_attach_reply_states_the_max_message_size_the_settings_give() {
    run_with(
        settings().with_max_message_size(262_144),
        async |mut client, _events| {
            client.open(65536, None).await;
            let sending = client.attach(0, Role::Sender, "/q").await;
            assert_eq!(sending.max_message_size, Some(262_144));
            assert!(matches!(client.receive().await.1, Performative::Flow(_)));
            let receiving = client.attach(1, Role::Receiver, "/q").await;
            assert_eq!(receiving.max_message_size, Some(262_144));
            close(&mut client).await;
        },
    );
}

#[test]
fn a_refused_attach_is_answered_and_detached_with_the_error() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        let reply = client.attach(0, Role::Receiver, "/missing").await;
        assert_eq!(reply.source, None);
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert!(detach.closed);
        assert_eq!(
            detach.error.unwrap().description.as_deref(),
            Some("The queue doesn't exist.")
        );
        close(&mut client).await;
    });
}

#[test]
fn a_service_sees_the_filters_of_a_receiving_link() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        let mut filters = OrderedMap::new();
        filters.insert(Symbol::from("com.microsoft:session-filter"), Value::Null);
        let source = Source {
            address: Some("/q".to_owned()),
            filter: Some(filters),
            ..Source::default()
        };
        let reply = client.attach_source(0, Role::Receiver, "/q", source).await;
        assert_eq!(reply.source, None);
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        let error = detach.error.unwrap();
        assert_eq!(error.condition, AmqpError::NotImplemented.into());
        assert_eq!(
            error.description.as_deref(),
            Some("Filters: com.microsoft:session-filter.")
        );

        // An empty set, which a client can send with an ordinary receiver, has no filters.
        let source = Source {
            address: Some("/q".to_owned()),
            filter: Some(OrderedMap::new()),
            ..Source::default()
        };
        let reply = client.attach_source(1, Role::Receiver, "/q", source).await;
        assert!(reply.source.is_some());
        close(&mut client).await;
    });
}

#[test]
fn a_service_sees_what_a_receiving_and_a_sending_attach_carry() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        let selector = Value::from(Described {
            descriptor: Descriptor::Name(Symbol::from("apache.org:selector-filter:string")),
            value: Value::String("amqp.annotation.x-opt-offset > '-1'".to_owned()),
        });
        let mut filters = OrderedMap::new();
        filters.insert(
            Symbol::from("apache.org:selector-filter:string"),
            selector.clone(),
        );
        let source = Source {
            address: Some("/describe".to_owned()),
            filter: Some(filters),
            ..Source::default()
        };
        let mut properties = OrderedMap::new();
        properties.insert(Symbol::from("com.microsoft:epoch"), Value::Long(7));
        let receiving = Attach {
            properties: Some(properties),
            ..attach(0, Role::Receiver, "/describe", source)
        };
        let reply = client.send_attach(receiving).await;
        assert_eq!(reply.properties, None);
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        let none = Vec::<String>::new();
        let names = vec!["apache.org:selector-filter:string"];
        let properties = vec![("com.microsoft:epoch", Value::Long(7))];
        assert_eq!(
            detach.error.unwrap().description,
            Some(format!(
                "{names:?} {:?} {properties:?} {none:?}",
                vec![selector]
            ))
        );

        // A sending link has no filters, whatever its source is.
        let source = Source {
            address: Some("client-node".to_owned()),
            ..Source::default()
        };
        let capability = "com.microsoft:idempotent-producer";
        let sending = Attach {
            desired_capabilities: Some(Array(vec![Symbol::from(capability)])),
            ..attach(1, Role::Sender, "/describe", source)
        };
        let reply = client.send_attach(sending).await;
        assert_eq!(reply.offered_capabilities, None);
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert_eq!(
            detach.error.unwrap().description,
            Some(format!("{none:?} {none:?} {none:?} {:?}", vec![capability]))
        );
        close(&mut client).await;
    });
}

#[test]
fn a_link_that_the_service_ends_is_detached_with_its_error() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        client.attach(0, Role::Receiver, "/ends").await;
        client.credit(0, 1, false).await;
        client.attach_sender(1).await;
        client.transfer(1, 0, &message_payload(), false).await;
        assert!(matches!(
            client.receive().await.1,
            Performative::Disposition(_)
        ));

        // The link gets the error and not the message that it has credit for.
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert_eq!((detach.handle, detach.closed), (Handle(0), true));
        let error = detach.error.unwrap();
        assert_eq!(error.condition, LinkError::DetachForced.into());
        assert_eq!(
            error.description.as_deref(),
            Some("The link's time is over.")
        );
        assert_eq!(events.recv().unwrap(), "detach /ends");

        // The other link stays open.
        client.transfer(1, 1, &message_payload(), false).await;
        assert!(matches!(
            client.receive().await.1,
            Performative::Disposition(_)
        ));
        close(&mut client).await;
    });
}

#[test]
fn a_link_to_a_management_node_ends_with_its_error() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        client.attach(0, Role::Sender, "/ends/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach(1, Role::Receiver, "/ends/$management").await;
        client.attach_sender(2).await;
        client.transfer(2, 0, &message_payload(), false).await;
        assert!(matches!(
            client.receive().await.1,
            Performative::Disposition(_)
        ));
        for handle in [0, 1] {
            let (_, Performative::Detach(detach), _) = client.receive().await else {
                panic!("a detach")
            };
            assert_eq!((detach.handle, detach.closed), (Handle(handle), true));
            let error = detach.error.unwrap();
            assert_eq!(error.condition, LinkError::DetachForced.into());
            assert_eq!(events.recv().unwrap(), "detach /ends/$management");
        }
        close(&mut client).await;
    });
}

#[test]
fn a_drained_link_without_messages_uses_up_its_credit() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.credit(0, 5, true).await;
        let (_, Performative::Flow(flow), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (flow.delivery_count, flow.link_credit, flow.drain),
            (Some(5), Some(0), true)
        );
        close(&mut client).await;
    });
}

#[test]
fn an_idle_time_out_gets_empty_frames() {
    run(async |mut client, _events| {
        client.open(65536, Some(100)).await;
        assert_eq!(client.frame().await, (0, 0, Vec::new()));
        close(&mut client).await;
    });
}

#[test]
fn a_mechanism_that_is_not_offered_fails_authentication() {
    run(async |mut client, _events| {
        assert_eq!(client.sasl("PLAIN").await.code, SaslCode::Auth);
    });
}

#[test]
fn a_connection_without_sasl_gets_the_sasl_header_and_ends() {
    run(async |mut client, _events| {
        client.write(&AMQP).await;
        assert_eq!(client.header().await, SASL);
        let mut rest = Vec::new();
        client.stream.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest, []);
    });
}

fn settings() -> Settings {
    Settings::new("double", &["MSSBCBS", "ANONYMOUS"])
}

const ACCEPTED: Option<DeliveryState> = Some(DeliveryState::Accepted(Accepted {}));

#[test]
fn a_connection_that_the_service_refuses_closes_with_its_error() {
    run(async |mut client, _events| {
        client.send_open(REFUSED, 65536, None).await;
        client.expect_close(AmqpError::NotFound).await;
    });
}

#[test]
fn a_second_open_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        let open = Open {
            container_id: "client".to_owned(),
            hostname: None,
            max_frame_size: MaxFrameSize(65536),
            channel_max: ChannelMax::default(),
            idle_time_out: None,
            outgoing_locales: None,
            incoming_locales: None,
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        client.send(0, Performative::Open(open), &[]).await;
        client.expect_close(AmqpError::IllegalState).await;
    });
}

#[test]
fn a_frame_of_nested_descriptors_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.send_frame(0, 0, &vec![0x00; 60_000]).await;
        client.expect_close(AmqpError::DecodeError).await;
    });
}

#[test]
fn a_message_with_a_key_without_a_value_is_rejected() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        // Message annotations whose map holds one item.
        let mut payload = vec![0x00, 0x53, 0x72, 0xc1, 2, 1, 0x40];
        payload.extend(data(1));
        client.transfer(0, 0, &payload, false).await;
        let (_, Performative::Disposition(refused), _) = client.receive().await else {
            panic!("a disposition")
        };
        let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state else {
            panic!("rejected")
        };
        assert_eq!(error.condition, AmqpError::DecodeError.into());
        // The Python clients read the information of a rejection without checking that it's there.
        assert!(error.info.is_some());
        close(&mut client).await;
    });
}

#[test]
fn a_message_whose_body_section_has_another_type_is_rejected_and_not_stored() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        // A data section with a string, and a sequence section with binary.
        for (id, payload) in [
            (0, [0x00, 0x53, 0x75, 0xa1, 1, b'x']),
            (1, [0x00, 0x53, 0x76, 0xa0, 1, b'x']),
        ] {
            client.transfer(0, id, &payload, false).await;
            let (_, Performative::Disposition(refused), _) = client.receive().await else {
                panic!("a disposition")
            };
            let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state
            else {
                panic!("rejected")
            };
            assert_eq!(error.condition, AmqpError::DecodeError.into());
        }
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 5, false).await;
        client.expect_nothing(0, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_flow_on_a_handle_without_a_link_ends_the_session() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.credit(7, 1, false).await;
        let (_, Performative::End(end), _) = client.receive().await else {
            panic!("an end")
        };
        assert_eq!(
            end.error.unwrap().condition,
            SessionError::UnattachedHandle.into()
        );
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        assert_eq!(events.recv().unwrap(), "detach /q");

        // The client sent this before it could see the end, so it changes nothing.
        client.credit(0, 1, false).await;
        // The client's end gets no second answer and frees the channel.
        client
            .send(0, Performative::End(End { error: None }), &[])
            .await;
        client.begin().await;
        client.attach_sender(0).await;
        close(&mut client).await;
    });
}

#[test]
fn a_begin_on_a_channel_whose_end_waits_for_an_answer_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.credit(7, 1, false).await;
        assert!(matches!(client.receive().await.1, Performative::End(_)));
        client.send(0, begin(), &[]).await;
        client.expect_close(AmqpError::IllegalState).await;
    });
}

#[test]
fn a_flow_on_a_link_that_the_service_refused_is_ignored_until_the_client_detaches() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/missing").await;
        client.expect_detach(0, AmqpError::NotFound).await;
        // A client gives credit before it can see the detach.
        client.credit(0, 1, false).await;
        client.expect_nothing(0, u32::MAX).await;

        client.detach(0).await;
        client.credit(0, 1, false).await;
        let (_, Performative::End(end), _) = client.receive().await else {
            panic!("an end")
        };
        assert_eq!(
            end.error.unwrap().condition,
            SessionError::UnattachedHandle.into()
        );
        client
            .send(0, Performative::Close(Close { error: None }), &[])
            .await;
        assert!(matches!(client.receive().await.1, Performative::Close(_)));
    });
}

#[test]
fn a_message_over_the_receivers_max_message_size_is_sent() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        for (id, size) in [(0, 10), (1, 5000), (2, 20)] {
            client.transfer(0, id, &data(size), false).await;
            let performative = client.receive().await.1;
            assert!(matches!(performative, Performative::Disposition(_)));
        }

        // Azure sends the large message too, and keeps the link.
        let source = Source {
            address: Some("/q".to_owned()),
            ..Source::default()
        };
        client
            .attach_limited(1, Role::Receiver, "/q", source, Some(1000))
            .await;
        client.credit(1, 5, false).await;
        for (id, size) in [(0, 10), (1, 5000), (2, 20)] {
            let (_, Performative::Transfer(transfer), payload) = client.receive().await else {
                panic!("a transfer")
            };
            assert_eq!(transfer.delivery_id, Some(id));
            assert_eq!(Message::decode(&payload).unwrap().bare(), data(size));
        }
        close(&mut client).await;
    });
}

#[test]
fn a_transfer_or_detach_on_a_handle_without_a_link_ends_only_its_session() {
    for detach in [false, true] {
        run(async |mut client, _events| {
            client.open(65536, None).await;
            if detach {
                client.detach(7).await;
            } else {
                client.transfer(7, 0, &data(1), false).await;
            }
            let (_, Performative::End(end), _) = client.receive().await else {
                panic!("an end")
            };
            assert_eq!(
                end.error.unwrap().condition,
                SessionError::UnattachedHandle.into()
            );
            client
                .send(0, Performative::End(End { error: None }), &[])
                .await;
            client.begin().await;
            client.attach_sender(0).await;
            client.transfer(0, 0, &data(1), false).await;
            assert!(matches!(
                client.receive().await.1,
                Performative::Disposition(_)
            ));
            close(&mut client).await;
        });
    }
}

#[test]
fn a_transfer_on_a_link_that_sends_to_the_client_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.transfer(0, 0, &data(1), false).await;
        client.expect_close(AmqpError::IllegalState).await;
    });
}

#[test]
fn an_attach_on_a_handle_in_use_closes_the_connection() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        let attach = Attach {
            name: "another".to_owned(),
            handle: Handle(0),
            role: Role::Receiver,
            snd_settle_mode: SenderSettleMode::Unsettled,
            rcv_settle_mode: ReceiverSettleMode::First,
            source: None,
            target: None,
            unsettled: None,
            incomplete_unsettled: false,
            initial_delivery_count: None,
            max_message_size: None,
            offered_capabilities: None,
            desired_capabilities: None,
            properties: None,
        };
        client.send(0, Performative::Attach(attach), &[]).await;
        client.expect_close(SessionError::HandleInUse).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        assert_eq!(events.recv().unwrap(), "detach /q");
    });
}

#[test]
fn a_message_over_the_max_message_size_detaches_its_link() {
    // The encoding of a body of `size` bytes, up to 255, takes 5 bytes more.
    let settings = settings().with_max_message_size(205);
    run_with(settings, async |mut client, events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        let largest = data(200);
        client.transfer(0, 0, &largest[..100], true).await;
        client.transfer(0, 0, &largest[100..], false).await;
        let (_, Performative::Disposition(stored), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!(stored.state, ACCEPTED);

        let larger = data(201);
        client.transfer(0, 1, &larger[..100], true).await;
        client.transfer(0, 1, &larger[100..], true).await;
        // The client sent this one before it could see the detach.
        client.transfer(0, 1, &larger, false).await;
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert!(detach.closed);
        assert_eq!(
            detach.error.unwrap().condition,
            LinkError::MessageSizeExceeded.into()
        );
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        assert_eq!(events.recv().unwrap(), "detach /q");

        // The client's detach gets no second answer and frees the handle.
        client.detach(0).await;
        client.attach_sender(0).await;
        close(&mut client).await;
    });
}

#[test]
fn a_link_with_its_own_max_message_size_detaches_over_it() {
    let settings = settings().with_max_message_size(1000);
    run_with(settings, async |mut client, _events| {
        client.open(65536, None).await;
        for (handle, address, limit) in [(0, "/q", 1000), (1, "/small", 205)] {
            let reply = client.attach(handle, Role::Sender, address).await;
            assert_eq!(reply.max_message_size, Some(limit), "{address}");
            assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        }
        for (handle, delivery, size) in [(0, 0, 201), (1, 1, 200)] {
            client.transfer(handle, delivery, &data(size), false).await;
            let (_, Performative::Disposition(stored), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!(stored.state, ACCEPTED);
        }
        client.transfer(1, 2, &data(201), false).await;
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert_eq!(
            (detach.handle, detach.error.unwrap().condition),
            (Handle(1), LinkError::MessageSizeExceeded.into())
        );
        close(&mut client).await;
    });
}

#[test]
fn a_max_message_size_of_zero_is_no_limit() {
    run_with(
        settings().with_max_message_size(0),
        async |mut client, _events| {
            client.open(65536, None).await;
            client.attach_sender(0).await;
            client.store(0, 1).await;
            close(&mut client).await;
        },
    );
}

/// The transfer that ends the delivery `id` on handle 0 without its message.
fn aborted(id: u32) -> Transfer {
    Transfer {
        handle: Handle(0),
        delivery_id: Some(id),
        delivery_tag: None,
        message_format: None,
        settled: None,
        more: false,
        rcv_settle_mode: None,
        state: None,
        resume: false,
        aborted: true,
        batchable: false,
    }
}

#[test]
fn an_aborted_transfer_is_forgotten() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.transfer(0, 0, &data(9)[..5], true).await;
        client
            .send(0, Performative::Transfer(aborted(0)), &[])
            .await;
        client.transfer(0, 1, &data(1), false).await;
        let (_, Performative::Disposition(stored), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!((stored.first, stored.state), (1, ACCEPTED));
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 5, false).await;
        assert_eq!(client.delivery().await, (Some(0), false));
        client.expect_nothing(1, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_service_sees_the_message_format_of_the_first_transfer() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        let first = Transfer {
            delivery_tag: Some(Binary::from(vec![1])),
            message_format: Some(0x8001_3700),
            more: true,
            aborted: false,
            ..aborted(0)
        };
        let last = Transfer {
            aborted: false,
            ..aborted(0)
        };
        let payload = data(9);
        client
            .send(0, Performative::Transfer(first), &payload[..5])
            .await;
        client
            .send(0, Performative::Transfer(last), &payload[5..])
            .await;
        let (_, Performative::Disposition(refused), _) = client.receive().await else {
            panic!("a disposition")
        };
        let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state else {
            panic!("a rejection")
        };
        assert_eq!(error.description.as_deref(), Some("Format 0x80013700."));
        client.transfer(0, 1, &data(1), false).await;
        let (_, Performative::Disposition(stored), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!((stored.first, stored.state), (1, ACCEPTED));
        close(&mut client).await;
    });
}

#[test]
fn aborted_transfers_get_more_credit_too() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        for id in 0..50 {
            client
                .send(0, Performative::Transfer(aborted(id)), &[])
                .await;
        }
        let (_, Performative::Flow(renewed), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (renewed.delivery_count, renewed.link_credit),
            (Some(50), Some(100))
        );
        close(&mut client).await;
    });
}

#[test]
fn a_client_that_sends_gets_more_credit_before_it_runs_out() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 50).await;
        let (_, Performative::Flow(renewed), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (renewed.delivery_count, renewed.link_credit),
            (Some(50), Some(100))
        );
        close(&mut client).await;
    });
}

#[test]
fn credit_counts_from_what_the_client_has_seen() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 4).await;
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 2, false).await;
        assert_eq!(client.delivery().await, (Some(0), false));
        assert_eq!(client.delivery().await, (Some(1), false));
        // The client sent these before it saw a delivery. The first allows none that aren't on
        // their way, and the second allows one more.
        client.credit(1, 1, false).await;
        client.expect_nothing(2, u32::MAX).await;
        client.credit(1, 3, false).await;
        assert_eq!(client.delivery().await, (Some(2), false));
        client.expect_nothing(3, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_drain_without_credit_gets_its_answer() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.credit(0, 0, true).await;
        let (_, Performative::Flow(flow), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (flow.delivery_count, flow.link_credit, flow.drain),
            (Some(0), Some(0), true)
        );
        client.expect_nothing(0, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_session_window_limits_the_transfers() {
    run(async |mut client, _events| {
        client.open(512, None).await;
        client.attach_sender(0).await;
        client.transfer(0, 0, &data(200), false).await;
        client.transfer(0, 1, &data(1200)[..300], true).await;
        client.transfer(0, 1, &data(1200)[300..], false).await;
        for _ in 0..2 {
            assert!(matches!(
                client.receive().await.1,
                Performative::Disposition(_)
            ));
        }
        client.attach(1, Role::Receiver, "/q").await;

        // Credit for more than the two messages, and a window for two frames: the first message
        // and the start of the second.
        client
            .flow(Flow {
                incoming_window: 2,
                drain: true,
                ..flow(1, 5)
            })
            .await;
        assert_eq!(client.delivery().await, (Some(0), false));
        assert_eq!(client.delivery().await, (Some(1), true));
        client.expect_nothing(2, 0).await;

        // The rest of the second message, and then the answer to the drain.
        client.expect_nothing(2, 10).await;
        while client.delivery().await.1 {}
        let (_, Performative::Flow(drained), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (drained.delivery_count, drained.link_credit, drained.drain),
            (Some(5), Some(0), true)
        );
        close(&mut client).await;
    });
}

#[test]
fn a_large_credit_gets_all_its_messages_in_calls_for_at_most_100() {
    let (sender, later) = mpsc::channel();
    for _ in 0..250 {
        sender.send(data(1)).expect("the queue takes the message");
    }
    // Without a recheck interval, nothing but the last call's full answer asks for the rest.
    run_queue(settings(), later, async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.credit(0, 1000, true).await;
        for id in 0..250 {
            assert_eq!(client.delivery().await, (Some(id), false));
        }
        let (_, Performative::Flow(flow), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (flow.delivery_count, flow.link_credit, flow.drain),
            (Some(1000), Some(0), true)
        );
        close(&mut client).await;
    });
}

#[test]
fn a_drain_with_a_window_below_its_credit_gets_its_answer() {
    for stored in [0, 1] {
        run(async |mut client, _events| {
            client.open(65536, None).await;
            client.attach_sender(0).await;
            client.store(0, stored).await;
            client.attach(1, Role::Receiver, "/q").await;
            let drain = |incoming_window| Flow {
                incoming_window,
                drain: true,
                ..flow(1, 5)
            };
            // Without a window, the server doesn't ask the service, so it can't answer yet.
            client.flow(drain(0)).await;
            client.expect_nothing(0, 0).await;
            client.flow(drain(3)).await;
            for id in 0..stored {
                assert_eq!(client.delivery().await, (Some(id), false));
            }
            let (_, Performative::Flow(drained), _) = client.receive().await else {
                panic!("a flow")
            };
            assert_eq!(
                (drained.delivery_count, drained.link_credit, drained.drain),
                (Some(5), Some(0), true)
            );
            close(&mut client).await;
        });
    }
}

#[test]
fn a_flow_without_a_delivery_count_counts_from_the_first() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 2).await;
        client.attach(1, Role::Receiver, "/q").await;
        let first = || Flow {
            delivery_count: None,
            ..flow(1, 1)
        };
        client.flow(first()).await;
        assert_eq!(client.delivery().await, (Some(0), false));
        client.flow(first()).await;
        client.expect_nothing(1, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_disposition_settles_every_delivery_in_its_range() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 3).await;
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 3, false).await;
        for id in 0..3 {
            assert_eq!(client.delivery().await, (Some(id), false));
        }
        client.settle(0, 1, false, ACCEPTED).await;
        for id in 0..2 {
            let (_, Performative::Disposition(decided), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!((decided.first, decided.settled), (id, true));
        }
        assert_eq!(events.try_iter().count(), 3);

        // The client settles what the service already settled, which changes nothing.
        client.settle(0, 1, true, None).await;
        client.expect_nothing(3, u32::MAX).await;
        assert_eq!(events.try_iter().count(), 0);

        // Settling the third without an outcome isn't implemented.
        client.settle(2, 2, true, None).await;
        client.expect_close(AmqpError::NotImplemented).await;
    });
}

#[test]
fn a_disposition_range_can_pass_the_largest_id() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 3).await;
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 3, false).await;
        for id in 0..3 {
            assert_eq!(client.delivery().await, (Some(id), false));
        }
        client.settle(u32::MAX - 1, 1, false, ACCEPTED).await;
        for id in 0..2 {
            let (_, Performative::Disposition(decided), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!((decided.first, decided.settled), (id, true));
        }
        client.expect_nothing(3, u32::MAX).await;
        // The open and the two settlements.
        assert_eq!(events.try_iter().count(), 3);
        close(&mut client).await;
    });
}

#[test]
fn a_disposition_whose_last_is_before_its_first_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        // These IDs wrap around, so the range is in order, though it has no deliveries.
        client.settle(u32::MAX, 1, true, ACCEPTED).await;
        client.expect_nothing(0, u32::MAX).await;
        client.settle(5, 3, true, ACCEPTED).await;
        client.expect_close(AmqpError::InvalidField).await;
    });
}

#[test]
fn a_cbs_request_gets_the_status_of_its_failure() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        sign_in(&mut client, &events).await;
        client.credit(1, 5, false).await;
        for (id, payload, expected) in [
            (1, put_token_payload("bad"), 401),
            (2, cbs_payload("put-token", None, "good"), 400),
        ] {
            client.transfer(0, id, &payload, false).await;
            let (_, Performative::Disposition(accepted), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!(accepted.state, ACCEPTED);
            let (_, Performative::Transfer(_), payload) = client.receive().await else {
                panic!("a reply")
            };
            let reply = Message::decode(&payload).unwrap();
            let status = reply.application_properties.unwrap();
            assert_eq!(
                status.0.get("status-code"),
                Some(&SimpleValue::Int(expected))
            );
        }
        let payload = cbs_payload("delete-token", Some("jwt"), "good");
        client.transfer(0, 3, &payload, false).await;
        let (_, Performative::Disposition(refused), _) = client.receive().await else {
            panic!("a disposition")
        };
        let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state else {
            panic!("rejected")
        };
        assert_eq!(error.condition, AmqpError::NotImplemented.into());
        close(&mut client).await;
    });
}

#[test]
fn a_cbs_link_can_drain_the_largest_credit() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        sign_in(&mut client, &events).await;
        let (seen, whole) = (1, u32::MAX);
        client
            .flow(Flow {
                delivery_count: Some(seen),
                drain: true,
                ..flow(1, whole - seen)
            })
            .await;
        let (_, Performative::Flow(drained), _) = client.receive().await else {
            panic!("a flow")
        };
        assert_eq!(
            (drained.delivery_count, drained.link_credit),
            (Some(whole), Some(0))
        );
        client.expect_nothing(1, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_cbs_link_without_credit_detaches_when_too_many_replies_wait() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        sign_in(&mut client, &events).await;
        for id in 1..=1001 {
            client
                .transfer(0, id, &put_token_payload("good"), false)
                .await;
            loop {
                match client.receive().await.1 {
                    Performative::Disposition(_) => break,
                    Performative::Flow(_) => {}
                    other => panic!("{other:?}"),
                }
            }
        }
        let detach = loop {
            match client.receive().await.1 {
                Performative::Detach(detach) => break detach,
                Performative::Flow(_) => {}
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(detach.handle, Handle(1));
        assert_eq!(
            detach.error.unwrap().condition,
            AmqpError::ResourceLimitExceeded.into()
        );
        close(&mut client).await;
    });
}

/// Attaches a link that receives, and checks that a message stored after the server found none
/// arrives once `signal` ran.
fn receives_later(settings: Settings, signal: impl FnOnce()) {
    let (store, later) = mpsc::channel();
    run_queue(settings, later, async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Receiver, "/q").await;
        client.credit(0, 1, false).await;
        client.expect_nothing(0, u32::MAX).await;
        // The server waits for something to happen before the message is there.
        tokio::task::yield_now().await;
        store.send(data(1)).expect("the queue takes the message");
        signal();
        assert_eq!(client.delivery().await, (Some(0), false));
        close(&mut client).await;
    });
}

#[test]
fn a_change_signal_sends_what_the_service_has() {
    let (signal, changes) = tokio::sync::watch::channel(());
    receives_later(settings().with_changes(changes), || {
        signal.send(()).unwrap();
    });
}

#[test]
fn a_recheck_sends_what_the_service_has() {
    receives_later(settings().with_recheck(Duration::from_millis(20)), || {});
}

fn management_payload(operation: &str, reply_to: Option<&str>) -> Vec<u8> {
    let properties = Properties {
        message_id: Some(MessageId::String(format!("{operation}-request"))),
        reply_to: reply_to.map(str::to_owned),
        ..Properties::default()
    };
    let mut application = OrderedMap::new();
    application.insert(
        "operation".to_owned(),
        SimpleValue::String(operation.to_owned()),
    );
    let mut body = OrderedMap::new();
    body.insert(
        Value::String("from-sequence-number".to_owned()),
        Value::Long(1),
    );
    body.insert(Value::String("message-count".to_owned()), Value::Int(1));
    let mut payload = serde_amqp::to_vec(&properties).expect("the value encodes");
    payload.extend(
        serde_amqp::to_vec(&ApplicationProperties(application)).expect("the value encodes"),
    );
    payload.extend(serde_amqp::to_vec(&AmqpValue(Value::Map(body))).expect("the value encodes"));
    payload
}

#[test]
fn a_management_request_gets_the_service_response_on_its_reply_link() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        sign_in(&mut client, &events).await;
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        // The client asks for unsettled transfers. The attach says that the replies are settled, and
        // so does each transfer.
        let replies = client.attach(3, Role::Receiver, "q/$management").await;
        assert_eq!(replies.snd_settle_mode, SenderSettleMode::Settled);
        client.credit(3, 5, false).await;
        // The second request names no reply-to, so its response goes to the session's reply link
        // from the same node, not to the one from $cbs.
        for (id, reply_to) in [(0, Some("q/$management")), (1, None)] {
            let payload = management_payload("com.microsoft:peek-message", reply_to);
            client.transfer(2, id, &payload, false).await;
            let (_, Performative::Disposition(accepted), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!(
                events.recv().unwrap(),
                "request q/$management com.microsoft:peek-message"
            );
            assert_eq!(accepted.state, ACCEPTED);
            let (_, Performative::Transfer(reply), payload) = client.receive().await else {
                panic!("a response")
            };
            assert_eq!(reply.handle, Handle(3));
            assert_eq!(reply.settled, Some(true));
            let response = Message::decode(&payload).unwrap();
            assert_eq!(
                response.properties.as_ref().unwrap().correlation_id,
                Some(MessageId::String(
                    "com.microsoft:peek-message-request".to_owned()
                ))
            );
            let status = response.application_properties.as_ref().unwrap();
            assert_eq!(status.0.get("statusCode"), Some(&SimpleValue::Int(204)));
            assert_eq!(
                status.0.get("statusDescription"),
                Some(&SimpleValue::String("No messages".to_owned()))
            );
            let Some(Value::Map(body)) = response.value() else {
                panic!("a map body")
            };
            assert_eq!(
                body.get(&Value::String("messages".to_owned())),
                Some(&Value::List(Vec::new()))
            );
        }
        let payload = management_payload("com.microsoft:renew-lock", Some("q/$management"));
        client.transfer(2, 2, &payload, false).await;
        let (_, Performative::Disposition(refused), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!(
            events.recv().unwrap(),
            "request q/$management com.microsoft:renew-lock"
        );
        let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state else {
            panic!("rejected")
        };
        assert_eq!(error.condition, AmqpError::NotImplemented.into());
        close(&mut client).await;
    });
}

#[test]
fn a_service_refuses_a_management_link_like_any_other() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        assert_eq!(events.recv().unwrap(), "open ns.servicebus.example");
        sign_in(&mut client, &events).await;
        let mut filters = OrderedMap::new();
        filters.insert(Symbol::from("com.microsoft:session-filter"), Value::Null);
        let source = Source {
            address: Some("q/$management".to_owned()),
            filter: Some(filters),
            ..Source::default()
        };
        let reply = client
            .attach_source(2, Role::Receiver, "q/$management", source)
            .await;
        assert!(reply.source.is_none());
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert_eq!(
            detach.error.unwrap().condition,
            AmqpError::NotImplemented.into()
        );
        close(&mut client).await;
    });
}

/// Sends a request on the link with `handle`, takes its disposition, and gives the handle of the
/// link that carries the response.
async fn requested(client: &mut Client, handle: u32, id: u32, reply_to: Option<&str>) -> Handle {
    let payload = management_payload("com.microsoft:peek-message", reply_to);
    client.transfer(handle, id, &payload, false).await;
    let (_, Performative::Disposition(accepted), _) = client.receive().await else {
        panic!("a disposition")
    };
    assert_eq!(accepted.state, ACCEPTED);
    let (_, Performative::Transfer(reply), _) = client.receive().await else {
        panic!("a response")
    };
    reply.handle
}

#[test]
fn a_management_address_matches_whatever_its_case_and_trailing_slash() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(2, Role::Sender, "Q/$Management/").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach(3, Role::Receiver, "q/$management").await;
        client.credit(3, 5, false).await;
        assert_eq!(requested(&mut client, 2, 0, None).await, Handle(3));
        close(&mut client).await;
    });
}

#[test]
fn a_response_goes_to_the_named_link_of_the_requests_node() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        // Both reply links have the target address `replies`, and only the second is from the
        // node that gets the request.
        for (handle, node) in [(3, "other/$management"), (4, "q/$management")] {
            client.attach_replies(handle, node, "replies").await;
            client.credit(handle, 5, false).await;
        }
        assert_eq!(
            requested(&mut client, 2, 0, Some("replies")).await,
            Handle(4)
        );
        close(&mut client).await;
    });
}

/// Sends `payload` on the link with `handle`, and gives the condition of its rejection.
async fn refused(client: &mut Client, handle: u32, id: u32, payload: &[u8]) -> ErrorCondition {
    client.transfer(handle, id, payload, false).await;
    let (_, Performative::Disposition(refused), _) = client.receive().await else {
        panic!("a disposition")
    };
    let Some(DeliveryState::Rejected(Rejected { error: Some(error) })) = refused.state else {
        panic!("rejected, not {:?}", refused.state)
    };
    error.condition
}

#[test]
fn a_request_without_a_link_for_its_reply_has_no_effect() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach(0, Role::Sender, "$cbs").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach_replies(3, "$cbs", "elsewhere").await;
        client.attach_replies(4, "q/$management", "elsewhere").await;
        client.credit(3, 5, false).await;
        client.credit(4, 5, false).await;
        assert!(events.try_iter().count() > 0);
        let not_found: ErrorCondition = AmqpError::NotFound.into();

        // The links from both nodes have another target address than the reply-to.
        let token = put_token_payload("good");
        assert_eq!(refused(&mut client, 0, 0, &token).await, not_found);
        let named = management_payload("com.microsoft:peek-message", Some("replies"));
        assert_eq!(refused(&mut client, 2, 1, &named).await, not_found);

        // With two links from the node, a request without a reply-to names neither.
        client.attach_replies(5, "q/$management", "third").await;
        client.credit(5, 5, false).await;
        let unnamed = management_payload("com.microsoft:peek-message", None);
        assert_eq!(refused(&mut client, 2, 2, &unnamed).await, not_found);

        let seen: Vec<String> = events.try_iter().collect();
        assert!(
            !seen
                .iter()
                .any(|event| event.starts_with("put-token") || event.starts_with("request")),
            "{seen:?}"
        );
        close(&mut client).await;
    });
}

/// A string as AMQP encodes one shorter than 256 bytes: str8-utf8, code 0xa1.
fn str8(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xa1, u8::try_from(text.len()).expect("a short string")];
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// A described section whose descriptor is the small ulong `code` and whose value is a list8
/// (0xc0) or map8 (0xc1) `kind` of `count` elements.
fn section(code: u8, kind: u8, count: u8, elements: &[u8]) -> Vec<u8> {
    let size = u8::try_from(elements.len() + 1).expect("a short section");
    let mut bytes = vec![0x00, 0x53, code, kind, size, count];
    bytes.extend_from_slice(elements);
    bytes
}

/// A READ request for an event hub's properties as the Event Hubs client sends it to
/// `$management`: properties with a ulong message ID and a reply-to, application properties, and
/// no body section. Encoded byte by byte, so the test doesn't depend on this crate's encoder.
fn read_request() -> Vec<u8> {
    // message-id 9 as a smallulong, user-id, to, and subject null, then reply-to.
    let mut properties = vec![0x53, 9, 0x40, 0x40, 0x40];
    properties.extend(str8("reply-node"));
    let mut application = Vec::new();
    for (key, value) in [
        ("name", "hub"),
        ("operation", "READ"),
        ("type", "com.microsoft:eventhub"),
        ("security_token", "placeholder"),
    ] {
        application.extend(str8(key));
        application.extend(str8(value));
    }
    let mut payload = section(0x73, 0xc0, 5, &properties);
    payload.extend(section(0x74, 0xc1, 8, &application));
    payload
}

async fn send_settled(client: &mut Client, handle: u32, delivery_id: u32, payload: &[u8]) {
    let transfer = Transfer {
        handle: Handle(handle),
        delivery_id: Some(delivery_id),
        delivery_tag: Some(Binary::from(vec![1])),
        message_format: Some(0),
        settled: Some(true),
        more: false,
        rcv_settle_mode: None,
        state: None,
        resume: false,
        aborted: false,
        batchable: false,
    };
    client
        .send(0, Performative::Transfer(transfer), payload)
        .await;
}

#[test]
fn a_request_node_answers_a_settled_request_without_a_body() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Sender, "$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach_replies(1, "$management", "reply-node").await;
        client.credit(1, 1, false).await;

        // A settled request gets no disposition, only the reply.
        send_settled(&mut client, 0, 0, &read_request()).await;
        let (_, Performative::Transfer(transfer), payload) = client.receive().await else {
            panic!("a reply")
        };
        assert_eq!(transfer.handle, Handle(1));
        let reply = Message::decode(&payload).unwrap();
        let properties = reply.properties.unwrap();
        assert_eq!(properties.correlation_id, Some(MessageId::Ulong(9)));
        assert_eq!(properties.to.as_deref(), Some("reply-node"));
        // The service chose the hyphenated names, so the other name isn't sent.
        let application = reply.application_properties.unwrap();
        assert_eq!(
            application.0.get("status-code"),
            Some(&SimpleValue::Int(200))
        );
        assert_eq!(application.0.get("statusCode"), None);

        // A message without a body on a link to another node is still refused.
        client.attach(2, Role::Sender, "/q").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        let decode_error: ErrorCondition = AmqpError::DecodeError.into();
        assert_eq!(
            refused(&mut client, 2, 1, &read_request()).await,
            decode_error
        );
        close(&mut client).await;
    });
}

#[test]
fn a_request_without_a_body_is_read_at_each_form_of_the_nodes_address() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach_replies(9, "$management", "reply-node").await;
        client.credit(9, 5, false).await;
        for (handle, address, answered) in [
            (0, "amqps://ns.servicebus.example/$management", true),
            (1, "/$management/", true),
            (2, "amqps://$management", false),
            (3, "/q/$management/messages", false),
            // The service doesn't take a request without a body here.
            (4, BODY_NEEDED, false),
        ] {
            client.attach(handle, Role::Sender, address).await;
            assert!(matches!(client.receive().await.1, Performative::Flow(_)));
            if answered {
                client
                    .transfer(handle, handle, &read_request(), false)
                    .await;
                let (_, Performative::Disposition(answer), _) = client.receive().await else {
                    panic!("a disposition")
                };
                assert_eq!(answer.state, ACCEPTED, "{address}");
                assert!(matches!(
                    client.receive().await.1,
                    Performative::Transfer(_)
                ));
            } else {
                let condition = refused(&mut client, handle, handle, &read_request()).await;
                assert_eq!(condition, AmqpError::DecodeError.into(), "{address}");
            }
        }
        close(&mut client).await;
    });
}

#[test]
fn a_closed_links_replies_are_dropped() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(0, Role::Sender, "$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        for handle in [1, 2] {
            client
                .attach_replies(handle, "$management", "reply-node")
                .await;
        }
        // The reply waits on the first link, which has no credit.
        client.transfer(0, 0, &read_request(), false).await;
        assert!(matches!(
            client.receive().await.1,
            Performative::Disposition(_)
        ));
        client.detach(1).await;
        assert!(matches!(client.receive().await.1, Performative::Detach(_)));
        client.credit(2, 5, false).await;
        client.expect_nothing(1, u32::MAX).await;
        close(&mut client).await;
    });
}

#[test]
fn a_reply_link_without_credit_detaches_when_its_replies_grow_too_large() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach(3, Role::Receiver, "q/$management").await;
        // Sixteen replies of 1 MiB, with their properties, pass the limit of 16 MiB, so the node
        // takes no other request.
        let payload = management_payload("large", None);
        for id in 0..16 {
            client.transfer(2, id, &payload, false).await;
            let (_, Performative::Disposition(accepted), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!(accepted.state, ACCEPTED);
        }
        let limit: ErrorCondition = AmqpError::ResourceLimitExceeded.into();
        assert_eq!(refused(&mut client, 2, 16, &payload).await, limit);
        let (_, Performative::Detach(detach), _) = client.receive().await else {
            panic!("a detach")
        };
        assert_eq!(detach.handle, Handle(3));
        assert_eq!(detach.error.unwrap().condition, limit);
        let requests = events
            .try_iter()
            .filter(|event| event.starts_with("request"));
        assert_eq!(requests.count(), 16);
        close(&mut client).await;
    });
}

#[test]
fn replies_that_wait_for_the_session_window_count_toward_the_limit() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach_replies(3, "q/$management", "replies").await;
        let payload = management_payload("large", Some("replies"));
        for id in 0..16 {
            client.transfer(2, id, &payload, false).await;
            let (_, Performative::Disposition(accepted), _) = client.receive().await else {
                panic!("a disposition")
            };
            assert_eq!(accepted.state, ACCEPTED);
        }

        // Credit for every reply, and a window of 16 frames, one less than the first reply needs,
        // so the replies leave the link and nearly all of their bytes wait for the window.
        client
            .flow(Flow {
                incoming_window: 16,
                ..flow(3, 100)
            })
            .await;
        for _ in 0..16 {
            assert_eq!(client.delivery().await, (Some(0), true));
        }
        client.expect_nothing(16, 0).await;

        // The frames sent took the replies below the limit, so one more request takes effect, and
        // the next doesn't.
        client.transfer(2, 16, &payload, false).await;
        let (_, Performative::Disposition(accepted), _) = client.receive().await else {
            panic!("a disposition")
        };
        assert_eq!(accepted.state, ACCEPTED);
        let limit: ErrorCondition = AmqpError::ResourceLimitExceeded.into();
        assert_eq!(refused(&mut client, 2, 17, &payload).await, limit);
        client
            .expect_detach(3, AmqpError::ResourceLimitExceeded)
            .await;
        let requests = events
            .try_iter()
            .filter(|event| event.starts_with("request"));
        assert_eq!(requests.count(), 17);
        close(&mut client).await;
    });
}

#[test]
fn a_reply_that_waits_in_frames_for_the_session_window_counts_once() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        client.attach(2, Role::Sender, "q/$management").await;
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.attach_replies(3, "q/$management", "replies").await;
        // A window for one frame, and credit for more. The first reply spans 17 frames, so 16 of
        // them wait for the window, and the other replies wait on the link.
        client
            .flow(Flow {
                incoming_window: 1,
                ..flow(3, 100)
            })
            .await;
        let large = management_payload("large", Some("replies"));
        let small = management_payload("com.microsoft:peek-message", Some("replies"));
        let mut sent = 0;
        for id in 0..1000 {
            let payload = if id == 0 { &large } else { &small };
            client.transfer(2, id, payload, false).await;
            loop {
                match client.receive().await.1 {
                    Performative::Disposition(accepted) => {
                        assert_eq!(accepted.state, ACCEPTED, "request {id}");
                        break;
                    }
                    // The one frame that the window has room for.
                    Performative::Transfer(first) => {
                        assert!(first.more);
                        sent += 1;
                    }
                    // More credit for requests.
                    Performative::Flow(_) => {}
                    other => panic!("a disposition, not {other:?}"),
                }
            }
        }
        assert_eq!(sent, 1);
        // Credit for 50 more requests follows the last of each 50.
        assert!(matches!(client.receive().await.1, Performative::Flow(_)));
        client.expect_nothing(1, 0).await;

        let limit: ErrorCondition = AmqpError::ResourceLimitExceeded.into();
        assert_eq!(refused(&mut client, 2, 1000, &small).await, limit);
        client
            .expect_detach(3, AmqpError::ResourceLimitExceeded)
            .await;
        close(&mut client).await;
    });
}

#[test]
fn a_detached_links_deliveries_are_forgotten() {
    run(async |mut client, events| {
        client.open(65536, None).await;
        client.attach_sender(0).await;
        client.store(0, 1).await;
        client.attach(1, Role::Receiver, "/q").await;
        client.credit(1, 1, false).await;
        assert_eq!(client.delivery().await, (Some(0), false));
        client.detach(1).await;
        assert!(matches!(client.receive().await.1, Performative::Detach(_)));
        assert_eq!(events.try_iter().last().as_deref(), Some("detach /q"));
        client.settle(0, 0, false, ACCEPTED).await;
        client.expect_nothing(1, u32::MAX).await;
        assert_eq!(events.try_iter().count(), 0);
        close(&mut client).await;
    });
}

#[test]
fn an_attach_to_a_transaction_coordinator_closes_the_connection() {
    run(async |mut client, _events| {
        client.open(65536, None).await;
        // An attach named `t` with handle 0 as a sender, whose target is a coordinator.
        let fields = [
            0xa1, 1, b't', 0x43, 0x42, 0x40, 0x40, 0x00, 0x53, 0x28, 0x45, 0x00, 0x53, 0x30, 0x45,
        ];
        let mut attach = vec![0x00, 0x53, 0x12, 0xc0, 16, 7];
        attach.extend(fields);
        client.send_frame(0, 0, &attach).await;
        client.expect_close(AmqpError::DecodeError).await;
    });
}
