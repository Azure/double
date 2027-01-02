//! Federated identity credentials of a user-assigned identity through Resource Manager, as the
//! pinned specification of `Microsoft.ManagedIdentity` at api-version 2024-11-30 describes them,
//! with the errors that
//! [the considerations page](https://github.com/MicrosoftDocs/entra-docs/blob/82598d9283407e54e3e7b8b96291863e3ee05dc2/docs/workload-id/workload-identity-federation-considerations.md#L175-L183)
//! lists.

use serde_json::{Value, json};

use crate::managed_identity_identities::{Arm, CLI_VERSION, VERSION, assert_error, path};

const ISSUER: &str = "https://issuer.example/v2.0";
const AUDIENCE: &str = "api://AzureADTokenExchange";

/// The path of the credential `name` of the identity `builder`, or of its list when `name` is
/// empty.
fn credential(name: &str) -> String {
    let name = if name.is_empty() {
        String::new()
    } else {
        format!("/{name}")
    };
    path("builder").replace('?', &format!("/federatedIdentityCredentials{name}?"))
}

fn body(subject: &str) -> Value {
    json!({"properties": {"issuer": ISSUER, "subject": subject, "audiences": [AUDIENCE]}})
}

fn start() -> Arm {
    let arm = Arm::start();
    arm.create("builder");
    arm
}

fn create(arm: &Arm, name: &str, subject: &str) -> Value {
    let (status, created) = arm.send("PUT", &credential(name), &body(subject));
    assert_eq!(status, 201, "{created}");
    created
}

fn assert_message(answer: &(u16, Value), status: u16, code: &str, message: &str) {
    assert_error(answer, status, code);
    assert_eq!(answer.1["error"]["message"], message, "{}", answer.1);
}

// covers: managed-identity FederatedIdentityCredentials_CreateOrUpdate
// covers: managed-identity FederatedIdentityCredentials_Get
// covers: managed-identity FederatedIdentityCredentials_Delete
#[test]
fn a_credential_is_created_read_updated_and_deleted() {
    let arm = start();
    let created = create(&arm, "github", "repo:a");
    let identity = arm.send("GET", &path("builder"), &Value::Null).1;
    assert_eq!(
        created,
        json!({
            "id": format!("{}/federatedIdentityCredentials/github", identity["id"].as_str().expect("an ID")),
            "name": "github",
            "type": "Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials",
            "properties": body("repo:a")["properties"],
        })
    );
    assert_eq!(
        arm.send("GET", &credential("GitHub"), &Value::Null),
        (200, created.clone())
    );

    let (status, updated) = arm.send("PUT", &credential("GITHUB"), &body("repo:b"));
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["name"], "github");
    assert_eq!(updated["id"], created["id"]);
    assert_eq!(updated["properties"]["subject"], "repo:b");
    assert_eq!(
        arm.send("GET", &credential("github"), &Value::Null),
        (200, updated)
    );

    // A write of the identity keeps its credentials.
    let (status, tagged) = arm.send("PATCH", &path("builder"), &json!({"tags": {"team": "a"}}));
    assert_eq!(status, 200, "{tagged}");
    assert_eq!(arm.send("GET", &credential("github"), &Value::Null).0, 200);

    assert_eq!(
        arm.send("DELETE", &credential("github"), &Value::Null).0,
        200
    );
    assert_error(
        &arm.send("GET", &credential("github"), &Value::Null),
        404,
        "ResourceNotFound",
    );
    assert_eq!(
        arm.send("DELETE", &credential("github"), &Value::Null).0,
        204
    );
}

// covers: managed-identity FederatedIdentityCredentials_List
#[test]
fn a_list_of_credentials_pages_by_top() {
    let arm = start();
    let list = credential("");
    assert_eq!(arm.listed(&list), (Vec::new(), 1));
    for (name, subject) in [("one", "a"), ("two", "b"), ("three", "c")] {
        create(&arm, name, subject);
    }
    let names = ["one", "two", "three"].map(str::to_owned).to_vec();
    assert_eq!(arm.listed(&list), (names.clone(), 1));
    assert_eq!(arm.listed(&format!("{list}&$top=2")), (names.clone(), 2));
    assert_eq!(arm.listed(&format!("{list}&$top=3")), (names, 1));

    for query in ["$top=0", "$top=many", "$skiptoken=elsewhere"] {
        assert_error(
            &arm.send("GET", &format!("{list}&{query}"), &Value::Null),
            501,
            "NotImplemented",
        );
    }
}

