//! The HTTP tests of Azure Communication Services email.
//!
//! Each test starts Azure Double with the Communication Services email listener, creates a
//! resource through the management API, and signs its requests with the returned key the way
//! `HMACAuthenticationPolicy` in Azure.Communication.Email 1.1.0 does. The released-client tests
//! are in `tests/acceptance/communication-services`.

use crate::support::authority;
use crate::support::instance;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use instance::{Answer, Instance, send};
use ring::{digest, hmac};
use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const VERSION: &str = "api-version=2025-09-01";
const SENDER: &str = "donotreply@contoso.example";
const ALEX: &str = "alex.lee@contoso.example";

/// An instance with the Communication Services email listener and one resource.
struct Email {
    instance: Instance,
    /// The resource's endpoint path, such as `/contoso-email`.
    path: String,
    key: Vec<u8>,
    secondary: Vec<u8>,
}

impl Email {
    fn start() -> Self {
        let instance = Instance::start(BIN, &["--communication-email-port", "0"]);
        let created = instance.call(
            "POST",
            "/api/management/communication-services/resources/contoso-email",
            None,
            Some(&json!({"senders": SENDER}).to_string()),
        );
        assert_eq!(created.status, 200, "{}", created.text());
        let created = created.json();
        let endpoint = created["endpoint"].as_str().expect("an endpoint");
        assert_eq!(
            created["primaryConnectionString"],
            format!(
                "endpoint={endpoint};accesskey={}",
                created["primaryKey"].as_str().expect("a key")
            )
        );
        let path = format!(
            "/{}",
            endpoint.rsplit_once('/').expect("an endpoint path").1
        );
        assert_eq!(path, "/contoso-email");
        let key = |name: &str| {
            STANDARD
                .decode(created[name].as_str().expect("a key"))
                .expect("a Base64 key")
        };
        Self {
            instance,
            path,
            key: key("primaryKey"),
            secondary: key("secondaryKey"),
        }
    }

    fn port(&self) -> u16 {
        self.instance.port("communicationEmail")
    }

    /// Sends `method` to `target` under the resource's path, signed with `key`.
    fn signed(
        &self,
        key: &[u8],
        method: &str,
        target: &str,
        body: &str,
        extra: &[(&str, &str)],
    ) -> Answer {
        let target = format!("{}{target}", self.path);
        let hash = STANDARD.encode(digest::digest(&digest::SHA256, body.as_bytes()));
        let date = "Sun, 27 Dec 2026 12:00:00 GMT";
        let host = format!("127.0.0.1:{}", self.port());
        let signature = STANDARD.encode(hmac::sign(
            &hmac::Key::new(hmac::HMAC_SHA256, key),
            format!("{method}\n{target}\n{date};{host};{hash}").as_bytes(),
        ));
        let authorization = format!(
            "HMAC-SHA256 SignedHeaders=x-ms-date;host;x-ms-content-sha256&Signature={signature}"
        );
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("x-ms-date", date),
            ("x-ms-content-sha256", hash.as_str()),
            ("Authorization", authorization.as_str()),
        ];
        headers.extend_from_slice(extra);
        send(self.port(), method, &target, &headers, body.as_bytes())
    }

    fn send_email(&self, message: &Value, operation: &str) -> Answer {
        self.signed(
            &self.key,
            "POST",
            &format!("/emails:send?{VERSION}"),
            &message.to_string(),
            &[("Operation-Id", operation)],
        )
    }

    /// The messages in `address`'s inbox, newest first, each as mail show returns it.
    fn inbox(&self, address: &str) -> Vec<Value> {
        let listed = self.instance.call(
            "GET",
            &format!("/api/management/mail/{address}/messages"),
            None,
            None,
        );
        assert_eq!(listed.status, 200, "{}", listed.text());
        listed
            .json()
            .as_array()
            .expect("a list of messages")
            .iter()
            .map(|summary| {
                let shown = self.instance.call(
                    "GET",
                    &format!("/api/management/mail/{address}/messages/{}", summary["id"]),
                    None,
                    None,
                );
                assert_eq!(shown.status, 200, "{}", shown.text());
                shown.json()
            })
            .collect()
    }
}

