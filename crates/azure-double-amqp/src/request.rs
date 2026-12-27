//! Requests and responses on a request-response node, such as an entity's `$management` node, the
//! way [AMQP request/response messaging](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-request-response)
//! describes them: a client sends a request on a link to the node, names the target address of its
//! own link from the node as the request's reply-to, and gets the response on that link, with the
//! request's message ID as its correlation ID and an HTTP status code as `statusCode`, or as
//! `status-code` from a service that sends [`StatusNames::Hyphenated`].

use fe2o3_amqp_types::messaging::{ApplicationProperties, Header, Properties};
use fe2o3_amqp_types::primitives::{OrderedMap, SimpleValue, Symbol};
use serde_amqp::Value;

use crate::message::{Message, Outgoing};

/// The name of an entity's management node, the last segment of its address.
const NODE: &str = "$management";

/// Whether `address` is a request-response node: `$management`, or an entity's, such as
/// `queue/$management`. Letter case and slashes around the address don't matter.
pub(crate) fn is_node(address: &str) -> bool {
    path(address)
        .rsplit('/')
        .next()
        .is_some_and(|last| last.eq_ignore_ascii_case(NODE))
}

/// Whether two links reach the same node: the paths of their addresses are equal, whatever their
/// letter case and the slashes around them.
pub(crate) fn same_node(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => path(left).eq_ignore_ascii_case(path(right)),
        _ => left == right,
    }
}

/// The path of `address`, which may be a URL, without the slashes around it.
fn path(address: &str) -> &str {
    address
        .split_once("://")
        .map_or(address, |(_, rest)| {
            rest.split_once('/').map_or("", |(_, path)| path)
        })
        .trim_matches('/')
}

/// The names of the application properties that carry a response's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusNames {
    /// `statusCode`, `statusDescription`, and `errorCondition`, as Service Bus sends them.
    CamelCase,
    /// `status-code`, `status-description`, and `error-condition`, the names that the released
    /// .NET client of Event Hubs reads, in `AmqpResponse.cs` of
    /// [Azure.Messaging.EventHubs](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/src/Amqp/AmqpResponse.cs#L14-L22).
    Hyphenated,
}

impl StatusNames {
    /// The names of the status code, the description, and the condition.
    const fn all(self) -> [&'static str; 3] {
        match self {
            Self::CamelCase => ["statusCode", "statusDescription", "errorCondition"],
            Self::Hyphenated => ["status-code", "status-description", "error-condition"],
        }
    }
}

/// A request-response node's answer to a request.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Response {
    /// The names under which the response sends its code, description, and condition.
    pub names: StatusNames,
    /// The status code, an HTTP one, which is sent as an int.
    pub code: i32,
    /// The description of the status, when there is one.
    pub description: Option<String>,
    /// The error condition, a symbol such as `com.microsoft:message-not-found`, when there is one.
    /// The released .NET client of Service Bus reads it as `errorCondition` to choose the error it
    /// reports for a failed request, in `AmqpExceptionHelper.cs` of
    /// [Azure.Messaging.ServiceBus](https://github.com/Azure/azure-sdk-for-net/blob/4e4c19469fe598b9f28a73d065514106985e7560/sdk/servicebus/Azure.Messaging.ServiceBus/src/Amqp/AmqpExceptionHelper.cs).
    pub condition: Option<String>,
    /// The body: one AMQP value, usually a map, or null when the response has none.
    pub body: Value,
}

impl Response {
    /// A response with `code` and `body`, without a description, that sends its status under
    /// [`StatusNames::CamelCase`].
    #[must_use]
    pub const fn new(code: i32, body: Value) -> Self {
        Self {
            names: StatusNames::CamelCase,
            code,
            description: None,
            condition: None,
            body,
        }
    }

    /// Sends the status under `names`.
    #[must_use]
    pub const fn with_names(mut self, names: StatusNames) -> Self {
        self.names = names;
        self
    }

