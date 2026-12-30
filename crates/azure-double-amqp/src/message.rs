//! Messages, section 3.2 of the messaging specification: the ones that clients transfer, and the
//! ones that Azure Double transfers back.

use std::ops::Range;

use fe2o3_amqp_types::messaging::{ApplicationProperties, Header, MessageAnnotations, Properties};
use fe2o3_amqp_types::primitives::SimpleValue;
use serde_amqp::Value;

use crate::encoding::{self, DecodeError, Section};

/// A message that a client transferred.
///
/// The bare message, from the properties to the end of the body, stays as the bytes the client
/// sent, because a receiver gets it unchanged. The sections before it are decoded.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The `message-format` of the transfer, which is 0 for one message as the messaging
    /// specification defines it. A service that gives another format a meaning, such as several
    /// messages in one transfer, reads it here, and one that doesn't refuses the message.
    pub format: u32,
    /// The message's header, when it has one.
    pub header: Option<Header>,
    /// The message annotations, when it has them.
    pub annotations: Option<MessageAnnotations>,
    /// The properties, when the message has them.
    pub properties: Option<Properties>,
    /// The application properties, when the message has them.
    pub application_properties: Option<ApplicationProperties>,
    /// Whether the message has a footer. The bare message leaves it out, so a service that doesn't
    /// deliver footers can refuse the message.
    pub footer: bool,
    bare: Vec<u8>,
    /// Where the bare message holds its application properties, or the empty range where they
    /// belong when it has none.
    application: Range<usize>,
    value: Option<Value>,
    data: Vec<Vec<u8>>,
}

fn decode_section<'a, T: serde_amqp::serde::Deserialize<'a>>(
    payload: &'a [u8],
    name: &str,
) -> Result<T, DecodeError> {
    serde_amqp::from_slice(payload)
        .map_err(|error| DecodeError(format!("The {name} section doesn't decode: {error}")))
}

impl Message {
    /// Decodes the payload of a transfer.
    ///
    /// # Errors
    ///
    /// A [`DecodeError`] when the payload isn't a message: a section is out of order, has a
    /// descriptor that isn't a section's, holds a value of another type, or doesn't decode, or
    /// the message has no body.
    pub fn decode(payload: &[u8]) -> Result<Self, DecodeError> {
        let (message, body) = Self::decode_sections(payload)?;
        if !body {
            return Err(DecodeError("The message has no body.".to_owned()));
        }
        Ok(message)
    }

    /// Decodes the payload of a request that may have no body, because the service's requests carry
    /// everything in their application properties.
    ///
    /// # Errors
    ///
    /// A [`DecodeError`] when the payload isn't a message: a section is out of order, has a
    /// descriptor that isn't a section's, holds a value of another type, or doesn't decode.
    pub(crate) fn decode_request(payload: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_sections(payload).map(|(message, _)| message)
    }

    /// Decodes the sections of `payload`, and tells whether it had a body.
    fn decode_sections(payload: &[u8]) -> Result<(Self, bool), DecodeError> {
        let mut message = Self {
            format: 0,
            header: None,
            annotations: None,
            properties: None,
            application_properties: None,
            footer: false,
            bare: Vec::new(),
            application: 0..0,
            value: None,
            data: Vec::new(),
        };
        let mut bare_start = None;
        let mut bare_end = payload.len();
        let mut application = None;
        let mut body = false;
        for (section, range) in encoding::sections(payload)? {
            let bytes = &payload[range.clone()];
            match section {
                Section::Header => message.header = Some(decode_section(bytes, "header")?),
                Section::DeliveryAnnotations => {}
                Section::MessageAnnotations => {
                    message.annotations = Some(decode_section(bytes, "message annotations")?);
                }
                Section::Properties => {
                    message.properties = Some(decode_section(bytes, "properties")?);
                    application = Some(range.end..range.end);
                }
                Section::ApplicationProperties => {
                    message.application_properties =
                        Some(decode_section(bytes, "application properties")?);
                    application = Some(range.clone());
                }
                Section::Data => {
                    body = true;
                    let data: fe2o3_amqp_types::messaging::Data = decode_section(bytes, "data")?;
                    message.data.push(data.0.into_vec());
                }
                Section::AmqpSequence => body = true,
                Section::AmqpValue => {
                    body = true;
                    let value: fe2o3_amqp_types::messaging::AmqpValue<Value> =
                        decode_section(bytes, "AMQP value")?;
                    message.value = Some(value.0);
                }
                Section::Footer => {
                    message.footer = true;
                    bare_end = range.start;
                }
            }
            if section >= Section::Properties && section != Section::Footer {
                bare_start.get_or_insert(range.start);
            }
        }
        let start = bare_start.unwrap_or(bare_end);
        message.bare = payload[start..bare_end].to_vec();
        message.application =
            application.map_or(0..0, |range| range.start - start..range.end - start);
        Ok((message, body))
    }