fn message(to: &str) -> Value {
    json!({
        "senderAddress": SENDER,
        "content": {
            "subject": "Order 1001 shipped",
            "plainText": "Your order shipped.",
            "html": "<p>Your order shipped.</p>"
        },
        "recipients": {"to": [{"address": to, "displayName": "Alex Lee"}]}
    })
}

// covers: communication-services Email_Send
// covers: communication-services Email_GetSendResult
#[test]
fn a_send_is_accepted_delivered_and_its_status_reads_succeeded() {
    let email = Email::start();
    let operation = "8ad13c8e-5d0a-4d2b-9f5e-6a0e1d2c3b4a";

    let accepted = email.send_email(&message(ALEX), operation);
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    assert_eq!(
        accepted.json(),
        json!({"id": operation, "status": "Running"})
    );
    let location = accepted
        .header("operation-location")
        .expect("Operation-Location");
    assert!(
        location.ends_with(&format!(
            "/contoso-email/emails/operations/{operation}?{VERSION}"
        )),
        "{location}"
    );

    let status = email.signed(
        &email.key,
        "GET",
        &format!("/emails/operations/{operation}?{VERSION}"),
        "",
        &[],
    );
    assert_eq!(status.status, 200, "{}", status.text());
    assert_eq!(
        status.json(),
        json!({"id": operation, "status": "Succeeded"})
    );

    let inbox = email.inbox(ALEX);
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!(inbox[0]["from"], SENDER);
    assert_eq!(inbox[0]["subject"], "Order 1001 shipped");
    assert_eq!(inbox[0]["text"], "Your order shipped.");
    assert_eq!(inbox[0]["html"], "<p>Your order shipped.</p>");
    assert_eq!(inbox[0]["source"], "communication-services");
}

#[test]
fn an_unknown_operation_id_or_resource_is_not_implemented() {
    let email = Email::start();
    let status = email.signed(
        &email.key,
        "GET",
        &format!("/emails/operations/never-sent?{VERSION}"),
        "",
        &[],
    );
    assert_eq!(status.status, 501, "{}", status.text());
    assert_eq!(status.json()["error"]["code"], "NotImplemented");
    assert_eq!(status.header("x-ms-error-code"), Some("NotImplemented"));

    let unknown = send(
        email.port(),
        "GET",
        &format!("/no-such-resource/emails/operations/never-sent?{VERSION}"),
        &[],
        b"",
    );
    assert_eq!(unknown.status, 501, "{}", unknown.text());
    assert_eq!(unknown.json()["error"]["code"], "NotImplemented");
}

#[test]
fn each_recipient_gets_a_copy_with_reply_to_headers_and_attachments_and_bcc_stays_hidden() {
    let email = Email::start();
    let sent = json!({
        "senderAddress": SENDER,
        "headers": {"x-order-id": "1001"},
        "content": {"subject": "Invoice 1001", "plainText": "Your invoice."},
        "recipients": {
            "to": [{"address": ALEX}, {"address": "blair.ng@contoso.example"}],
            "cc": [{"address": "casey.diaz@contoso.example"}],
            "bcc": [{"address": "drew.kim@contoso.example"}]
        },
        "replyTo": [{"address": "support@contoso.example"}],
        "attachments": [{
            "name": "invoice.txt",
            "contentType": "text/plain",
            "contentInBase64": STANDARD.encode("Invoice 1001")
        }]
    });
    let accepted = email.send_email(&sent, "0f0b2a4e-8c7d-4e6f-9a1b-2c3d4e5f6a7b");
    assert_eq!(accepted.status, 202, "{}", accepted.text());

    for address in [
        ALEX,
        "blair.ng@contoso.example",
        "casey.diaz@contoso.example",
        "drew.kim@contoso.example",
    ] {
        let inbox = email.inbox(address);
        assert_eq!(inbox.len(), 1, "{address}: {inbox:?}");
        let copy = &inbox[0];
        assert_eq!(copy["to"], json!([ALEX, "blair.ng@contoso.example"]));
        assert_eq!(copy["cc"], json!(["casey.diaz@contoso.example"]));
        assert_eq!(copy["replyTo"], json!(["support@contoso.example"]));
        assert_eq!(
            copy["headers"],
            json!([{"name": "x-order-id", "value": "1001"}])
        );
        assert_eq!(
            copy["attachments"],
            json!([{"name": "invoice.txt", "contentType": "text/plain", "content": "SW52b2ljZSAxMDAx"}])
        );
        if address == "drew.kim@contoso.example" {
            assert_eq!(copy["bcc"], json!(["drew.kim@contoso.example"]));
        } else {
            assert!(!copy.to_string().contains("drew.kim"), "{copy}");
        }
    }
    assert_eq!(email.inbox("support@contoso.example"), [] as [Value; 0]);
}

