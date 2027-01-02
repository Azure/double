//! What a policy accepts, keeps and refuses.

use super::*;

const NOW: i64 = 1_767_225_600;

fn apply(policy: &mut Policy, input: Value) -> Result<(), Refusal> {
    policy.apply(Fields::new("policy", input)?)
}

fn refusal(input: Value) -> Refusal {
    apply(&mut Policy::new(NOW), input).expect_err("the policy is refused")
}

/// A change sets what it names and keeps the rest, and the JSON shows both.
#[test]
fn a_change_keeps_what_it_does_not_name() {
    let mut policy = Policy::new(NOW);
    apply(
        &mut policy,
        json!({
            "key_props": {"kty": "RSA", "key_size": 3072, "exportable": false, "reuse_key": true},
            "x509_props": {"subject": "CN=x", "validity_months": 24},
            "issuer": {"name": "self"}
        }),
    )
    .expect("a policy");
    apply(
        &mut policy,
        json!({"secret_props": {"contentType": "application/x-pem-file"}, "issuer": null}),
    )
    .expect("a change");
    let json = policy.json("id");
    assert_eq!(
        json["key_props"],
        json!({"exportable": false, "kty": "RSA", "key_size": 3072, "reuse_key": true})
    );
    assert_eq!(json["x509_props"]["subject"], "CN=x");
    assert_eq!(json["x509_props"]["validity_months"], 24);
    assert_eq!(json["issuer"], json!({"name": "Self"}));
    assert_eq!(
        json["secret_props"]["contentType"],
        "application/x-pem-file"
    );
    assert_eq!(
        json["lifetime_actions"],
        json!([{"trigger": {"lifetime_percentage": 80}, "action": {"action_type": "AutoRenew"}}])
    );
}

/// What a policy's JSON shows, the policy takes back unchanged, as a client that reads a policy,
/// changes one part and sends it whole does.
#[test]
fn a_policy_takes_back_its_own_json() {
    for key in [json!({"kty": "RSA"}), json!({"kty": "EC", "crv": "P-256"})] {
        let mut policy = Policy::new(NOW);
        apply(
            &mut policy,
            json!({
                "key_props": key,
                "x509_props": {"subject": "CN=x", "sans": {"dns_names": ["x.example.com"]}},
                "lifetime_actions": [
                    {"trigger": {"days_before_expiry": 30}, "action": {"action_type": "EmailContacts"}}
                ],
                "issuer": {"name": "Unknown", "cty": "OV-SSL", "cert_transparency": false},
                "attributes": {"enabled": false}
            }),
        )
        .expect("a policy");
        let json = policy.json("https://example.com/certificates/x/policy");
        apply(&mut policy, json.clone()).expect("its own JSON");
        assert_eq!(
            policy.json("https://example.com/certificates/x/policy"),
            json
        );
    }
}