    /// The bare message: the properties, the application properties, and the body, as the
    /// client encoded them.
    #[must_use]
    pub fn bare(&self) -> &[u8] {
        &self.bare
    }

    /// The bare message with `application_properties` in place of its own. The properties and the
    /// body stay as the client encoded them.
    ///
    /// # Errors
    ///
    /// The encoder's error when a value can't be encoded.
    pub fn bare_with(
        &self,
        application_properties: &ApplicationProperties,
    ) -> Result<Vec<u8>, serde_amqp::Error> {
        let mut bare = self.bare[..self.application.start].to_vec();
        bare.extend(serde_amqp::to_vec(application_properties)?);
        bare.extend_from_slice(&self.bare[self.application.end..]);
        Ok(bare)
    }

    /// The bare message with `properties` and `application_properties` in place of its own. The
    /// body stays as the client encoded it.
    ///
    /// # Errors
    ///
    /// The encoder's error when a value can't be encoded.
    pub fn bare_with_properties(
        &self,
        properties: &Properties,
        application_properties: &ApplicationProperties,
    ) -> Result<Vec<u8>, serde_amqp::Error> {
        let mut bare = serde_amqp::to_vec(properties)?;
        bare.extend(serde_amqp::to_vec(application_properties)?);
        bare.extend_from_slice(&self.bare[self.application.end..]);
        Ok(bare)
    }

    /// The body of a message whose body is one AMQP value.
    #[must_use]
    pub const fn value(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    /// The bytes of each data section of the body, in order. The released .NET client sends a batch
    /// as one message with an encoded message in each data section, in `AmqpMessageConverter.cs` of
    /// [Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpMessageConverter.cs#L66-L129).
    #[must_use]
    pub fn data(&self) -> &[Vec<u8>] {
        &self.data
    }

    /// The `operation` application property of a request to a node such as `$cbs` or
    /// `$management`, when it is a string or a symbol.
    #[must_use]
    pub fn operation(&self) -> Option<&str> {
        match self.application_properties.as_ref()?.0.get("operation")? {
            SimpleValue::String(value)
            | SimpleValue::Symbol(serde_amqp::primitives::Symbol(value)) => Some(value),
            _ => None,
        }
    }
}

/// A message that Azure Double transfers to a client: a header and message annotations it sets,
/// before a bare message.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Outgoing {
    /// The header. Every field is encoded, defaults included, so a client reads the delivery
    /// count even when it is 0.
    pub header: Header,
    /// The message annotations, when the message has them.
    pub annotations: Option<MessageAnnotations>,
    /// The bare message, as [`Message::bare`] gives it or as [`Outgoing::bare`] encodes it.
    pub bare: Vec<u8>,
}

impl Outgoing {
    /// A message with `header`, no message annotations, and `bare`.
    #[must_use]
    pub const fn new(header: Header, bare: Vec<u8>) -> Self {
        Self {
            header,
            annotations: None,
            bare,
        }
    }

    /// Adds `annotations`.
    #[must_use]
    pub fn with_annotations(mut self, annotations: MessageAnnotations) -> Self {
        self.annotations = Some(annotations);
        self
    }

    /// Encodes a bare message from `properties`, `application_properties`, and a body of one AMQP
    /// value.
    ///
    /// # Errors
    ///
    /// The encoder's error when a value can't be encoded.
    pub fn bare(
        properties: &Properties,
        application_properties: &ApplicationProperties,
        value: &Value,
    ) -> Result<Vec<u8>, serde_amqp::Error> {
        let mut bare = serde_amqp::to_vec(properties)?;
        bare.extend(serde_amqp::to_vec(application_properties)?);
        bare.extend(serde_amqp::to_vec(
            &fe2o3_amqp_types::messaging::AmqpValue(value),
        )?);
        Ok(bare)
    }