#[test]
fn a_wrong_key_or_no_credential_is_refused_and_nothing_is_delivered() {
    let email = Email::start();
    let wrong = [7; 64];
    let refused = email.signed(
        &wrong,
        "POST",
        &format!("/emails:send?{VERSION}"),
        &message(ALEX).to_string(),
        &[("Operation-Id", "4a5b6c7d-0000-4000-8000-000000000001")],
    );
    assert_eq!(refused.status, 501, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    assert_eq!(refused.header("x-ms-error-code"), Some("NotImplemented"));

    let target = format!("{}/emails:send?{VERSION}", email.path);
    let unsigned = send(
        email.port(),
        "POST",
        &target,
        &[("Content-Type", "application/json")],
        message(ALEX).to_string().as_bytes(),
    );
    assert_eq!(unsigned.status, 501, "{}", unsigned.text());

    assert_eq!(email.inbox(ALEX), [] as [Value; 0]);
    let addresses = email
        .instance
        .call("GET", "/api/management/mail/addresses", None, None);
    assert_eq!(addresses.json(), json!([]));
}

#[test]
fn a_send_signed_with_the_secondary_key_is_accepted() {
    let email = Email::start();
    assert_ne!(email.key, email.secondary);
    let accepted = email.signed(
        &email.secondary,
        "POST",
        &format!("/emails:send?{VERSION}"),
        &message(ALEX).to_string(),
        &[],
    );
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    assert_eq!(email.inbox(ALEX).len(), 1);
}

#[test]
fn a_request_changed_after_it_was_signed_is_refused() {
    let email = Email::start();
    let target = format!("{}/emails:send?{VERSION}", email.path);
    let body = message(ALEX).to_string();
    let other = message("blair.ng@contoso.example").to_string();
    let date = "Sun, 27 Dec 2026 12:00:00 GMT";
    let later = "Sun, 27 Dec 2026 12:00:01 GMT";
    let hash = |body: &str| STANDARD.encode(digest::digest(&digest::SHA256, body.as_bytes()));
    let host = format!("127.0.0.1:{}", email.port());
    let signature = STANDARD.encode(hmac::sign(
        &hmac::Key::new(hmac::HMAC_SHA256, &email.key),
        format!("POST\n{target}\n{date};{host};{}", hash(&body)).as_bytes(),
    ));
    let authorization = format!(
        "HMAC-SHA256 SignedHeaders=x-ms-date;host;x-ms-content-sha256&Signature={signature}"
    );
    let post = |target: &str, body: &str, hash: &str, date: Option<&str>| {
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("x-ms-content-sha256", hash),
            ("Authorization", authorization.as_str()),
        ];
        headers.extend(date.map(|date| ("x-ms-date", date)));
        send(email.port(), "POST", target, &headers, body.as_bytes())
    };
    let changed = format!("{target}&extra=1");
    for (case, target, body, hash, date) in [
        ("body", &target, &other, hash(&body), Some(date)),
        ("body and hash", &target, &other, hash(&other), Some(date)),
        ("query", &changed, &body, hash(&body), Some(date)),
        ("date", &target, &body, hash(&body), Some(later)),
        ("no date", &target, &body, hash(&body), None),
    ] {
        let refused = post(target, body, &hash, date);
        assert_eq!(refused.status, 501, "{case}: {}", refused.text());
        assert!(
            refused.text().contains("credential doesn't match"),
            "{case}: {}",
            refused.text()
        );
    }
    let addresses = email
        .instance
        .call("GET", "/api/management/mail/addresses", None, None);
    assert_eq!(addresses.json(), json!([]));

    // The same signature is accepted with the request it was made for.
    let accepted = post(&target, &body, &hash(&body), Some(date));
    assert_eq!(accepted.status, 202, "{}", accepted.text());
}

