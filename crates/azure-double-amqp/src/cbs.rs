//! Claims-based authorization on the `$cbs` node, as the Service Bus AMQP protocol guide describes
//! it: a client puts a token for an audience, and the node replies with a status code.

use fe2o3_amqp_types::messaging::{ApplicationProperties, Properties};
use fe2o3_amqp_types::primitives::{OrderedMap, SimpleValue, Timestamp};
use serde_amqp::Value;

use crate::message::{Message, Outgoing};

/// The address of the claims-based authorization node.
pub(crate) const NODE: &str = "$cbs";

/// A token that a client put on the `$cbs` node.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PutToken {
    /// The `name` application property: the audience the token is for.
    pub audience: String,
    /// The `type` application property, such as `servicebus.windows.net:sastoken` or `jwt`.
    pub token_type: String,
    /// The message body: the token.
    pub token: String,
    /// The `expiration` application property, when the client sent one.
    pub expiration: Option<Timestamp>,
}

/// The `$cbs` node's answer to a put-token request.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Status {
    /// The `status-code` application property: an HTTP status code.
    pub code: i32,
    /// The `status-description` application property, when there is one.
    pub description: Option<String>,
}

impl Status {
    /// A status with `code` and `description`.
    #[must_use]
    pub fn new(code: i32, description: impl Into<String>) -> Self {
        Self {
            code,
            description: Some(description.into()),
        }
    }
}

fn text<'a>(properties: &'a ApplicationProperties, name: &str) -> Option<&'a str> {
    match properties.0.get(name)? {
        SimpleValue::String(value) | SimpleValue::Symbol(serde_amqp::primitives::Symbol(value)) => {
            Some(value)
        }
        _ => None,
    }
}

/// Why a request on the `$cbs` node isn't a put-token request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The request names an operation that the crate doesn't serve.
    Operation(String),
    /// The request lacks something that a put-token request has.
    Malformed(&'static str),
}

/// Reads a put-token request.
pub(crate) fn put_token(message: &Message) -> Result<PutToken, Refusal> {
    let properties = message
        .application_properties
        .as_ref()
        .ok_or(Refusal::Malformed(
            "The request has no application properties.",
        ))?;
    match text(properties, "operation") {
        Some("put-token") => {}
        Some(other) => return Err(Refusal::Operation(other.to_owned())),
        None => {
            return Err(Refusal::Malformed(
                "The request has no operation application property.",
            ));
        }
    }
    let token_type = text(properties, "type").ok_or(Refusal::Malformed(
        "The request has no type application property.",
    ))?;
    let audience = text(properties, "name").ok_or(Refusal::Malformed(
        "The request has no name application property.",
    ))?;
    let token = match message.value() {
        Some(Value::String(token)) => token.clone(),
        _ => {
            return Err(Refusal::Malformed("The request body isn't a token string."));
        }
    };
    let expiration = match properties.0.get("expiration") {
        Some(SimpleValue::Timestamp(expiration)) => Some(expiration.clone()),
        _ => None,
    };
    Ok(PutToken {
        audience: audience.to_owned(),
        token_type: token_type.to_owned(),
        token,
        expiration,
    })
}

/// The reply to `request`, with `status`, correlated by the request's message ID.
pub(crate) fn reply(request: &Message, status: &Status) -> Outgoing {
    let request_properties = request.properties.clone().unwrap_or_default();
    let properties = Properties {
        correlation_id: request_properties.message_id,
        to: request_properties.reply_to,
        ..Properties::default()
    };
    let mut application = OrderedMap::new();
    application.insert("status-code".to_owned(), SimpleValue::Int(status.code));
    if let Some(description) = &status.description {
        application.insert(
            "status-description".to_owned(),
            SimpleValue::String(description.clone()),
        );
    }
    let bare = Outgoing::bare(
        &properties,
        &ApplicationProperties(application),
        &Value::Null,
    )
    .expect("properties, strings, and integers always encode");
    Outgoing::new(fe2o3_amqp_types::messaging::Header::default(), bare)
}

#[cfg(test)]
mod tests {
    use fe2o3_amqp_types::messaging::{AmqpValue, MessageId};

    use super::*;

    fn request(operation: &str) -> Message {
        let properties = Properties {
            message_id: Some(MessageId::Ulong(7)),
            reply_to: Some("cbs-reply".to_owned()),
            ..Properties::default()
        };
        let mut application = OrderedMap::new();
        application.insert(
            "operation".to_owned(),
            SimpleValue::String(operation.to_owned()),
        );
        application.insert(
            "type".to_owned(),
            SimpleValue::String("servicebus.windows.net:sastoken".to_owned()),
        );
        application.insert(
            "name".to_owned(),
            SimpleValue::String("sb://ns.example/q".to_owned()),
        );
        let mut payload = serde_amqp::to_vec(&properties).unwrap();
        payload.extend(serde_amqp::to_vec(&ApplicationProperties(application)).unwrap());
        payload.extend(
            serde_amqp::to_vec(&AmqpValue("SharedAccessSignature sr=x".to_owned())).unwrap(),
        );
        Message::decode(&payload).unwrap()
    }

    #[test]
    fn a_put_token_request_names_the_audience_type_and_token() {
        let token = put_token(&request("put-token")).unwrap();
        assert_eq!(token.audience, "sb://ns.example/q");
        assert_eq!(token.token_type, "servicebus.windows.net:sastoken");
        assert_eq!(token.token, "SharedAccessSignature sr=x");
        assert_eq!(token.expiration, None);
    }

    #[test]
    fn another_operation_is_refused_by_name() {
        assert_eq!(
            put_token(&request("delete-token")),
            Err(Refusal::Operation("delete-token".to_owned()))
        );
    }

    #[test]
    fn a_request_without_a_type_is_malformed() {
        let mut request = request("put-token");
        let properties = request.application_properties.as_mut().unwrap();
        properties.0.swap_remove("type");
        assert_eq!(
            put_token(&request),
            Err(Refusal::Malformed(
                "The request has no type application property."
            ))
        );
    }

    #[test]
    fn the_reply_correlates_with_the_request_and_carries_the_status() {
        let reply = reply(&request("put-token"), &Status::new(202, "Accepted"));
        let message = Message::decode(&reply.encode().unwrap()).unwrap();
        let properties = message.properties.unwrap();
        assert_eq!(properties.correlation_id, Some(MessageId::Ulong(7)));
        assert_eq!(properties.to.as_deref(), Some("cbs-reply"));
        let application = message.application_properties.unwrap();
        assert_eq!(
            application.0.get("status-code"),
            Some(&SimpleValue::Int(202))
        );
        assert_eq!(
            application.0.get("status-description"),
            Some(&SimpleValue::String("Accepted".to_owned()))
        );
    }
}