    /// The payload of a transfer that carries the message.
    ///
    /// # Errors
    ///
    /// The encoder's error when the message annotations can't be encoded.
    pub fn encode(&self) -> Result<Vec<u8>, serde_amqp::Error> {
        let header = &self.header;
        let mut payload = encoding::header(
            header.durable,
            header.priority.0,
            header.ttl,
            header.first_acquirer,
            header.delivery_count,
        );
        if let Some(annotations) = &self.annotations {
            payload.extend(serde_amqp::to_vec(annotations)?);
        }
        payload.extend_from_slice(&self.bare);
        Ok(payload)
    }
}

#[cfg(test)]
mod tests {
    use fe2o3_amqp_types::messaging::annotations::OwnedKey;
    use fe2o3_amqp_types::messaging::{Data, MessageId};
    use fe2o3_amqp_types::primitives::{Binary, OrderedMap};
    use serde_amqp::primitives::Symbol;

    use super::*;

    fn client_payload() -> Vec<u8> {
        let properties = Properties {
            message_id: Some(MessageId::String("m-1".to_owned())),
            ..Properties::default()
        };
        let mut application = OrderedMap::new();
        application.insert("color".to_owned(), SimpleValue::String("blue".to_owned()));
        let mut payload = serde_amqp::to_vec(&Header::default()).unwrap();
        payload.extend(serde_amqp::to_vec(&properties).unwrap());
        payload.extend(serde_amqp::to_vec(&ApplicationProperties(application)).unwrap());
        payload.extend(serde_amqp::to_vec(&Data(Binary::from(b"work".to_vec()))).unwrap());
        payload
    }

    #[test]
    fn a_body_after_a_footer_is_refused() {
        // A footer without entries, and then a data section without bytes.
        let payload = [0x00, 0x53, 0x78, 0xc1, 1, 0, 0x00, 0x53, 0x75, 0xa0, 0];
        Message::decode(&payload).unwrap_err();
    }

    #[test]
    fn a_footer_is_reported_and_left_out_of_the_bare_message() {
        let mut payload = client_payload();
        let without = Message::decode(&payload).unwrap();
        assert!(!without.footer);
        payload.extend([0x00, 0x53, 0x78, 0xc1, 1, 0]);
        let with = Message::decode(&payload).unwrap();
        assert!(with.footer);
        assert_eq!(with.bare(), without.bare());
    }

    #[test]
    fn a_transferred_message_keeps_its_bare_message() {
        let payload = client_payload();
        let message = Message::decode(&payload).unwrap();
        assert_eq!(message.header, Some(Header::default()));
        let properties = message.properties.as_ref().unwrap();
        assert_eq!(
            properties.message_id,
            Some(MessageId::String("m-1".to_owned()))
        );
        let application = message.application_properties.as_ref().unwrap();
        assert_eq!(
            application.0.get("color"),
            Some(&SimpleValue::String("blue".to_owned()))
        );
        assert!(payload.ends_with(message.bare()));
        assert!(message.bare().starts_with(&[0x00, 0x53, 0x73]));
    }

    #[test]
    fn new_application_properties_leave_the_other_sections_as_they_are() {
        let mut changed = OrderedMap::new();
        changed.insert("color".to_owned(), SimpleValue::Ubyte(7));
        let changed = ApplicationProperties(changed);
        let encoded = serde_amqp::to_vec(&changed).unwrap();
        let properties = serde_amqp::to_vec(&Properties::default()).unwrap();
        let earlier = serde_amqp::to_vec(&ApplicationProperties::default()).unwrap();
        let sequence = fe2o3_amqp_types::messaging::AmqpSequence(vec![Value::Int(1)]);
        let body = serde_amqp::to_vec(&sequence).unwrap();
        let header = serde_amqp::to_vec(&Header::default()).unwrap();
        for (before, own) in [
            (&*properties, &*earlier),
            (&*properties, &[][..]),
            (&[][..], &*earlier),
            (&[][..], &[][..]),
        ] {
            let payload = [&*header, before, own, &*body].concat();
            let message = Message::decode(&payload).unwrap();
            let bare = message.bare_with(&changed).unwrap();
            assert_eq!(bare, [before, &*encoded, &*body].concat());
        }
    }

