//! Communication Services resources and their access keys. A resource exists only after a
//! management call creates it, and creating it generates two keys from the operating system's
//! random source. Nothing configures a resource or a key at startup, and no key is built in.
//!
//! In Azure, a Communication Services resource and the sender addresses of its linked email
//! domains are Azure Resource Manager resources, and `listKeys` returns its keys. Azure Double
//! doesn't emulate those resources, so the management operation creates the resource with its
//! sender addresses and returns its keys and connection strings, in the shape `listKeys` names
//! them.
//!
//! A Microsoft Entra caller also needs permission on the resource: the
//! [authentication reference](https://learn.microsoft.com/en-us/rest/api/communication/authentication)
//! has a caller's application granted the `acs.email.write` permission before it sends email with
//! an access token. In Azure that permission comes from a role assignment on the resource.
//! Azure Double doesn't emulate role assignments, so a management operation grants a user or
//! service principal, by object ID, permission to send email on one resource.

use std::sync::Arc;

use azure_double_guid::Guid;
use azure_double_mail::{MailError, Mailbox};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::serde_json::{Map, Value};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply, secret,
};
use azure_double_state::{Precondition, Store};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::HOST;

/// The first path segment, after the management prefix, of the resource operations.
pub(crate) const ROOT: &str = "communication-services";

const CREATE: &str = "communication-resource-create";

const GRANT: &str = "communication-resource-grant";

/// The operations that keep no version: a create only creates, and a grant only adds a grant, so
/// granting twice is the same as granting once.
pub(crate) const UNVERSIONED: &[&str] = &[CREATE, GRANT];

/// The bytes in each generated key: 512 bits.
const KEY_BYTES: usize = 64;

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The resource's name: 1 to 63 lowercase letters, digits, and hyphens, such as contoso-email. It doesn't start or end with a hyphen.",
};

const SENDERS: Field = Field {
    name: "senders",
    kind: Kind::Text,
    required: true,
    summary: "The sender addresses the resource can send from, separated by commas, such as donotreply@contoso.example.",
};

const PRINCIPAL: Field = Field {
    name: "principal",
    kind: Kind::Text,
    required: true,
    summary: "The object ID of the user or service principal that may send email on the resource with a Microsoft Entra access token: the oid claim of its tokens, such as 00000000-0000-0000-0000-000000000000.",
};

const OUTPUT: &[Field] = &[
    Field {
        name: "name",
        kind: Kind::Text,
        required: true,
        summary: "The resource's name.",
    },
    Field {
        name: "endpoint",
        kind: Kind::Text,
        required: true,
        summary: "The resource's endpoint on the Communication Services email listener.",
    },
    Field {
        name: "senders",
        kind: Kind::List,
        required: true,
        summary: "A JSON array of the sender addresses the resource can send from.",
    },
    Field {
        name: "primaryKey",
        kind: Kind::Text,
        required: true,
        summary: "The first access key, in Base64.",
    },
    Field {
        name: "secondaryKey",
        kind: Kind::Text,
        required: true,
        summary: "The second access key, in Base64.",
    },
    Field {
        name: "primaryConnectionString",
        kind: Kind::Text,
        required: true,
        summary: "The connection string with the endpoint and the first access key.",
    },
    Field {
        name: "secondaryConnectionString",
        kind: Kind::Text,
        required: true,
        summary: "The connection string with the endpoint and the second access key.",
    },
];

/// The resource management operations.
pub(crate) fn operations() -> Vec<Operation> {
    vec![
        Operation {
            id: CREATE,
            summary: "Create a Communication Services resource with its sender addresses, and return its access keys and connection strings.",
            noun: "communication resource",
            verb: "create",
            method: Method::POST,
            path: "/communication-services/resources/{name}",
            input: &[NAME, SENDERS],
            output: Output::Item(OUTPUT),
        },
        Operation {
            id: GRANT,
            summary: "Grant a user or service principal permission to send email on a Communication Services resource with a Microsoft Entra access token.",
            noun: "communication resource",
            verb: "grant",
            method: Method::POST,
            path: "/communication-services/resources/{name}/grants/{principal}",
            input: &[NAME, PRINCIPAL],
            output: Output::Nothing,
        },
    ]
}

/// One Communication Services resource.
#[derive(Debug, Clone)]
pub(crate) struct Resource {
    /// The resource's name, which is the first segment of its endpoint's path.
    pub(crate) name: String,
    /// The addresses a message can name as its sender, as the create call gave them.
    pub(crate) senders: Vec<String>,
    /// The two access keys.
    pub(crate) keys: [Vec<u8>; 2],
    /// The object IDs of the users and service principals granted permission to send email with a
    /// Microsoft Entra access token, in lowercase.
    pub(crate) grants: Vec<String>,
}

impl Resource {
    /// Whether the resource can send from `address`, compared without regard to ASCII case.
    pub(crate) fn sends_from(&self, address: &str) -> bool {
        self.senders
            .iter()
            .any(|sender| sender.eq_ignore_ascii_case(address.trim()))
    }

    /// Whether the user or service principal with the object ID `object` may send email. Object
    /// IDs are GUIDs, so a grant matches in any letter case.
    pub(crate) fn grants(&self, object: &str) -> bool {
        self.grants
            .iter()
            .any(|granted| granted.eq_ignore_ascii_case(object))
    }
}

