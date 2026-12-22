//! Self-hosted agent pools: registration and the listener's OAuth token, as the released Azure
//! Pipelines agent 5.282.0 sends them. See
//! docs/services/azure-devops/operations.md.

mod registration;

use registration::{locations, pools};
use std::collections::BTreeMap;

use azure_double_ambient::{Randomness, ServiceClock};
use azure_double_provider::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{Call, Host, Response, Route};
use azure_double_state::{Precondition, Store};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use crate::protocol::{error, service_time};

const KEY: &str = "agents";
const POOL_ID: u64 = 1;
const TOKEN_LIFETIME: i64 = 3600;
/// The one personal access token the agent routes accept, so a real one is never taken.
const MARKER: &str = "azure-double-local";
/// How far ahead of the service clock an agent's client assertion may start.
const CLOCK_SKEW_SECONDS: i64 = 300;

/// The routes the agent calls.
pub(crate) fn routes() -> Vec<Route> {
    [
        (
            "devops.agent.connectionData",
            Method::GET,
            "/{organization}/_apis/connectionData",
        ),
        (
            "devops.agent.locations",
            Method::OPTIONS,
            "/{organization}/_apis/",
        ),
        (
            "devops.agent.token",
            Method::POST,
            "/{organization}/_apis/oauth2/token",
        ),
        (
            "devops.agent.pools",
            Method::GET,
            "/{organization}/_apis/distributedtask/pools",
        ),
        (
            "devops.agent.agents.list",
            Method::GET,
            "/{organization}/_apis/distributedtask/pools/{poolId}/agents",
        ),
        (
            "devops.agent.agents.add",
            Method::POST,
            "/{organization}/_apis/distributedtask/pools/{poolId}/agents",
        ),
    ]
    .into_iter()
    .map(|(id, method, path)| Route {
        id,
        method,
        path,
        operation: None,
        host: Host::DevOps,
    })
    .collect()
}

#[derive(Debug)]
pub(crate) struct Agents {
    store: Store<Database>,
    clock: ServiceClock,
}

#[derive(Clone, Debug)]
struct Database {
    randomness: Randomness,
    next: u64,
    organizations: BTreeMap<String, Organization>,
}

#[derive(Clone, Debug, Default)]
struct Organization {
    id: String,
    agents: BTreeMap<u64, Agent>,
    tokens: BTreeMap<String, Grant>,
}

#[derive(Clone, Debug)]
struct Agent {
    record: Value,
    client_id: String,
    modulus: Vec<u8>,
    exponent: Vec<u8>,
}

/// A token the organization issued, refused from `expires` on, in service time.
#[derive(Clone, Copy, Debug)]
struct Grant {
    expires: i64,
}

impl Grant {
    fn new(now: i64) -> Self {
        Self {
            expires: now + TOKEN_LIFETIME,
        }
    }
}

impl Database {
    fn guid(&mut self) -> String {
        self.randomness.next_guid().to_string()
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn organization(&mut self, name: &str) -> &mut Organization {
        if !self.organizations.contains_key(name) {
            let id = self.guid();
            self.organizations.insert(
                name.to_owned(),
                Organization {
                    id,
                    ..Organization::default()
                },
            );
        }
        self.organizations.get_mut(name).expect("inserted above")
    }
}

enum Caller {
    Basic,
    Token,
}

impl Agents {
    pub(crate) fn new(randomness: Randomness, clock: ServiceClock) -> Self {
        let store = Store::new();
        let _ = store.put(
            KEY,
            Database {
                randomness,
                next: 0,
                organizations: BTreeMap::new(),
            },
            Precondition::Absent,
        );
        Self { store, clock }
    }

    fn update<T>(&self, change: impl Fn(&mut Database) -> T) -> T {
        loop {
            let current = self.store.get(KEY).expect("the database is initialized");
            let mut next = (*current.value).clone();
            let out = change(&mut next);
            if self
                .store
                .put(KEY, next, Precondition::Matches(current.version))
                .is_ok()
            {
                return out;
            }
        }
    }

    fn read<T>(&self, organization: &str, view: impl FnOnce(&Organization) -> T) -> Option<T> {
        let current = self.store.get(KEY).expect("the database is initialized");
        current.value.organizations.get(organization).map(view)
    }

    /// Answers a call to one of [`routes`], or `None` when the route isn't one of them.
    pub(crate) fn handle(&self, call: &Call<'_>) -> Option<Response> {
        let route = call.route.strip_prefix("devops.agent.")?;
        let organization = call.param("organization").expect("every route captures it");
        if route == "token" {
            return Some(self.token(call, organization));
        }
        let caller = match self.caller(call, organization) {
            Ok(caller) => caller,
            Err(response) => return Some(response),
        };
        let response = match (route, caller) {
            ("connectionData", _) => self.connection_data(call, organization),
            ("locations", _) => locations(),
            ("pools", _) => pools(call),
            ("agents.list", _) => self.list_agents(call, organization),
            ("agents.add", Caller::Basic) => self.add_agent(call, organization),
            _ => forbidden(),
        };
        Some(response)
    }

    fn caller(&self, call: &Call<'_>, organization: &str) -> Result<Caller, Response> {
        let header = call
            .request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if let Some(encoded) = header.strip_prefix("Basic ") {
            let accepted = STANDARD
                .decode(encoded.trim())
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .and_then(|pair| pair.split_once(':').map(|(_, token)| token == MARKER))
                .unwrap_or(false);
            if accepted {
                return Ok(Caller::Basic);
            }
        }
        if let Some(token) = header.strip_prefix("Bearer ")
            && let Some(Some(grant)) =
                self.read(organization, |org| org.tokens.get(token.trim()).copied())
            && service_time(&self.clock).is_ok_and(|(_, now)| now < grant.expires)
        {
            return Ok(Caller::Token);
        }
        let mut response = error(
            StatusCode::UNAUTHORIZED,
            "UnauthorizedRequestException",
            "Send the fictional personal access token 'azure-double-local' with Basic authentication, or a token this organization issued. Never send a real token.",
        );
        response
            .headers_mut()
            .append(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        response.headers_mut().append(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"Azure Double\""),
        );
        Err(response)
    }
}

fn bad_request(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "InvalidRequest", message)
}

fn forbidden() -> Response {
    error(
        StatusCode::FORBIDDEN,
        "AccessDeniedException",
        "This token doesn't grant this request.",
    )
}

#[cfg(test)]
mod tests {
    use azure_double_ambient::{Randomness, ServiceClock};

    use super::Agents;

    #[test]
    fn the_same_seed_issues_different_access_tokens() {
        let token = || {
            Agents::new(Randomness::from_seed(42), ServiceClock::new())
                .grant("contoso", 0)
                .expect("the operating system has random bytes")
        };
        assert_ne!(token(), token());
    }
}