    /// Adds `description` as the description of the status.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Adds `condition` as the error condition.
    #[must_use]
    pub fn with_condition(mut self, condition: impl Into<String>) -> Self {
        self.condition = Some(condition.into());
        self
    }
}

/// The reply to `request` with `response`, correlated by the request's message ID and addressed to
/// its reply-to.
///
/// # Errors
///
/// The encoder's error when the response's body can't be encoded.
pub(crate) fn reply(request: &Message, response: &Response) -> Result<Outgoing, serde_amqp::Error> {
    let request_properties = request.properties.clone().unwrap_or_default();
    let properties = Properties {
        correlation_id: request_properties.message_id,
        to: request_properties.reply_to,
        ..Properties::default()
    };
    let [code, description_name, condition_name] = response.names.all();
    let mut application = OrderedMap::new();
    application.insert(code.to_owned(), SimpleValue::Int(response.code));
    if let Some(description) = &response.description {
        application.insert(
            description_name.to_owned(),
            SimpleValue::String(description.clone()),
        );
    }
    if let Some(condition) = &response.condition {
        application.insert(
            condition_name.to_owned(),
            SimpleValue::Symbol(Symbol::from(condition.as_str())),
        );
    }
    let bare = Outgoing::bare(
        &properties,
        &ApplicationProperties(application),
        &response.body,
    )?;
    Ok(Outgoing::new(Header::default(), bare))
}

#[cfg(test)]
mod tests {
    use fe2o3_amqp_types::messaging::{AmqpValue, MessageId};
    use fe2o3_amqp_types::primitives::Uuid;

    use super::*;

    #[test]
    fn a_management_address_is_a_request_response_node() {
        for address in [
            "$management",
            "q/$management",
            "amqps://ns.example/q/$management",
            "q/$Management",
            "q/$management/",
            "/Q/$MANAGEMENT/",
        ] {
            assert!(is_node(address), "{address}");
        }
        for address in [
            "q",
            "q$management",
            "$management/q",
            "$cbs",
            "",
            "é$management",
        ] {
            assert!(!is_node(address), "{address}");
        }
    }

    #[test]
    fn two_addresses_of_one_node_match() {
        let same = |left, right| same_node(Some(left), Some(right));
        assert!(same("q/$management", "amqps://ns.example/Q/$Management/"));
        assert!(!same("q/$management", "other/$management"));
        assert!(!same_node(Some("q/$management"), None));
        assert!(same_node(None, None));
    }

    /// A renew-lock request as the request-response guide's message-renew-lock section gives it:
    /// the operation as an application property, and the lock tokens in a map body.
    #[test]
    fn a_response_is_correlated_with_its_request_and_carries_its_status() {
        let properties = Properties {
            message_id: Some(MessageId::String("request-1".to_owned())),
            reply_to: Some("q-reply".to_owned()),
            ..Properties::default()
        };
        let mut application = OrderedMap::new();
        application.insert(
            "operation".to_owned(),
            SimpleValue::String("com.microsoft:renew-lock".to_owned()),
        );
        let mut body = OrderedMap::new();
        body.insert(
            Value::String("lock-tokens".to_owned()),
            Value::Array(vec![Value::Uuid(Uuid::from([0x5a; 16]))].into()),
        );
        let mut payload = serde_amqp::to_vec(&properties).unwrap();
        payload.extend(serde_amqp::to_vec(&ApplicationProperties(application)).unwrap());
        payload.extend(serde_amqp::to_vec(&AmqpValue(Value::Map(body))).unwrap());
        let request = Message::decode(&payload).unwrap();
        assert_eq!(request.operation(), Some("com.microsoft:renew-lock"));
        let Some(Value::Map(map)) = request.value() else {
            panic!("a map body")
        };
        assert!(map.contains_key(&Value::String("lock-tokens".to_owned())));

        let response = Response::new(200, Value::Map(OrderedMap::new())).with_description("OK");
        let reply = reply(&request, &response).unwrap();
        let decoded = Message::decode(&reply.encode().unwrap()).unwrap();
        let reply_properties = decoded.properties.as_ref().unwrap();
        assert_eq!(
            reply_properties.correlation_id,
            Some(MessageId::String("request-1".to_owned()))
        );
        assert_eq!(reply_properties.to.as_deref(), Some("q-reply"));
        let status = decoded.application_properties.as_ref().unwrap();
        assert_eq!(status.0.get("statusCode"), Some(&SimpleValue::Int(200)));
        assert_eq!(
            status.0.get("statusDescription"),
            Some(&SimpleValue::String("OK".to_owned()))
        );
        assert_eq!(decoded.value(), Some(&Value::Map(OrderedMap::new())));
    }

