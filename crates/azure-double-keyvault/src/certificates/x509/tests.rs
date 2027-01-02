//! Certificates written for a policy and read back, and the subjects a policy can name.

use serde_json::{Value, json};

use super::*;
use crate::certificates::policy::{Fields, KeyKind};
use crate::keys;

/// 2026-01-01T00:00:00Z and a year later.
const START: i64 = 1_767_225_600;
const END: i64 = START + 365 * 86_400;

fn policy(x509: &Value) -> Policy {
    let mut policy = Policy::new(START);
    policy
        .apply(Fields::new("policy", json!({"x509_props": x509})).expect("an object"))
        .expect("a policy");
    policy
}

fn material(kind: KeyKind) -> Material {
    keys::generate(kind).expect("a key")
}

fn issue(policy: &Policy, material: &Material) -> Result<Vec<u8>, Refusal> {
    self_signed(policy, material, [0xff; 16], START, END)
}

/// A self-signed certificate holds what its policy asks for, whichever key signs it.
#[test]
fn a_certificate_says_what_its_policy_asks_for() {
    let mut asked = policy(&json!({
        "subject": "CN=service.example.com, O=\"Example, Inc.\", C=US",
        "sans": {
            "dns_names": ["service.example.com", "*.example.com"],
            "emails": ["someone@example.com"],
            "upns": ["someone@example.com"],
            "uris": ["https://example.com/service"],
            "ipAddresses": ["192.0.2.1", "2001:db8::1"]
        },
        "ekus": ["1.3.6.1.5.5.7.3.1", "1.3.6.1.4.1.311.10.3.12"],
        "key_usage": ["digitalSignature", "keyCertSign", "decipherOnly", "keyAgreement"],
        "basic_constraints": {"ca": true}
    }));
    for kind in [KeyKind::Rsa(2048), KeyKind::Ec] {
        asked.key = kind;
        let material = material(kind);
        let parsed = parse(&issue(&asked, &material).expect("a certificate")).expect("it reads");
        assert_eq!(parsed.subject, asked.subject);
        let (read, sans) = (parsed.sans.expect("names"), asked.sans.clone());
        let sans = sans.expect("the policy's names");
        assert_eq!(read.dns_names, sans.dns_names);
        assert_eq!(read.emails, sans.emails);
        assert_eq!(read.upns, sans.upns);
        assert_eq!(read.uris, sans.uris);
        assert_eq!(read.ip_addresses, sans.ip_addresses);
        assert_eq!(parsed.ekus, asked.ekus);
        let mut usages = asked.key_usage.clone();
        usages.sort_by_key(|usage| KEY_USAGES.iter().position(|known| known == usage));
        assert_eq!(parsed.key_usage, usages);
        assert!(parsed.ca);
        assert_eq!((parsed.not_before, parsed.not_after), (START, END));
        assert_eq!(parsed.public, material.public());
    }
}

/// A subject reads the same after a certificate carried it, with quotes only where it needs them.
#[test]
fn a_subject_keeps_its_attributes_and_values() {
    let key = material(KeyKind::Ec);
    for (text, read) in [
        ("CN=plain", "CN=plain"),
        ("cn = spaced out , o=Example", "CN=spaced out, O=Example"),
        (r"CN=a\, b", "CN=\"a, b\""),
        ("CN=\"say \"\"hi\"\"\"", "CN=\"say \"\"hi\"\"\""),
        ("CN=Zoë, ST=Somewhere", "CN=Zoë, S=Somewhere"),
        ("E=a@example.com, CN=x, C=US", "E=a@example.com, CN=x, C=US"),
        ("2.5.4.3=dotted", "CN=dotted"),
        ("OID.2.5.4.3=dotted", "CN=dotted"),
    ] {
        let certificate = issue(&policy(&json!({"subject": text})), &key).expect("a certificate");
        assert_eq!(
            parse(&certificate).expect("it reads").subject,
            read,
            "{text}"
        );
    }
}

/// A subject that isn't a distinguished name is a `400`, and a form Azure Double doesn't write is
/// a `501`.
#[test]
fn a_subject_that_cannot_be_written_is_refused() {
    let refusal = |text: &str| {
        parameters(&policy(&json!({"subject": text}))).expect_err("the subject is refused")
    };
    for text in [
        "service.example.com",
        "CN=a,",
        "CN=\"open",
        "CN=\"a\" b",
        "CN=a\\",
        "XX=a",
        "C=USA",
        "CN=",
        "E=",
    ] {
        assert!(matches!(refusal(text), Refusal::Invalid(_)), "{text}");
    }
    for text in ["CN=a+O=b", "OU=a, OU=b"] {
        assert!(matches!(refusal(text), Refusal::Unserved(_)), "{text}");
    }
}

/// A certificate cut anywhere, or with bytes after it, doesn't read.
#[test]
fn a_malformed_certificate_is_refused() {
    let certificate =
        issue(&policy(&json!({"subject": "CN=x"})), &material(KeyKind::Ec)).expect("a certificate");
    for length in 0..certificate.len() {
        parse(&certificate[..length]).expect_err("a cut certificate");
    }
    parse(&[certificate, vec![0]].concat()).expect_err("bytes after the certificate");
}

/// RFC 5280 dates end with the year 9999.
#[test]
fn a_certificate_cannot_outlive_its_date_format() {
    let policy = policy(&json!({"subject": "CN=x"}));
    let key = material(KeyKind::Ec);
    let last = 253_402_300_799;
    let certificate = self_signed(&policy, &key, [0; 16], START, last).expect("the last second");
    assert_eq!(parse(&certificate).expect("it reads").not_after, last);
    self_signed(&policy, &key, [0; 16], START, last + 1).expect_err("the year 10000");
}

/// A PEM block reads back, other text around it doesn't matter, and a cut block is refused.
#[test]
fn pem_blocks_read_back() {
    let bytes: Vec<u8> = (0..100).collect();
    let text = pem("CERTIFICATE", &bytes);
    assert!(text.lines().all(|line| line.len() <= 64), "{text}");
    assert_eq!(
        read_pem(&format!(
            "Bag Attributes\n{text}\r\n{}",
            pem("PRIVATE KEY", b"k")
        )),
        Ok(vec![
            ("CERTIFICATE".to_owned(), bytes),
            ("PRIVATE KEY".to_owned(), b"k".to_vec())
        ])
    );
    for text in [
        "-----BEGIN CERTIFICATE-----\nAAAA",
        "-----BEGIN CERTIFICATE",
        "-----BEGIN CERTIFICATE-----\n*\n-----END CERTIFICATE-----",
    ] {
        read_pem(text).expect_err(text);
    }
}