#[test]
fn a_repeated_operation_id_delivers_once() {
    let email = Email::start();
    let operation = "1e2d3c4b-5a69-4788-9a0b-1c2d3e4f5a6b";
    assert_eq!(email.send_email(&message(ALEX), operation).status, 202);
    let repeated = email.send_email(&message(ALEX), operation);
    assert_eq!(repeated.status, 501, "{}", repeated.text());
    assert_eq!(repeated.json()["error"]["code"], "NotImplemented");
    assert_eq!(email.inbox(ALEX).len(), 1);
}

#[test]
fn a_sender_the_resource_doesnt_have_or_a_malformed_recipient_delivers_nothing() {
    let email = Email::start();
    let mut unknown = message(ALEX);
    unknown["senderAddress"] = json!("unknown@fabrikam.example");
    let refused = email.send_email(&unknown, "2a3b4c5d-0000-4000-8000-000000000002");
    assert_eq!(refused.status, 501, "{}", refused.text());

    let malformed = email.send_email(
        &message("not-an-address"),
        "2a3b4c5d-0000-4000-8000-000000000003",
    );
    assert_eq!(malformed.status, 501, "{}", malformed.text());
    assert_eq!(email.inbox(ALEX), [] as [Value; 0]);
    let addresses = email
        .instance
        .call("GET", "/api/management/mail/addresses", None, None);
    assert_eq!(addresses.json(), json!([]));
}

#[test]
fn another_api_version_is_not_implemented() {
    let email = Email::start();
    let refused = email.signed(
        &email.key,
        "POST",
        "/emails:send?api-version=2023-03-31",
        &message(ALEX).to_string(),
        &[],
    );
    assert_eq!(refused.status, 501, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    assert_eq!(email.inbox(ALEX), [] as [Value; 0]);
}

#[test]
fn a_resource_name_can_be_created_once() {
    let email = Email::start();
    let again = email.instance.call(
        "POST",
        "/api/management/communication-services/resources/contoso-email",
        None,
        Some(&json!({"senders": SENDER}).to_string()),
    );
    assert_eq!(again.status, 409, "{}", again.text());
    let invalid = email.instance.call(
        "POST",
        "/api/management/communication-services/resources/Contoso",
        None,
        Some(&json!({"senders": SENDER}).to_string()),
    );
    assert_eq!(invalid.status, 400, "{}", invalid.text());
    for sender in [
        "a@b@contoso.example",
        "alerts\u{7}@contoso.example",
        "alerts@contoso..example",
    ] {
        let refused = email.instance.call(
            "POST",
            "/api/management/communication-services/resources/fabrikam-email",
            None,
            Some(&json!({"senders": sender}).to_string()),
        );
        assert_eq!(refused.status, 400, "{sender}: {}", refused.text());
    }
}

const TENANT: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "33333333-3333-4333-8333-333333333333";
/// The object ID of `CLIENT`'s service principal, which its tokens carry as `oid`.
const PRINCIPAL: &str = "77777777-7777-4777-8777-777777777777";

/// An `Authorization` header with a token the instance's authority issued to `CLIENT` for Azure
/// Communication Services, after importing the tenant that holds it.
fn bearer(email: &Email) -> String {
    let secret = authority::random();
    let tenant = json!({
        "organization": {"id": TENANT, "displayName": "Contoso",
            "verifiedDomains": [{"name": "contoso.example"}]},
        "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": CLIENT,
            "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666",
                "secretText": secret, "startDateTime": "2020-01-01T00:00:00Z",
                "endDateTime": "2099-01-01T00:00:00Z"}]}],
        "servicePrincipals": [{"id": PRINCIPAL, "appId": CLIENT},
            {"id": "88888888-8888-4888-8888-888888888888",
                "appId": "55555555-5555-4555-8555-555555555555",
                "servicePrincipalNames": ["https://communication.azure.com/",
                    "https://communication.azure.com"]}]
    });
    let imported = email.instance.call(
        "POST",
        "/api/management/tenants",
        None,
        Some(&json!({"document": tenant}).to_string()),
    );
    assert_eq!(imported.status, 200, "{}", imported.text());
    let issued = authority::send(
        email.instance.endpoint("authority"),
        "POST",
        &format!("/{TENANT}/oauth2/v2.0/token"),
        &authority::form(&[
            ("grant_type", "client_credentials"),
            ("client_id", CLIENT),
            ("client_secret", &secret),
            ("scope", "https://communication.azure.com//.default"),
        ]),
        &[],
    );
    assert_eq!(issued.status, 200, "{}", issued.body);
    format!(
        "Bearer {}",
        issued.json()["access_token"].as_str().expect("a token")
    )
}