    /// A request with default properties and a null value body.
    fn empty_request() -> Message {
        let mut payload = serde_amqp::to_vec(&Properties::default()).unwrap();
        payload.extend(serde_amqp::to_vec(&AmqpValue(Value::Null)).unwrap());
        Message::decode(&payload).unwrap()
    }

    #[test]
    fn a_response_without_a_condition_writes_no_error_condition() {
        let request = empty_request();
        let reply = reply(&request, &Response::new(200, Value::Null)).unwrap();
        let decoded = Message::decode(&reply.encode().unwrap()).unwrap();
        let status = decoded.application_properties.as_ref().unwrap();
        assert_eq!(status.0.len(), 1);
        assert!(status.0.get("errorCondition").is_none());
    }

    /// The condition travels as the `errorCondition` application property with the symbol
    /// constructor (0xa3), as the released .NET client reads it.
    #[test]
    fn a_response_writes_its_condition_as_an_error_condition_symbol() {
        let request = empty_request();
        let response =
            Response::new(404, Value::Null).with_condition("com.microsoft:message-not-found");
        let bytes = reply(&request, &response).unwrap().encode().unwrap();
        let condition = b"com.microsoft:message-not-found";
        let mut expected = vec![0xa1, 14];
        expected.extend_from_slice(b"errorCondition");
        expected.extend_from_slice(&[0xa3, u8::try_from(condition.len()).unwrap()]);
        expected.extend_from_slice(condition);
        assert!(
            bytes
                .windows(expected.len())
                .any(|window| window == expected),
            "{bytes:02x?}"
        );
        let decoded = Message::decode(&bytes).unwrap();
        let status = decoded.application_properties.as_ref().unwrap();
        assert_eq!(
            status.0.get("errorCondition"),
            Some(&SimpleValue::Symbol(Symbol::from(
                "com.microsoft:message-not-found"
            )))
        );
        assert_eq!(status.0.get("statusCode"), Some(&SimpleValue::Int(404)));
    }

    #[test]
    fn a_response_sends_its_status_only_under_the_names_it_chooses() {
        let camel_case = ["statusCode", "statusDescription", "errorCondition"];
        let hyphenated = ["status-code", "status-description", "error-condition"];
        let response = Response::new(404, Value::Null)
            .with_description("Missing")
            .with_condition("service:condition");
        assert_eq!(response.names, StatusNames::CamelCase);
        for (response, names) in [
            (response.clone(), camel_case),
            (response.with_names(StatusNames::Hyphenated), hyphenated),
        ] {
            let bytes = reply(&empty_request(), &response).unwrap().encode();
            let sent = Message::decode(&bytes.unwrap()).unwrap();
            let sent = sent.application_properties.unwrap().0;
            assert_eq!(sent.len(), names.len(), "{sent:?}");
            assert_eq!(
                names.map(|name| sent.get(name).cloned()),
                [
                    Some(SimpleValue::Int(404)),
                    Some(SimpleValue::String("Missing".to_owned())),
                    Some(SimpleValue::Symbol(Symbol::from("service:condition"))),
                ]
            );
        }
    }
}
