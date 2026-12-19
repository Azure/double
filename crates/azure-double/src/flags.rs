//! The feature flags' management operations: `azure-double flag list`, `show`, and `set`, and the
//! `/api/management/flags` routes.
//!
//! Every Azure Double instance has one set of feature flags, which the host shares with every
//! provider that reads one, so the operations are built in rather than declared by a provider.
//! They list what `FLAGS` in `azure-double-flags` declares and change the instance's one
//! [`Flags`], so the commands, the routes, and the portal read the same flags.
//!
//! Every declared flag always exists, so a change applies without `If-Match`, as a change to the
//! service clock does. A change that sends `If-Match` applies only at that version.

use azure_double_flags::{FlagError, FlagState, Flags};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Kind, Manage, ManagementError, Operation, Output, Provider, Record, Reply,
    Response, Route,
};
use serde_json::{Map, Value};

const LIST: &str = "flag-list";
const SHOW: &str = "flag-show";
const SET: &str = "flag-set";

const NAME: Field = Field {
    name: "name",
    kind: Kind::Text,
    required: true,
    summary: "The flag's name, such as test.",
};

const DESCRIPTION: Field = Field {
    name: "description",
    kind: Kind::Text,
    required: true,
    summary: "What the flag guards.",
};

const ADDED: Field = Field {
    name: "added",
    kind: Kind::Text,
    required: true,
    summary: "The version that added the flag.",
};

const ON_BY_DEFAULT: Field = Field {
    name: "onByDefault",
    kind: Kind::Text,
    required: false,
    summary: "The version that turned the flag on by default, absent while it's off by default.",
};

const REMOVE_BY: Field = Field {
    name: "removeBy",
    kind: Kind::Text,
    required: true,
    summary: "The version by which the flag and the code it guards are removed.",
};

const ON: Field = Field {
    name: "on",
    kind: Kind::Boolean,
    required: true,
    summary: "Whether the flag is on in this instance: true or false.",
};

const FLAG: &[Field] = &[NAME, DESCRIPTION, ADDED, ON_BY_DEFAULT, REMOVE_BY, ON];

/// The feature flags' management operations.
#[derive(Debug)]
pub(crate) struct FeatureFlags {
    flags: Flags,
}

impl FeatureFlags {
    pub(crate) fn new(flags: Flags) -> Self {
        Self { flags }
    }
}

impl Provider for FeatureFlags {
    fn routes(&self) -> Vec<Route> {
        Vec::new()
    }

    /// The flags declare no routes, so the server never calls this.
    fn handle(&self, _call: &Call<'_>) -> Response {
        let mut response = Response::new(Bytes::new());
        *response.status_mut() = StatusCode::NOT_FOUND;
        response
    }

    fn management(&self) -> Vec<Operation> {
        vec![
            Operation {
                id: LIST,
                summary: "List the feature flags: what each guards, its versions, and whether it's on.",
                noun: "flag",
                verb: "list",
                method: Method::GET,
                path: "/flags",
                input: &[],
                output: Output::List(FLAG),
            },
            Operation {
                id: SHOW,
                summary: "Show one feature flag and whether it's on.",
                noun: "flag",
                verb: "show",
                method: Method::GET,
                path: "/flags/{name}",
                input: &[NAME],
                output: Output::Item(FLAG),
            },
            Operation {
                id: SET,
                summary: "Turn a feature flag on or off in this running instance.",
                noun: "flag",
                verb: "set",
                method: Method::PUT,
                path: "/flags/{name}",
                input: &[NAME, ON],
                output: Output::Item(FLAG),
            },
        ]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.operation == LIST {
            let records = self.flags.list().into_iter().map(record).collect();
            return Ok(Reply::List(records));
        }
        let name = call.text(NAME.name).unwrap_or_default();
        let state = if call.operation == SHOW {
            self.flags.get(name).ok_or(FlagError::Undeclared)
        } else {
            // SET, the only other operation. The server has checked that `on` is a Boolean.
            let on = call.boolean(ON.name).unwrap_or_default();
            self.flags.set(name, on, call.if_match)
        };
        state
            .map(|state| Reply::Item(record(state)))
            .map_err(|error| match error {
                FlagError::Undeclared => ManagementError::not_found(format!(
                    "No feature flag is named '{name}'. Run 'azure-double flag list' to see the flags."
                )),
                FlagError::Stale { current } => ManagementError::stale(
                    &format!("Feature flag '{name}'"),
                    call.if_match,
                    Some(current),
                ),
            })
    }
}

/// The flag as management operations return it. `onByDefault` appears only when the flag is on
/// by default, as a fault rule's optional fields appear only when it names them.
fn record(state: FlagState) -> Record {
    let flag = state.flag;
    let mut fields = Map::new();
    fields.insert(NAME.name.to_owned(), Value::from(flag.name));
    fields.insert(DESCRIPTION.name.to_owned(), Value::from(flag.description));
    fields.insert(ADDED.name.to_owned(), Value::from(flag.added.to_string()));
    if let Some(version) = flag.on_by_default {
        fields.insert(
            ON_BY_DEFAULT.name.to_owned(),
            Value::from(version.to_string()),
        );
    }
    fields.insert(
        REMOVE_BY.name.to_owned(),
        Value::from(flag.remove_by.to_string()),
    );
    fields.insert(ON.name.to_owned(), Value::from(state.on));
    Record {
        fields,
        version: Some(state.version),
    }
}