/// The resources, by name, and the mailbox their messages go to.
pub(crate) struct Resources {
    store: Store<Resource>,
    mailbox: Mailbox,
}

impl Resources {
    /// No resources, sending to `mailbox`.
    pub(crate) fn new(mailbox: Mailbox) -> Self {
        Self {
            store: Store::new(),
            mailbox,
        }
    }

    /// Why the mailbox refuses `address` as an email address, or `None` when it takes it. The
    /// mailbox checks an address before it reads an inbox, so reading a message from the inbox
    /// `address` gives the same answer as a delivery from it would, and changes nothing.
    fn refused_address(&self, address: &str) -> Option<MailError> {
        match self.mailbox.get(address, 0) {
            Err(refused @ MailError::InvalidAddress { .. }) => Some(refused),
            _ => None,
        }
    }

    /// The resource named `name`.
    pub(crate) fn get(&self, name: &str) -> Option<Arc<Resource>> {
        self.store.get(name).map(|entry| entry.value)
    }

    /// Runs a resource management operation.
    pub(crate) fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == GRANT {
            return self.grant(call);
        }
        let name = call.text("name").unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(format!(
                "'{name}' isn't a resource name. Use 1 to 63 lowercase letters, digits, and hyphens that don't start or end with a hyphen, such as contoso-email."
            )));
        }
        let senders: Vec<String> = call
            .text("senders")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|sender| !sender.is_empty())
            .map(str::to_owned)
            .collect();
        if let Some(refused) = senders
            .iter()
            .find_map(|sender| self.refused_address(sender))
        {
            return Err(ManagementError::invalid_input(refused.to_string()));
        }
        if senders.is_empty() {
            return Err(ManagementError::invalid_input(
                "Give at least one sender address, such as donotreply@contoso.example.",
            ));
        }
        let Some(origin) = call.origins.get(HOST) else {
            return Err(ManagementError::new(
                StatusCode::CONFLICT,
                "ListenerNotRunning",
                "The Communication Services email listener isn't running, so a resource would have no endpoint. Start Azure Double with --communication-email-port or --communication-email-origin.",
            ));
        };
        let keys = [generate()?, generate()?];
        let resource = Resource {
            name: name.to_owned(),
            senders,
            keys,
            grants: Vec::new(),
        };
        let fields = record(&resource, origin);
        if self
            .store
            .put(name, resource, Precondition::Absent)
            .is_err()
        {
            return Err(ManagementError::new(
                StatusCode::CONFLICT,
                "ResourceExists",
                format!(
                    "A Communication Services resource is already named '{name}'. Choose another name."
                ),
            ));
        }
        Ok(Reply::Item(Record {
            fields,
            version: None,
        }))
    }

    /// Grants the principal the call names permission to send email on the resource it names.
    fn grant(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let name = call.text("name").unwrap_or_default();
        let principal = call.text("principal").unwrap_or_default().trim();
        if principal.parse::<Guid>().is_err() {
            return Err(ManagementError::invalid_input(format!(
                "'{principal}' isn't an object ID. Give the user's or service principal's object ID, a GUID such as 00000000-0000-0000-0000-000000000000."
            )));
        }
        let principal = principal.to_ascii_lowercase();
        loop {
            let Some(current) = self.store.get(name) else {
                return Err(ManagementError::not_found(format!(
                    "No Communication Services resource is named '{name}'. Create it with 'azure-double communication resource create'."
                )));
            };
            if current.value.grants(&principal) {
                return Ok(Reply::Nothing);
            }
            let mut resource = Resource::clone(&current.value);
            resource.grants.push(principal.clone());
            // Another write between the read and this one fails the precondition, and the grant
            // is added again to what that write stored.
            if self
                .store
                .put(name, resource, Precondition::Matches(current.version))
                .is_ok()
            {
                return Ok(Reply::Nothing);
            }
        }
    }
}

/// The reply fields of `resource`, whose endpoint is under `origin`.
fn record(resource: &Resource, origin: &str) -> Map<String, Value> {
    let endpoint = format!("{origin}{}", resource.name);
    let [primary, secondary] =
        [&resource.keys[0], &resource.keys[1]].map(|key| STANDARD.encode(key));
    // The released client appends each operation's path to the endpoint's path, so the endpoint
    // ends without a `/` and a request reaches `/<resource>/emails:send`.
    let connection = |key: &str| format!("endpoint={endpoint};accesskey={key}");
    let mut fields = Map::new();
    fields.insert("name".to_owned(), Value::from(resource.name.clone()));
    fields.insert(
        "primaryConnectionString".to_owned(),
        Value::from(connection(&primary)),
    );
    fields.insert(
        "secondaryConnectionString".to_owned(),
        Value::from(connection(&secondary)),
    );
    fields.insert("endpoint".to_owned(), Value::from(endpoint));
    fields.insert("senders".to_owned(), Value::from(resource.senders.clone()));
    fields.insert("primaryKey".to_owned(), Value::from(primary));
    fields.insert("secondaryKey".to_owned(), Value::from(secondary));
    fields
}

fn generate() -> Result<Vec<u8>, ManagementError> {
    secret::bytes::<KEY_BYTES>()
        .map(|key| key.to_vec())
        .map_err(|failure| {
            ManagementError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "RandomSourceFailed",
                format!("The operating system's random source failed: {failure}. Try again."),
            )
        })
}

fn valid_name(name: &str) -> bool {
    (1..=63).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}
