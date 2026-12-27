//! What a client gets from Service Bus over AMQP frames.

use azure_double_amqp::serde_amqp::from_slice;
use azure_double_amqp::types::definitions::{Handle, ReceiverSettleMode, Role, SenderSettleMode};
use azure_double_amqp::types::messaging::{DeliveryState, Source, Target, TargetArchetype};
use azure_double_amqp::types::performatives::{
    Attach, Begin, ChannelMax, Close, MaxFrameSize, Open, Performative, Transfer,
};
use azure_double_amqp::types::sasl::SaslInit;
use azure_double_amqp::{Settings, serve};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;

const AMQP: &[u8] = b"AMQP\x00\x01\x00\x00";
const SASL: &[u8] = b"AMQP\x03\x01\x00\x00";

/// A frame of `kind`, 0 for AMQP and 1 for SASL, on channel 0.
fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut frame = u32::try_from(body.len() + 8)
        .unwrap()
        .to_be_bytes()
        .to_vec();
    frame.extend([2, kind, 0, 0]);
    frame.extend(body);
    frame
}

/// The attach of a link whose source and target addresses are given.
fn attach(handle: u32, role: Role, source: &str, target: &str) -> Performative {
    let source = Source {
        address: Some(source.to_owned()),
        ..Source::default()
    };
    let target = Target {
        address: Some(target.to_owned()),
        ..Target::default()
    };
    Performative::Attach(Attach {
        name: format!("link-{handle}"),
        handle: Handle(handle),
        initial_delivery_count: (role == Role::Sender).then_some(0),
        role,
        snd_settle_mode: SenderSettleMode::Unsettled,
        rcv_settle_mode: ReceiverSettleMode::First,
        source: Some(Box::new(source)),
        target: Some(Box::new(TargetArchetype::Target(target))),
        unsettled: None,
        incomplete_unsettled: false,
        max_message_size: None,
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    })
}

fn transfer(delivery_id: u32) -> Performative {
    Performative::Transfer(Transfer {
        handle: Handle(0),
        delivery_id: Some(delivery_id),
        delivery_tag: Some(Binary::from(vec![1])),
        message_format: Some(0),
        settled: Some(false),
        more: false,
        rcv_settle_mode: None,
        state: None,
        resume: false,
        aborted: false,
        batchable: false,
    })
}

/// Sends each of `requests` to the `$management` node of the queue `new`, and gives their outcomes
/// in order.
fn outcomes(requests: &[Vec<u8>]) -> Vec<DeliveryState> {
    let open = Performative::Open(Open {
        container_id: "client".to_owned(),
        hostname: Some(HOST.to_owned()),
        max_frame_size: MaxFrameSize(65536),
        channel_max: ChannelMax::default(),
        idle_time_out: None,
        outgoing_locales: None,
        incoming_locales: None,
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    });
    let begin = Performative::Begin(Begin {
        remote_channel: None,
        next_outgoing_id: 0,
        incoming_window: 100,
        outgoing_window: 100,
        handle_max: Handle::default(),
        offered_capabilities: None,
        desired_capabilities: None,
        properties: None,
    });
    let init = SaslInit {
        mechanism: Symbol::from("MSSBCBS"),
        initial_response: None,
        hostname: None,
    };
    let mut input = SASL.to_vec();
    input.extend(frame(1, &to_vec(&init).unwrap()));
    input.extend(AMQP);
    for performative in [
        open,
        begin,
        attach(0, Role::Sender, "client", "new/$management"),
        attach(1, Role::Receiver, "new/$management", "reply-node"),
    ] {
        input.extend(frame(0, &to_vec(&performative).unwrap()));
    }
    for (id, request) in (0..).zip(requests) {
        let mut body = to_vec(&transfer(id)).unwrap();
        body.extend(request);
        input.extend(frame(0, &body));
    }
    let close = Performative::Close(Close { error: None });
    input.extend(frame(0, &to_vec(&close).unwrap()));

    let mut output = Vec::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (mut client, server) = tokio::io::duplex(65536);
        client.write_all(&input).await.unwrap();
        let settings = Settings::new("double", &["MSSBCBS"]);
        serve(server, session(&bus()), settings).await;
        client.read_to_end(&mut output).await.unwrap();
    });

    let mut outcomes = Vec::new();
    let mut rest = output.as_slice();
    while !rest.is_empty() {
        if rest.starts_with(b"AMQP") {
            rest = &rest[8..];
            continue;
        }
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let (frame, after) = rest.split_at(size);
        rest = after;
        if frame[5] == 0
            && let Performative::Disposition(disposition) = from_slice(&frame[8..]).unwrap()
        {
            outcomes.push(disposition.state.unwrap());
        }
    }
    outcomes
}

#[test]
fn a_management_request_without_a_body_is_rejected() {
    let properties = Properties {
        message_id: Some(MessageId::Ulong(9)),
        reply_to: Some("reply-node".to_owned()),
        ..Properties::default()
    };
    let mut operation = OrderedMap::new();
    operation.insert(
        "operation".to_owned(),
        SimpleValue::String("com.microsoft:peek-message".to_owned()),
    );
    let mut bodyless = to_vec(&properties).unwrap();
    bodyless.extend(to_vec(&ApplicationProperties(operation)).unwrap());
    let fields = map(vec![
        ("from-sequence-number", Value::Long(1)),
        ("message-count", Value::Int(1)),
    ]);
    let mut whole = bodyless.clone();
    whole.extend(to_vec(&AmqpValue(fields)).unwrap());

    let outcomes = outcomes(&[bodyless, whole]);
    let [DeliveryState::Rejected(refused), DeliveryState::Accepted(_)] = outcomes.as_slice() else {
        panic!("{outcomes:?}");
    };
    let refused = refused.error.as_ref().unwrap();
    assert_eq!(refused.condition, AmqpError::DecodeError.into());
}
