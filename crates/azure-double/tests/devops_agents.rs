//! Agent registration on the Azure DevOps listener: the requests `config.sh` sends with a
//! personal access token, and the OAuth token the listener then gets with the key it registered.

use crate::support::authority::CertificateKey;
use crate::support::instance::{Answer, Instance, send_to};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
/// The fictional personal access token `azure-double-local`, with Basic authentication.
pub const PAT: &str = "Basic VnN0c0FnZW50OmF6dXJlLWRvdWJsZS1sb2NhbA==";
/// The instant the service clock is stopped at, and its seconds since 1970.
const ISSUED: &str = "2030-01-02T03:04:05Z";
pub const ISSUED_SECONDS: i64 = 1_893_553_445;
/// One hour after [`ISSUED`], the lifetime the token answer states.
pub const EXPIRED: &str = "2030-01-02T04:04:05Z";

/// An instance that runs the Azure DevOps listener, with the service clock stopped.
pub struct Organization {
    pub instance: Instance,
}

/// One registered agent and the key it signs its token requests with.
pub struct Agent {
    pub id: u64,
    client_id: String,
    key: CertificateKey,
}

impl Organization {
    pub fn start() -> Self {
        let instance = Instance::start(BIN, &["--devops-port", "0"]);
        instance.run_json(&["time", "stop"]);
        instance.run_json(&["time", "set", "--instant", ISSUED]);
        Self { instance }
    }

    fn port(&self) -> u16 {
        self.instance
            .endpoint("devOps")
            .trim_end_matches('/')
            .rsplit(':')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the Azure DevOps listener has a port")
    }

    /// Calls `path` under the organization `contoso` with an `Authorization` header.
    pub fn call(&self, method: &str, path: &str, authorization: &str, body: &[u8]) -> Answer {
        self.send(method, path, authorization, "application/json", body)
    }

    /// Like [`Organization::call`], with an `Accept` header of the caller's choice.
    pub fn send(
        &self,
        method: &str,
        path: &str,
        authorization: &str,
        accept: &str,
        body: &[u8],
    ) -> Answer {
        let port = self.port();
        send_to(
            "127.0.0.1",
            &format!("127.0.0.1:{port}"),
            port,
            method,
            &format!("/contoso/{path}"),
            &[
                ("Authorization", authorization),
                ("Content-Type", "application/json"),
                ("Accept", accept),
            ],
            body,
        )
    }

    /// Sends a JSON body, checks the status is 200, and returns the answer's JSON.
    pub fn json(&self, method: &str, path: &str, authorization: &str, body: &Value) -> Value {
        let answer = self.call(method, path, authorization, body.to_string().as_bytes());
        assert_eq!(answer.status, 200, "{method} {path}: {}", answer.text());
        answer.json()
    }

    pub fn register(&self, name: &str) -> Agent {
        let key = CertificateKey::generate();
        let (modulus, exponent) = key.public_components();
        let added = self.json(
            "POST",
            "_apis/distributedtask/pools/1/agents?api-version=7.1",
            PAT,
            &json!({
                "name": name,
                "version": "5.282.0",
                "authorization": {"publicKey": {
                    "modulus": STANDARD.encode(modulus),
                    "exponent": STANDARD.encode(exponent),
                }},
            }),
        );
        Agent {
            id: added["id"].as_u64().expect("an agent id"),
            client_id: added["authorization"]["clientId"]
                .as_str()
                .expect("a client id")
                .to_owned(),
            key,
        }
    }

    fn audience(&self) -> String {
        format!(
            "http://127.0.0.1:{}/contoso/_apis/oauth2/token",
            self.port()
        )
    }

    /// Claims that the organization accepts from `client_id` at [`ISSUED`].
    fn claims(&self, client_id: &str) -> Value {
        json!({"iss": client_id, "sub": client_id, "aud": self.audience(),
            "nbf": ISSUED_SECONDS, "exp": ISSUED_SECONDS + 300})
    }

    fn assertion_answer(&self, claims: &Value, key: &CertificateKey, grant: &str) -> Answer {
        self.send_assertion(&signed(claims, key), grant)
    }

    fn send_assertion(&self, assertion: &str, grant: &str) -> Answer {
        let form = format!(
            "grant_type={grant}&client_assertion_type=urn%3Aietf%3Aparams%3Aoauth%3Aclient-assertion-type%3Ajwt-bearer&client_assertion={assertion}"
        );
        self.call("POST", "_apis/oauth2/token", "", form.as_bytes())
    }