/// Grants `principal` permission to send email on `resource`.
fn grant(email: &Email, resource: &str, principal: &str) -> Answer {
    email.instance.call(
        "POST",
        &format!("/api/management/communication-services/resources/{resource}/grants/{principal}"),
        None,
        Some("{}"),
    )
}

#[test]
fn a_token_from_the_instance_authority_sends_email() {
    let email = Email::start();
    let bearer = bearer(&email);
    let granted = grant(&email, "contoso-email", PRINCIPAL);
    assert_eq!(granted.status, 204, "{}", granted.text());

    let operation = "3c4d5e6f-0000-4000-8000-000000000004";
    let body = message(ALEX).to_string();
    let accepted = send(
        email.port(),
        "POST",
        &format!("{}/emails:send?{VERSION}", email.path),
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &bearer),
            ("Operation-Id", operation),
        ],
        body.as_bytes(),
    );
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    let status = send(
        email.port(),
        "GET",
        &format!("{}/emails/operations/{operation}?{VERSION}", email.path),
        &[("Authorization", &bearer)],
        b"",
    );
    assert_eq!(status.status, 200, "{}", status.text());
    assert_eq!(status.json()["status"], "Succeeded");
    assert_eq!(email.inbox(ALEX).len(), 1);

    let forged = send(
        email.port(),
        "POST",
        &format!("{}/emails:send?{VERSION}", email.path),
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Bearer not.a.token"),
        ],
        body.as_bytes(),
    );
    assert_eq!(forged.status, 501, "{}", forged.text());
}

#[test]
fn a_token_whose_caller_has_no_grant_is_refused_and_nothing_is_delivered() {
    let email = Email::start();
    let bearer = bearer(&email);
    // A grant for another principal and on another resource leaves this caller without one here.
    assert_eq!(
        grant(
            &email,
            "contoso-email",
            "99999999-9999-4999-8999-999999999999"
        )
        .status,
        204
    );
    let other = email.instance.call(
        "POST",
        "/api/management/communication-services/resources/fabrikam-email",
        None,
        Some(&json!({"senders": SENDER}).to_string()),
    );
    assert_eq!(other.status, 200, "{}", other.text());
    assert_eq!(grant(&email, "fabrikam-email", PRINCIPAL).status, 204);

    let operation = "3c4d5e6f-0000-4000-8000-000000000005";
    let refused = send(
        email.port(),
        "POST",
        &format!("{}/emails:send?{VERSION}", email.path),
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &bearer),
            ("Operation-Id", operation),
        ],
        message(ALEX).to_string().as_bytes(),
    );
    assert_eq!(refused.status, 501, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "NotImplemented");
    let status = send(
        email.port(),
        "GET",
        &format!("{}/emails/operations/{operation}?{VERSION}", email.path),
        &[("Authorization", &bearer)],
        b"",
    );
    assert_eq!(status.status, 501, "{}", status.text());
    assert_eq!(email.inbox(ALEX), [] as [Value; 0]);
    let addresses = email
        .instance
        .call("GET", "/api/management/mail/addresses", None, None);
    assert_eq!(addresses.json(), json!([]));
}