    #[test]
    fn properties_and_application_properties_are_replaced_and_the_body_is_kept() {
        let mut application = OrderedMap::new();
        application.insert("color".to_owned(), SimpleValue::Int(1));
        let changed = ApplicationProperties(application);
        let subject = Properties {
            subject: Some("new".to_owned()),
            ..Properties::default()
        };
        let expected = [
            serde_amqp::to_vec(&subject).unwrap(),
            serde_amqp::to_vec(&changed).unwrap(),
        ]
        .concat();
        // The data section with its descriptor as a number, and as the symbol `amqp:data:binary`.
        let by_code = serde_amqp::to_vec(&Data(Binary::from(b"work".to_vec()))).unwrap();
        let by_name = [&b"\x00\xa3\x10amqp:data:binary\xa0\x04work"[..]].concat();
        let own = serde_amqp::to_vec(&Properties::default()).unwrap();
        let earlier = serde_amqp::to_vec(&ApplicationProperties(OrderedMap::new())).unwrap();
        for body in [by_code, by_name] {
            for before in [[&*own, &*earlier].concat(), own.clone(), Vec::new()] {
                let message = Message::decode(&[&*before, &*body].concat()).unwrap();
                let bare = message.bare_with_properties(&subject, &changed).unwrap();
                assert_eq!(bare, [&*expected, &*body].concat());
            }
        }
    }

    #[test]
    fn each_data_section_of_a_batch_is_kept() {
        let first = client_payload();
        let second = serde_amqp::to_vec(&Data(Binary::from(b"rest".to_vec()))).unwrap();
        let mut payload = serde_amqp::to_vec(&Properties::default()).unwrap();
        for inner in [&first, &second] {
            payload.extend(serde_amqp::to_vec(&Data(Binary::from(inner.clone()))).unwrap());
        }
        let batch = Message::decode(&payload).unwrap();
        assert_eq!(batch.data(), [first, second]);
        let bodies: Vec<_> = batch
            .data()
            .iter()
            .map(|inner| Message::decode(inner).unwrap().data().to_vec())
            .collect();
        assert_eq!(bodies, [[b"work".to_vec()], [b"rest".to_vec()]]);
    }

    #[test]
    fn a_body_of_an_amqp_value_has_no_data_sections() {
        let payload =
            serde_amqp::to_vec(&fe2o3_amqp_types::messaging::AmqpValue(Value::Long(1))).unwrap();
        let message = Message::decode(&payload).unwrap();
        assert_eq!(message.data(), [] as [Vec<u8>; 0]);
    }

    #[test]
    fn a_request_without_a_body_keeps_its_properties() {
        let mut application = OrderedMap::new();
        application.insert(
            "operation".to_owned(),
            SimpleValue::String("READ".to_owned()),
        );
        let mut payload = serde_amqp::to_vec(&Properties::default()).unwrap();
        payload.extend(serde_amqp::to_vec(&ApplicationProperties(application)).unwrap());
        let message = Message::decode_request(&payload).unwrap();
        assert_eq!(
            message
                .application_properties
                .as_ref()
                .unwrap()
                .0
                .get("operation"),
            Some(&SimpleValue::String("READ".to_owned()))
        );
        assert_eq!(message.bare(), payload);
        assert_eq!(message.data(), [] as [Vec<u8>; 0]);
    }

    #[test]
    fn a_request_whose_sections_are_out_of_order_is_refused() {
        let mut payload = serde_amqp::to_vec(&ApplicationProperties::default()).unwrap();
        payload.extend(serde_amqp::to_vec(&Properties::default()).unwrap());
        Message::decode_request(&payload).unwrap_err();
    }

    #[test]
    fn a_message_without_a_body_is_refused() {
        let payload = serde_amqp::to_vec(&Properties::default()).unwrap();
        Message::decode(&payload).unwrap_err();
    }

    #[test]
    fn an_outgoing_message_carries_its_header_and_annotations_before_the_bare_message() {
        let message = Message::decode(&client_payload()).unwrap();
        let mut annotations = OrderedMap::new();
        annotations.insert(
            OwnedKey::Symbol(Symbol::from("x-opt-sequence-number")),
            Value::Long(1),
        );
        let outgoing = Outgoing::new(
            Header {
                delivery_count: 0,
                ..Header::default()
            },
            message.bare().to_vec(),
        )
        .with_annotations(MessageAnnotations(annotations));
        let payload = outgoing.encode().unwrap();
        let redelivered = Message::decode(&payload).unwrap();
        assert_eq!(redelivered.bare(), message.bare());
        assert_eq!(redelivered.annotations, outgoing.annotations);
        assert_eq!(&payload[..16], &*encoding::header(false, 4, None, false, 0));
    }
}