    fn token_answer(&self, client_id: &str, key: &CertificateKey, grant: &str) -> Answer {
        self.assertion_answer(&self.claims(client_id), key, grant)
    }

    /// The `Authorization` header with a listener token issued to `agent`.
    pub fn listener(&self, agent: &Agent) -> String {
        let answer = self.token_answer(&agent.client_id, &agent.key, "client_credentials");
        assert_eq!(answer.status, 200, "{}", answer.text());
        let token = answer.json();
        assert_eq!(token["expires_in"], 3600, "{token}");
        format!(
            "Bearer {}",
            token["access_token"].as_str().expect("a token")
        )
    }
}

/// The JWT with `claims` that a listener signs with `key`.
fn signed(claims: &Value, key: &CertificateKey) -> String {
    key.signed(&json!({"alg": "RS256", "typ": "JWT"}), claims)
}

// covers: azure-devops Agents_Add
// covers: azure-devops Agents_List
// covers: azure-devops Pools_Get Agent Pools
#[test]
fn an_agent_registers_in_the_default_pool() {
    let organization = Organization::start();

    let connection = organization.json("GET", "_apis/connectionData", PAT, &Value::Null);
    assert_eq!(connection["deploymentType"], "hosted", "{connection}");
    let locations = organization.json("OPTIONS", "_apis/", PAT, &Value::Null);
    let advertised: Vec<(&str, &str)> = locations["value"]
        .as_array()
        .expect("locations")
        .iter()
        .filter_map(|l| Some((l["id"].as_str()?, l["routeTemplate"].as_str()?)))
        .collect();
    for location in [
        (
            "a8c47e17-4d56-4a56-92bb-de7ea7dc65be",
            "_apis/distributedtask/pools/{poolId}",
        ),
        (
            "e298ef32-5878-4cab-993c-043836571f42",
            "_apis/distributedtask/pools/{poolId}/agents/{agentId}",
        ),
    ] {
        assert!(advertised.contains(&location), "{locations}");
    }
    let malformed = organization.call("GET", "_apis/distributedtask/pools?poolName=%ff", PAT, b"");
    assert_eq!(malformed.status, 400, "{}", malformed.text());
    let malformed = organization.call(
        "GET",
        "_apis/distributedtask/pools/1/agents?agentName=%ff",
        PAT,
        b"",
    );
    assert_eq!(malformed.status, 400, "{}", malformed.text());
    let refused = organization.call(
        "GET",
        "_apis/connectionData",
        "Basic VnN0c0FnZW50OnJlYWwtbG9va2luZy10b2tlbg==",
        b"",
    );
    assert_eq!(refused.status, 401, "{}", refused.text());
    let pools = organization.json(
        "GET",
        "_apis/distributedtask/pools?poolName=Default&api-version=7.1",
        PAT,
        &Value::Null,
    );
    assert_eq!(pools["value"][0]["id"], 1, "{pools}");

    let agents = "_apis/distributedtask/pools/1/agents?agentName=agent-one&api-version=7.1";
    assert_eq!(
        organization.json("GET", agents, PAT, &Value::Null)["count"],
        0
    );
    let agent = organization.register("agent-one");
    let listed = organization.json("GET", agents, PAT, &Value::Null);
    assert_eq!(listed["value"][0]["id"], agent.id, "{listed}");

    let again = organization.call(
        "POST",
        "_apis/distributedtask/pools/1/agents",
        PAT,
        json!({"name": "agent-one", "authorization": {"publicKey": {"modulus": "AQAB", "exponent": "AQAB"}}})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(again.status, 409, "{}", again.text());
    let other_pool = organization.call("GET", "_apis/distributedtask/pools/2/agents", PAT, b"");
    assert_eq!(other_pool.status, 404, "{}", other_pool.text());
}

#[test]
fn a_registration_without_a_name_and_a_base64_key_adds_no_agent() {
    let organization = Organization::start();
    let agents = "_apis/distributedtask/pools/1/agents";
    let key = json!({"modulus": "AQAB", "exponent": "AQAB"});
    let named = |key: &Value| json!({"name": "agent-one", "authorization": {"publicKey": key}});

    for body in ["", "{"] {
        let refused = organization.call("POST", agents, PAT, body.as_bytes());
        assert_eq!(refused.status, 400, "{body:?}: {}", refused.text());
        assert!(refused.text().contains("TaskAgent"), "{}", refused.text());
    }
    for (body, names) in [
        (json!([]), "publicKey"),
        (json!({"name": "agent-one"}), "publicKey"),
        (named(&json!({"modulus": "AQAB"})), "publicKey"),
        (named(&json!({"exponent": "AQAB"})), "publicKey"),
        (
            named(&json!({"modulus": "not base64", "exponent": "AQAB"})),
            "publicKey",
        ),
        (
            named(&json!({"modulus": "AQAB", "exponent": "not base64"})),
            "publicKey",
        ),
        (
            json!({"name": "", "authorization": {"publicKey": key}}),
            "name",
        ),
        (json!({"authorization": {"publicKey": key}}), "name"),
    ] {
        let refused = organization.call("POST", agents, PAT, body.to_string().as_bytes());
        assert_eq!(refused.status, 400, "{body}: {}", refused.text());
        assert!(refused.text().contains(names), "{body}: {}", refused.text());
    }
    let other_pool = organization.call(
        "POST",
        "_apis/distributedtask/pools/2/agents",
        PAT,
        named(&key).to_string().as_bytes(),
    );
    assert_eq!(other_pool.status, 404, "{}", other_pool.text());

    let listed = organization.json("GET", agents, PAT, &Value::Null);
    assert_eq!(listed["count"], 0, "{listed}");
}

#[test]
fn a_listener_token_needs_the_registered_key_and_expires() {
    let organization = Organization::start();
    let agent = organization.register("agent-one");
    let pools = "_apis/distributedtask/pools";

    let wrong_key = CertificateKey::generate();
    let refused = organization.token_answer(&agent.client_id, &wrong_key, "client_credentials");
    assert_eq!(refused.status, 400, "{}", refused.text());
    assert_eq!(refused.json(), json!({"error": "invalid_client"}));
    let refused = organization.token_answer(&agent.client_id, &agent.key, "password");
    assert_eq!(refused.json(), json!({"error": "unsupported_grant_type"}));

    let claims = organization.claims(&agent.client_id);
    for (claim, value) in [
        ("aud", json!("http://127.0.0.1/contoso/_apis/oauth2/token")),
        ("sub", json!("someone-else")),
        ("nbf", json!(ISSUED_SECONDS + 301)),
        ("exp", json!(ISSUED_SECONDS)),
    ] {
        let mut wrong = claims.clone();
        wrong[claim] = value;
        let refused = organization.assertion_answer(&wrong, &agent.key, "client_credentials");
        assert_eq!(
            refused.json(),
            json!({"error": "invalid_client"}),
            "{claim}"
        );
    }

    // Apart from the empty one, each differs in one way from the assertion accepted below.
    let accepted = signed(&claims, &agent.key);
    let (unsigned, _signature) = accepted.rsplit_once('.').expect("a signature");
    let mut unreadable = vec![
        String::new(),
        unsigned.to_owned(),
        format!("{accepted}.e30"),
        accepted.replacen('.', ".not-json", 1),
    ];
    for claim in ["iss", "nbf", "exp"] {
        let mut missing = claims.clone();
        missing.as_object_mut().expect("claims").remove(claim);
        unreadable.push(signed(&missing, &agent.key));
    }
    for assertion in unreadable {
        let refused = organization.send_assertion(&assertion, "client_credentials");
        assert_eq!(refused.status, 400, "{assertion:?}: {}", refused.text());
        assert_eq!(
            refused.json(),
            json!({"error": "invalid_client"}),
            "{assertion:?}"
        );
    }
    let answer = organization.send_assertion(&accepted, "client_credentials");
    assert_eq!(answer.status, 200, "{}", answer.text());

    for header in ["", "Bearer not-issued"] {
        let answer = organization.call("GET", pools, header, b"");
        assert_eq!(answer.status, 401, "{header:?}: {}", answer.text());
    }

    let token = organization.listener(&agent);
    assert_eq!(organization.call("GET", pools, &token, b"").status, 200);
    let added = organization.call(
        "POST",
        "_apis/distributedtask/pools/1/agents",
        &token,
        b"{}",
    );
    assert_eq!(added.status, 403, "{}", added.text());
    organization
        .instance
        .run_json(&["time", "set", "--instant", EXPIRED]);
    let expired = organization.call("GET", pools, &token, b"");
    assert_eq!(expired.status, 401, "{}", expired.text());
}