#[test]
fn a_grant_names_an_existing_resource_and_an_object_id_and_repeats_harmlessly() {
    let email = Email::start();
    let upper = PRINCIPAL.to_ascii_uppercase();
    assert_eq!(grant(&email, "contoso-email", &upper).status, 204);
    assert_eq!(grant(&email, "contoso-email", PRINCIPAL).status, 204);
    let missing = grant(&email, "fabrikam-email", PRINCIPAL);
    assert_eq!(missing.status, 404, "{}", missing.text());
    for principal in ["not-an-object-id", "77777777-7777-4777-8777-77777777777g"] {
        let invalid = grant(&email, "contoso-email", principal);
        assert_eq!(invalid.status, 400, "{principal}: {}", invalid.text());
    }

    // The grant in another letter case lets the caller send.
    let bearer = bearer(&email);
    let accepted = send(
        email.port(),
        "POST",
        &format!("{}/emails:send?{VERSION}", email.path),
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &bearer),
            ("Operation-Id", "3c4d5e6f-0000-4000-8000-000000000006"),
        ],
        message(ALEX).to_string().as_bytes(),
    );
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    assert_eq!(email.inbox(ALEX).len(), 1);
}

/// Sends `message` with the headers `extra`, and checks that it is refused with an answer that
/// contains `named` and that nobody gets a copy.
fn refused(email: &Email, message: &Value, extra: &[(&str, &str)], named: &str) {
    let answer = email.signed(
        &email.key,
        "POST",
        &format!("/emails:send?{VERSION}"),
        &message.to_string(),
        extra,
    );
    assert_eq!(answer.status, 501, "{named}: {}", answer.text());
    let answer = answer.json();
    assert_eq!(answer["error"]["code"], "NotImplemented");
    let text = answer["error"]["message"].as_str().expect("a message");
    assert!(text.contains(named), "{named}: {text}");
    let addresses = email
        .instance
        .call("GET", "/api/management/mail/addresses", None, None);
    assert_eq!(addresses.json(), json!([]), "{named}");
}

#[test]
fn a_property_the_specification_doesnt_define_is_refused_by_name() {
    let email = Email::start();
    for (place, name) in [
        ("", "importance"),
        ("/content", "amp"),
        ("/recipients", "others"),
        ("/recipients/to/0", "phone"),
        ("/attachments/0", "size"),
    ] {
        let mut sent = message(ALEX);
        sent["attachments"] =
            json!([{"name": "a.txt", "contentType": "text/plain", "contentInBase64": "YQ=="}]);
        sent.pointer_mut(place).expect("an object")[name] = json!("x");
        refused(&email, &sent, &[], &format!("'{name}'"));
    }
}

#[test]
fn a_malformed_message_is_refused_with_the_field_to_fix() {
    let email = Email::start();
    for (place, name, value, named) in [
        ("", "senderAddress", json!(null), "senderAddress"),
        ("", "content", json!("text"), "content must be an object"),
        ("/content", "subject", json!(null), "content.subject"),
        ("/content", "plainText", json!(1), "content.plainText"),
        ("", "recipients", json!([]), "recipients must be an object"),
        ("/recipients", "to", json!([ALEX]), "recipients.to"),
        ("/recipients", "to", json!([]), "recipient"),
        (
            "",
            "recipients",
            json!({"bcc": [{"address": ALEX}]}),
            "recipients.to",
        ),
        (
            "",
            "recipients",
            json!({"to": null, "cc": [{"address": ALEX}]}),
            "recipients.to",
        ),
        ("", "headers", json!({"x-order-id": 1}), "'x-order-id'"),
        (
            "",
            "attachments",
            json!([{"name": "a.txt"}]),
            "contentInBase64",
        ),
        (
            "",
            "attachments",
            json!([{"name": "a.txt", "contentType": "text/plain", "contentInBase64": "?"}]),
            "'a.txt'",
        ),
        (
            "",
            "userEngagementTrackingDisabled",
            json!("yes"),
            "userEngagementTrackingDisabled",
        ),
    ] {
        let mut sent = message(ALEX);
        sent.pointer_mut(place).expect("an object")[name] = value;
        refused(&email, &sent, &[], named);
    }
}

#[test]
fn an_empty_to_with_a_bcc_recipient_is_delivered() {
    let email = Email::start();
    let mut sent = message(ALEX);
    sent["recipients"] = json!({"to": [], "bcc": [{"address": ALEX}]});
    let accepted = email.send_email(&sent, "5e6f7a8b-0000-4000-8000-00000000000b");
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    let inbox = email.inbox(ALEX);
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0]["to"], json!([]));
}

