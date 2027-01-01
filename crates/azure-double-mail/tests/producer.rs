//! Stand-in producers: two providers that send mail through a [`Mailbox`] they hold, with no
//! change to the provider contract. These tests are in-process composition evidence: they show
//! that a provider and the mailbox work together in one process. They cover no Azure service, no
//! packaged emulator, and no released client.
//!
//! `Monitor` stands in for an alerting emulator and `Expiry` for a secrets emulator, and neither
//! is the emulator it stands in for. Each one is an ordinary [`Provider`] with a route of its own,
//! and each one's only link to the mail system is the `Mailbox` it holds. To send mail from
//! another emulator, give its constructor a `Mailbox` clone and call [`Mailbox::deliver`] where
//! the emulator has something to tell a person. The caller of `deliver` chooses how to handle a
//! `MailError`. The `Mail` provider, which serves the same mailbox through the management
//! operations, is the reader here, as the `azure-double mail` commands are in an instance that
//! serves it.

use std::time::{Duration, UNIX_EPOCH};

use azure_double_ambient::ServiceClock;
use azure_double_mail::{Draft, Mail, Mailbox};
use azure_double_provider::http::{self, Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Gate, Manage, Origins, Provider, Reply, Request, Response, Route, routes,
};
use serde_json::{Map, Value, json};

const ALEX: &str = "alex.lee@contoso.example";
const BLAIR: &str = "blair.ng@contoso.example";
const SENDER: &str = "azure-noreply@contoso.example";

/// 2025-03-01T09:00:00Z, when the clock starts.
const MARCH_1: u64 = 1_740_819_600;

routes! {
    /// A request that [`Monitor`] answers.
    enum MonitorRoute<'a> on ResourceManager {
        #[route(POST, "/alerts/{rule}/fire")]
        Fire { rule } = "fire-alert",
    }
}

/// An alerting emulator. Firing a rule sends the rule's action group a message.
struct Monitor {
    mailbox: Mailbox,
    action_group: Vec<String>,
}

impl Monitor {
    fn new(mailbox: Mailbox, action_group: &[&str]) -> Self {
        Self {
            mailbox,
            action_group: action_group
                .iter()
                .map(|&address| address.to_owned())
                .collect(),
        }
    }
}

impl Provider for Monitor {
    fn routes(&self) -> Vec<Route> {
        MonitorRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let MonitorRoute::Fire { rule } = MonitorRoute::of(call).expect("the monitor's route");
        let mut draft = Draft::new(
            "monitor",
            SENDER,
            format!("Alert fired: {rule}"),
            format!("The alert rule {rule} fired, and its action group is notified."),
        )
        .related(format!("/alerts/{rule}"));
        for address in &self.action_group {
            draft = draft.to(address);
        }
        match self.mailbox.deliver(draft) {
            Ok(deliveries) => reply(
                StatusCode::ACCEPTED,
                &json!({ "delivered": deliveries.len() }),
            ),
            Err(error) => reply(
                StatusCode::BAD_REQUEST,
                &json!({ "error": { "code": "InvalidActionGroup", "message": error.to_string() } }),
            ),
        }
    }
}

routes! {
    /// A request that [`Expiry`] answers.
    enum ExpiryRoute<'a> on KeyVault {
        #[route(POST, "/secrets/{name}/expiring")]
        Notice { name } = "notice-expiry",
    }
}

/// A secrets emulator. Noticing that a secret is about to expire sends its owner a message.
struct Expiry {
    mailbox: Mailbox,
    owner: String,
}

impl Expiry {
    fn new(mailbox: Mailbox, owner: &str) -> Self {
        Self {
            mailbox,
            owner: owner.to_owned(),
        }
    }
}

impl Provider for Expiry {
    fn routes(&self) -> Vec<Route> {
        ExpiryRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let ExpiryRoute::Notice { name } = ExpiryRoute::of(call).expect("the expiry route");
        let draft = Draft::new(
            "expiry",
            SENDER,
            format!("Secret expiring: {name}"),
            format!("The secret {name} is about to expire. Set a new value before it does."),
        )
        .to(&self.owner)
        .related(format!("/secrets/{name}"));
        match self.mailbox.deliver(draft) {
            Ok(deliveries) => reply(
                StatusCode::ACCEPTED,
                &json!({ "delivered": deliveries.len() }),
            ),
            Err(error) => reply(
                StatusCode::BAD_REQUEST,
                &json!({ "error": { "code": "InvalidOwner", "message": error.to_string() } }),
            ),
        }
    }
}

fn reply(status: StatusCode, body: &Value) -> Response {
    http::Response::builder()
        .status(status)
        .body(Bytes::from(body.to_string()))
        .expect("a response")
}