#[test]
fn an_identity_takes_its_credentials_with_it() {
    let arm = start();
    create(&arm, "github", "repo:a");
    assert_eq!(arm.send("DELETE", &path("builder"), &Value::Null).0, 200);
    for (method, name, sent) in [
        ("GET", "", Value::Null),
        ("GET", "github", Value::Null),
        ("PUT", "github", body("repo:a")),
        ("DELETE", "github", Value::Null),
    ] {
        assert_message(
            &arm.send(method, &credential(name), &sent),
            404,
            "ResourceNotFound",
            "The parent user-assigned identity doesn't exist.",
        );
    }

    arm.create("builder");
    assert_eq!(arm.listed(&credential("")), (Vec::new(), 1));
}

#[test]
fn an_invalid_credential_is_refused_and_not_stored() {
    let arm = start();
    let first = create(&arm, "first", "repo:a");

    let properties = |change: Value| {
        let mut sent = body("repo:b");
        for (name, value) in change.as_object().expect("an object") {
            sent["properties"][name] = value.clone();
        }
        sent
    };
    for sent in [
        json!({}),
        properties(json!({"issuer": null})),
        properties(json!({"subject": ""})),
        properties(json!({"audiences": null})),
    ] {
        assert_message(
            &arm.send("PUT", &credential("second"), &sent),
            400,
            "BadRequest",
            "Federated Identity Credential from HTTP body has empty properties",
        );
    }
    for audiences in [json!([]), json!([AUDIENCE, "other"])] {
        assert_message(
            &arm.send(
                "PUT",
                &credential("second"),
                &properties(json!({"audiences": audiences})),
            ),
            400,
            "BadRequest",
            "Federated identity credentials must have exactly one audience.",
        );
    }
    assert_message(
        &arm.send("PUT", &credential("second"), &body("repo:a")),
        400,
        "BadRequest",
        "Issuer and subject combination already exists for this Managed Identity.",
    );
    for name in ["ab", "-abc", &"a".repeat(121)] {
        assert_message(
            &arm.send("PUT", &credential(name), &body("repo:b")),
            400,
            "InvalidResourceName",
            &format!("Federated Identity Credential name '{name}' is invalid."),
        );
    }
    assert_error(
        &arm.send(
            "PUT",
            &credential("second"),
            &properties(json!({"audiences": [1]})),
        ),
        400,
        "InvalidRequestContent",
    );
    let flexible = properties(json!({"claimsMatchingExpression":
        {"languageVersion": 1, "value": "claims['sub'] eq 'repo:b'"}}));
    assert_error(
        &arm.send("PUT", &credential("second"), &flexible),
        501,
        "NotImplemented",
    );

    let (status, page) = arm.send("GET", &credential(""), &Value::Null);
    assert_eq!((status, page), (200, json!({"value": [first]})));
    // Resending a credential's own issuer and subject isn't a duplicate.
    assert_eq!(
        arm.send("PUT", &credential("first"), &body("repo:a")).0,
        200
    );
    create(&arm, &"a".repeat(120), "repo:b");
}

#[test]
fn credentials_serve_only_the_stable_api_version() {
    let arm = start();
    for version in [CLI_VERSION, "2025-01-31-preview"] {
        for (method, name, sent) in [
            ("PUT", "github", body("repo:a")),
            ("GET", "github", Value::Null),
            ("GET", "", Value::Null),
            ("DELETE", "github", Value::Null),
        ] {
            assert_message(
                &arm.send(method, &credential(name).replace(VERSION, version), &sent),
                400,
                "UnsupportedApiVersion",
                "Azure Double requires one api-version, 2024-11-30, for Microsoft.ManagedIdentity/userAssignedIdentities/federatedIdentityCredentials.",
            );
        }
    }
    assert_eq!(arm.listed(&credential("")), (Vec::new(), 1));
}