/// A wrong type or value is a `400` that names the property.
#[test]
fn a_wrong_value_is_refused_by_name() {
    for (input, name) in [
        (json!([]), "policy must be an object"),
        (json!({"key_props": 1}), "policy.key_props"),
        (
            json!({"key_props": {"exportable": "no"}}),
            "policy.key_props.exportable",
        ),
        (json!({"key_props": {"kty": "AES"}}), "policy.key_props.kty"),
        (
            json!({"key_props": {"kty": "RSA", "key_size": 1024}}),
            "policy.key_props.key_size",
        ),
        (
            json!({"key_props": {"kty": "RSA", "crv": "P-256"}}),
            "policy.key_props.crv",
        ),
        (
            json!({"key_props": {"kty": "EC", "crv": "P-256", "key_size": 384}}),
            "policy.key_props.crv",
        ),
        (
            json!({"secret_props": {"contentType": "text/plain"}}),
            "policy.secret_props.contentType",
        ),
        (
            json!({"x509_props": {"validity_months": -1}}),
            "policy.x509_props.validity_months",
        ),
        (
            json!({"x509_props": {"ekus": ["serverAuth"]}}),
            "policy.x509_props.ekus",
        ),
        (
            json!({"x509_props": {"key_usage": ["signing"]}}),
            "policy.x509_props.key_usage",
        ),
        (
            json!({"x509_props": {"sans": {"dns_names": [1]}}}),
            "policy.x509_props.sans.dns_names",
        ),
        (json!({"lifetime_actions": {}}), "policy.lifetime_actions"),
        (json!({"lifetime_actions": [{}]}), "policy.lifetime_actions"),
        (
            json!({"lifetime_actions": [{"trigger": {"lifetime_percentage": 100}, "action": {"action_type": "AutoRenew"}}]}),
            "lifetime_percentage",
        ),
        (
            json!({"lifetime_actions": [{"trigger": {"lifetime_percentage": 80, "days_before_expiry": 1}, "action": {"action_type": "AutoRenew"}}]}),
            "lifetime_percentage",
        ),
        (
            json!({"lifetime_actions": [{"trigger": {"days_before_expiry": 1}, "action": {"action_type": "Renew"}}]}),
            "action_type",
        ),
    ] {
        let refused = refusal(input.clone());
        assert!(
            matches!(&refused, Refusal::Invalid(message) if message.contains(name)),
            "{input}: {refused:?}"
        );
    }
}

/// A published option that Azure Double doesn't serve, and a property no one defines, are a `501`
/// that names the property.
#[test]
fn an_option_that_is_not_served_is_refused_by_name() {
    for (input, name) in [
        (
            json!({"key_props": {"kty": "RSA-HSM"}}),
            "policy.key_props.kty",
        ),
        (
            json!({"key_props": {"kty": "EC", "crv": "P-384"}}),
            "policy.key_props.crv",
        ),
        (
            json!({"key_props": {"kty": "EC", "crv": "P-256K"}}),
            "policy.key_props.crv",
        ),
        (
            json!({"x509_props": {"basic_constraints": {"path_len_constraint": 1}}}),
            "policy.x509_props.basic_constraints.path_len_constraint",
        ),
        (json!({"other": 1}), "policy.other"),
    ] {
        let refused = refusal(input.clone());
        assert!(
            matches!(&refused, Refusal::Unserved(message) if message.contains(name)),
            "{input}: {refused:?}"
        );
    }
}

/// The key may do what the certificate's key usages allow, and an EC key only signs.
#[test]
fn key_usages_give_the_key_its_operations() {
    let mut policy = Policy::new(NOW);
    assert_eq!(
        policy.operations(),
        ["sign", "verify", "wrapKey", "unwrapKey"]
    );
    policy.key = KeyKind::Ec;
    assert_eq!(policy.operations(), ["sign", "verify"]);
    policy.key_usage = vec!["keyEncipherment"];
    assert_eq!(policy.operations(), [""; 0]);
    policy.key = KeyKind::Rsa(2048);
    policy.key_usage = vec!["dataEncipherment", "keyAgreement"];
    assert_eq!(policy.operations(), ["encrypt", "decrypt"]);
}

/// Months count by the calendar. 2024-01-31 plus one month is 2024-02-29.
#[test]
fn months_follow_the_calendar() {
    let january_31 = 1_706_659_200;
    let february_29 = 1_709_164_800;
    assert_eq!(after_months(january_31, 1), Some(february_29));
    assert_eq!(after_months(NOW, 12), Some(NOW + 365 * 86_400));
    assert_eq!(after_months(NOW, 0), Some(NOW));
    assert_eq!(after_months(NOW, u32::MAX), None);
    assert_eq!(months(NOW, NOW + 365 * 86_400), 12);
    assert_eq!(months(NOW, NOW + 30 * 86_400), 0);
    assert_eq!(months(NOW, NOW - 365 * 86_400), 0);
}