/// Sends a `POST` to a route of `provider`, the way the server does once a route matches.
fn post(provider: &dyn Provider, route: &'static str, name: &'static str, value: &str) -> Response {
    let request: Request = http::Request::builder()
        .method(Method::POST)
        .uri("/")
        .body(Bytes::new())
        .expect("a request");
    provider.handle(&Call::new(
        route,
        &[(name, value.to_owned())],
        &request,
        &Origins::default(),
        &Gate::standard(),
    ))
}

fn body(response: &Response) -> Value {
    serde_json::from_slice(response.body()).expect("a JSON body")
}

/// A mailbox on a stopped clock, and the `Mail` provider that serves it.
fn mail_system() -> (Mailbox, Mail) {
    let clock = ServiceClock::new();
    clock.stop(None).expect("the clock stops");
    clock
        .set(UNIX_EPOCH + Duration::from_secs(MARCH_1), None)
        .expect("the clock is set");
    let mailbox = Mailbox::with_clock(clock);
    let mail = Mail::new(mailbox.clone());
    (mailbox, mail)
}

/// What the reader sees: the items a `Mail` operation lists, as the management API returns them.
fn list(mail: &Mail, address: &str) -> Vec<Value> {
    let input = json!({ "address": address });
    let reply = mail
        .manage(&Manage {
            operation: "mail-list",
            input: input.as_object().expect("an object"),
            if_match: None,
            origins: &Origins::default(),
        })
        .expect("mail list succeeds");
    match reply {
        Reply::List(records) => records
            .into_iter()
            .map(|record| Value::Object(record.fields))
            .collect(),
        other => panic!("mail list lists: {other:?}"),
    }
}

fn addresses(mail: &Mail) -> Vec<Value> {
    let input = Map::new();
    let reply = mail
        .manage(&Manage {
            operation: "mail-address-list",
            input: &input,
            if_match: None,
            origins: &Origins::default(),
        })
        .expect("mail address list succeeds");
    match reply {
        Reply::List(records) => records
            .into_iter()
            .map(|record| Value::Object(record.fields))
            .collect(),
        other => panic!("mail address list lists: {other:?}"),
    }
}

#[test]
fn an_emulator_with_a_mailbox_sends_mail_to_its_action_group() {
    let (mailbox, mail) = mail_system();
    let monitor = Monitor::new(mailbox, &[ALEX, BLAIR]);

    let response = post(&monitor, "fire-alert", "rule", "high-cpu");

    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(body(&response), json!({ "delivered": 2 }));
    for address in [ALEX, BLAIR] {
        let inbox = list(&mail, address);
        assert_eq!(inbox.len(), 1, "{address} has the alert");
        assert_eq!(inbox[0]["subject"], "Alert fired: high-cpu");
        assert_eq!(inbox[0]["from"], SENDER);
        assert_eq!(inbox[0]["source"], "monitor");
        assert_eq!(inbox[0]["related"], "/alerts/high-cpu");
        assert_eq!(inbox[0]["receivedAt"], "2025-03-01T09:00:00Z");
        assert_eq!(inbox[0]["read"], false);
    }
}

#[test]
fn emulators_that_share_a_mailbox_share_its_inboxes() {
    let (mailbox, mail) = mail_system();
    let monitor = Monitor::new(mailbox.clone(), &[ALEX]);
    let expiry = Expiry::new(mailbox, ALEX);

    let fired = post(&monitor, "fire-alert", "rule", "high-cpu");
    let noticed = post(&expiry, "notice-expiry", "name", "db-password");

    assert_eq!(fired.status(), StatusCode::ACCEPTED);
    assert_eq!(noticed.status(), StatusCode::ACCEPTED);
    let inbox = list(&mail, ALEX);
    let sources: Vec<&str> = inbox
        .iter()
        .map(|message| message["source"].as_str().expect("a source"))
        .collect();
    assert_eq!(sources, ["expiry", "monitor"], "newest first");
    assert_eq!(inbox[0]["subject"], "Secret expiring: db-password");
    assert_eq!(
        addresses(&mail),
        [json!({ "address": ALEX, "messages": 2, "unread": 2 })]
    );
}

#[test]
fn an_action_group_the_mailbox_refuses_gets_the_reason_and_no_mail() {
    let (mailbox, mail) = mail_system();
    let monitor = Monitor::new(mailbox, &[ALEX, "blair"]);

    let response = post(&monitor, "fire-alert", "rule", "high-cpu");

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let reply = body(&response);
    assert_eq!(reply["error"]["code"], "InvalidActionGroup");
    assert!(
        reply["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("'blair' isn't an email address: it has no '@'"),
        "{reply}"
    );
    assert_eq!(
        addresses(&mail),
        Vec::<Value>::new(),
        "nothing was delivered"
    );
}