#[test]
fn the_settings_the_mailbox_doesnt_keep_are_accepted() {
    let email = Email::start();
    let mut sent = message(ALEX);
    sent["userEngagementTrackingDisabled"] = json!(true);
    sent["replyTo"] = json!(null);
    sent["attachments"] = json!([{"name": "a.png", "contentType": "image/png",
        "contentInBase64": "YQ==", "contentId": "logo"}]);
    let accepted = email.send_email(&sent, "5e6f7a8b-0000-4000-8000-000000000007");
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    let inbox = email.inbox(ALEX);
    assert_eq!(inbox[0]["to"], json!([ALEX]));
    assert_eq!(
        inbox[0]["attachments"],
        json!([{"name": "a.png", "contentType": "image/png", "content": "YQ=="}])
    );
}

#[test]
fn a_message_at_the_service_limits_is_accepted_and_one_over_them_is_refused() {
    let email = Email::start();
    let to = |count: usize| -> Vec<Value> {
        (0..count)
            .map(|index| json!({"address": format!("reader{index}@contoso.example")}))
            .collect()
    };
    // 51 recipients across the three lists.
    let mut sent = message(ALEX);
    sent["recipients"] =
        json!({"to": to(49), "cc": [{"address": ALEX}], "bcc": [{"address": ALEX}]});
    refused(&email, &sent, &[], "51 recipients");
    // One byte over 10 MB, attachments included.
    let limit = 10 * 1024 * 1024;
    let mut large = message(ALEX);
    large["content"]["plainText"] = json!("");
    let rest = large.to_string().len();
    large["content"]["plainText"] = json!("a".repeat(limit - rest + 1));
    refused(&email, &large, &[], "10 MB");

    large["content"]["plainText"] = json!("a".repeat(limit - rest));
    assert_eq!(large.to_string().len(), limit);
    let accepted = email.send_email(&large, "5e6f7a8b-0000-4000-8000-000000000008");
    assert_eq!(accepted.status, 202, "{}", accepted.text());
    sent["recipients"] = json!({"to": to(50)});
    let accepted = email.send_email(&sent, "5e6f7a8b-0000-4000-8000-000000000009");
    assert_eq!(accepted.status, 202, "{}", accepted.text());
}

#[test]
fn an_operation_id_is_one_guid_in_any_letter_case_or_generated() {
    let email = Email::start();
    let given = "5E6F7A8B-0000-4000-8000-00000000000A";
    for bad in [
        &[("Operation-Id", "order-1001")][..],
        &[("Operation-Id", "")],
        &[("Operation-Id", given), ("Operation-Id", given)],
    ] {
        refused(&email, &message(ALEX), bad, "Operation-Id");
    }

    assert_eq!(email.send_email(&message(ALEX), given).json()["id"], given);
    let status = email.signed(
        &email.key,
        "GET",
        &format!("/emails/operations/{}?{VERSION}", given.to_lowercase()),
        "",
        &[],
    );
    assert_eq!(status.json(), json!({"id": given, "status": "Succeeded"}));
    let repeated = email.send_email(&message(ALEX), &given.to_lowercase());
    assert_eq!(repeated.status, 501, "{}", repeated.text());

    let send = || {
        let accepted = email.signed(
            &email.key,
            "POST",
            &format!("/emails:send?{VERSION}"),
            &message(ALEX).to_string(),
            &[],
        );
        assert_eq!(accepted.status, 202, "{}", accepted.text());
        accepted.json()["id"].as_str().expect("an ID").to_owned()
    };
    let (first, second) = (send(), send());
    assert_eq!(first.len(), 36, "{first}");
    assert_ne!(first, second);
    assert_eq!(email.inbox(ALEX).len(), 3);
}

#[test]
fn a_resource_needs_the_email_listener() {
    let instance = Instance::start(BIN, &[]);
    let refused = instance.call(
        "POST",
        "/api/management/communication-services/resources/contoso-email",
        None,
        Some(&json!({"senders": SENDER}).to_string()),
    );
    assert_eq!(refused.status, 409, "{}", refused.text());
    assert!(
        refused.text().contains("ListenerNotRunning"),
        "{}",
        refused.text()
    );
}
