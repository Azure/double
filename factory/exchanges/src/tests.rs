use std::collections::BTreeMap;
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

use super::{Recording, Rules, Run, differences};

const RULES: &str = r#"{
    "description": "Made-up rules.",
    "redact": ["Authorization"],
    "connection": ["Transfer-Encoding"],
    "patterns": [{"pattern": "[0-9]{4}-[0-9]{2}-[0-9]{2}", "placeholder": "{day}"}],
    "headers": ["Server", "Content-Length"],
    "fixed": {"XUFAKq22sMUaZ2DhQfLfHA==": "A made-up digest."}
}"#;

fn run(endpoint: &str, account: &str) -> Run {
    Run {
        replacements: [("{endpoint}", endpoint), ("{account}", account)]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        secrets: vec!["key2026-01-02".to_owned()],
    }
}

/// An exchange as a driver writes it, whose response states its body's length.
fn raw(server: &str, body: &str) -> Value {
    json!({
        "request": {
            "method": "PUT",
            "target": "/box?restype=container",
            "headers": {"Authorization": "", "x-ms-date": "2026-01-02"},
            "length": 0,
            "body": "",
        },
        "response": {
            "status": 409,
            "headers": {
                "Server": server,
                "Transfer-Encoding": "chunked",
                "Content-Length": body.len().to_string(),
            },
            "length": body.len(),
            "body": body,
        },
    })
}

fn azure() -> Value {
    let body = "\u{feff}<Error><Code>Taken</Code><Detail>name on 2026-01-02</Detail></Error>";
    Rules::parse(RULES)
        .unwrap()
        .exchange(
            &raw("Azure", body),
            &run("https://name.blob.core.windows.net", "name"),
        )
        .unwrap()
}

fn double(server: &str, body: &str) -> Value {
    Rules::parse(RULES)
        .unwrap()
        .exchange(
            &raw(server, body),
            &run("http://127.0.0.1:7407/longer-name", "longer-name"),
        )
        .unwrap()
}

#[test]
fn an_exchange_keeps_no_secret_header_connection_header_or_changing_value() {
    let recorded = azure();
    assert_eq!(
        recorded["request"]["headers"]["authorization"],
        "{redacted}"
    );
    assert_eq!(recorded["request"]["headers"]["x-ms-date"], "{day}");
    assert!(
        recorded["response"]["headers"]
            .get("transfer-encoding")
            .is_none()
    );
    assert_eq!(
        recorded["response"]["body"],
        "\u{feff}<Error><Code>Taken</Code><Detail>{account} on {day}</Detail></Error>"
    );
}

#[test]
fn the_runs_values_are_replaced_longest_first() {
    let rules = Rules::parse(RULES).unwrap();
    let mut exchange = raw("Azure", "");
    exchange["response"]["body"] = json!("https://name.blob.core.windows.net/name");
    let recorded = rules
        .exchange(
            &exchange,
            &run("https://name.blob.core.windows.net", "name"),
        )
        .unwrap();
    assert_eq!(recorded["response"]["body"], "{endpoint}/{account}");
}

#[test]
fn a_secret_fails_the_exchange_also_inside_a_pattern_or_a_secret_header() {
    let rules = Rules::parse(RULES).unwrap();
    let names = run("https://name.blob.core.windows.net", "name");
    let mut in_body = raw("Azure", "");
    in_body["response"]["body"] = json!("a key2026-01-02");
    let mut in_header = raw("Azure", "");
    in_header["request"]["headers"]["Authorization"] = json!("key2026-01-02");
    let mut in_connection_header = raw("Azure", "");
    in_connection_header["response"]["headers"]["Transfer-Encoding"] = json!("key2026-01-02");
    let mut in_name = raw("Azure", "");
    in_name["response"]["headers"]["key2026-01-02"] = json!("");
    for exchange in [in_body, in_header, in_connection_header, in_name] {
        let error = rules.exchange(&exchange, &names).unwrap_err();
        assert!(error.ends_with(" holds a secret of the run"), "{error}");
        assert!(!error.contains("key2026-01-02"), "{error}");
    }
    let mut in_target = raw("Azure", "");
    in_target["request"]["target"] = json!("/box?sig=key2026-01-02");
    assert_eq!(
        rules.exchange(&in_target, &names).unwrap_err(),
        "the request target holds a secret of the run"
    );
}

#[test]
fn a_body_that_isnt_text_is_recorded_by_its_length() {
    let mut exchange = raw("Azure", "");
    exchange["request"]["body"] = Value::Null;
    exchange["request"]["length"] = json!(3);
    exchange["request"]["digest"] = json!("ABCD");
    exchange["request"]["headers"]["Content-Length"] = json!("3");
    let recorded = Rules::parse(RULES)
        .unwrap()
        .exchange(&exchange, &Run::default())
        .unwrap();
    assert_eq!(recorded["request"]["body"], "{3 bytes, SHA-256 ABCD}");
    assert_eq!(recorded["request"]["headers"]["content-length"], "3");
}

#[test]
fn exchanges_that_differ_only_in_replaced_values_are_equal_and_so_are_their_lengths() {
    let body =
        "\u{feff}<Error><Code>Taken</Code><Detail>longer-name on 2026-05-06</Detail></Error>";
    assert_eq!(
        differences(&[azure()], &[double("Azure", body)], &[]),
        [""; 0]
    );
}

#[test]
fn a_content_length_that_does_not_state_the_bodys_length_is_a_difference() {
    let body = "<Error><Code>Taken</Code></Error>";
    let correct = raw("Azure", body);
    let recorded = |exchange: &Value| {
        Rules::parse(RULES)
            .unwrap()
            .exchange(exchange, &run("https://name.blob.core.windows.net", "name"))
            .unwrap()
    };
    for length in ["5", "9000"] {
        let mut wrong = correct.clone();
        wrong["response"]["headers"]["Content-Length"] = json!(length);
        assert_eq!(
            differences(&[recorded(&correct)], &[recorded(&wrong)], &[]),
            [format!(
                "exchange 1 (PUT /box?restype=container) response.headers.content-length: \
                 Azure \"33\", Azure Double \"{length}\""
            )]
        );
    }
}

#[test]
fn each_part_with_another_value_is_a_difference_with_both_values() {
    let body = "<Error><Code>Busy</Code><Detail>longer-name on 2026-05-06</Detail></Error>";
    let found = differences(&[azure()], &[double("Double", body)], &[]);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        found[2],
        "exchange 1 (PUT /box?restype=container) response.headers.server: \
         Azure \"Azure\", Azure Double \"Double\""
    );
    assert!(found[0].contains("response.body: Azure \"\\u{feff}<Error><Code>Taken"));
    assert!(
        found[1].contains("response.headers.content-length: Azure \"71\", Azure Double \"67\"")
    );
}

#[test]
fn a_part_that_one_side_lacks_is_a_difference() {
    let mut ours = azure();
    ours["response"]["headers"]
        .as_object_mut()
        .unwrap()
        .remove("server");
    assert_eq!(
        differences(&[azure()], &[ours], &[]),
        [
            "exchange 1 (PUT /box?restype=container) response.headers.server: \
          Azure \"Azure\", Azure Double has none"
        ]
    );
}

#[test]
fn a_long_value_is_shown_from_where_it_differs() {
    let (mut theirs, mut ours) = (azure(), azure());
    theirs["response"]["body"] = json!(format!("{}<A /><B />", "x".repeat(400)));
    ours["response"]["body"] = json!(format!("{}<B /><A />", "x".repeat(400)));
    let found = differences(&[theirs], &[ours], &[]);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].ends_with(&format!(
            "Azure \"{0}<A /><B />\" from character 362, \
             Azure Double \"{0}<B /><A />\" from character 362",
            "x".repeat(39)
        )),
        "{}",
        found[0]
    );
}

#[test]
fn another_number_of_exchanges_is_one_difference_that_lists_the_requests() {
    assert_eq!(
        differences(&[azure()], &[], &[]),
        ["Azure answered 1 request (PUT /box?restype=container), and Azure Double 0 requests ()."]
    );
}

#[test]
fn a_recording_compares_a_recorded_case_and_passes_one_that_azure_skipped() {
    let rules = Rules::parse(RULES).unwrap();
    let recording = Recording {
        suite: "sample".to_owned(),
        region: "eastus".to_owned(),
        versions: [("Client".to_owned(), "1.2.3".to_owned())].into(),
        skipped: [("skipped".to_owned(), "Made up.".to_owned())].into(),
        cases: [("case".to_owned(), vec![azure()])].into(),
    };
    let installed: BTreeMap<_, _> = [("Client".to_owned(), "1.2.3".to_owned())].into();
    assert_eq!(
        recording.differences(&rules, "case", &[azure()], &installed),
        Ok(Vec::new())
    );
    assert_eq!(
        recording
            .differences(&rules, "case", &[], &installed)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        recording.differences(&rules, "skipped", &[], &installed),
        Ok(Vec::new())
    );
    assert_eq!(
        recording.differences(&rules, "new", &[], &installed),
        Ok(vec![
            "Azure's recording has no exchanges for the case. Record them with --azure.".to_owned()
        ])
    );
    let newer = [("Client".to_owned(), "1.2.4".to_owned())].into();
    for id in ["case", "new"] {
        assert_eq!(
            recording.differences(&rules, id, &[], &newer),
            Err(
                "Azure's recording is of Client 1.2.3, and the client is 1.2.4. \
                 Record it again with --azure to compare."
                    .to_owned()
            )
        );
    }
    assert_eq!(
        recording.differences(&rules, "skipped", &[], &newer),
        Ok(Vec::new())
    );
    let both = [("Client", "1.2.3"), ("Other", "9")]
        .map(|(name, version)| (name.to_owned(), version.to_owned()))
        .into();
    assert_eq!(
        recording.differences(&rules, "case", &[azure()], &both),
        Ok(Vec::new())
    );
    let other = [("Other".to_owned(), "9".to_owned())].into();
    assert_eq!(
        recording.differences(&rules, "case", &[azure()], &other),
        Err(
            "Azure's recording is of Client, and the suite states the release of none of them \
             for this client. Add the one this client uses to its `versions` in suite.toml to \
             compare."
                .to_owned()
        )
    );
}

#[test]
fn only_the_last_answer_to_a_request_asked_again_is_kept_when_the_rules_say_so() {
    let read = |target: &str, status: u16, body: &str| {
        let mut read = raw("Azure", body);
        read["request"]["method"] = json!("GET");
        read["request"]["target"] = json!(target);
        read["response"]["status"] = json!(status);
        read
    };
    let polled = [
        read("/box", 404, "wait"),
        read("/box", 404, "wait"),
        read("/box", 200, "done"),
    ];
    let all = Rules::parse(RULES).unwrap();
    assert_eq!(all.case(&polled, &Run::default()).unwrap().len(), 3);

    let last =
        Rules::parse(&RULES.replace("\"redact\"", "\"repeats\": \"last\", \"redact\"")).unwrap();
    let write = |status: u16, body: &str| {
        let mut write = raw("Azure", body);
        write["response"]["status"] = json!(status);
        write
    };
    let mut exchanges = polled.to_vec();
    // Two reads that differ only in a value a pattern replaces are two requests.
    exchanges.push(read("/box/2026-01-02", 200, "one day"));
    exchanges.push(read("/box/2026-03-04", 200, "another day"));
    // A request without a token and the same request with one are two requests.
    let mut challenged = read("/box/2026-03-04", 401, "challenge");
    challenged["request"]["headers"] = json!({"x-ms-date": "2026-01-02"});
    exchanges.insert(4, challenged);
    // A write asked again counts only after an answer that says to try again.
    exchanges.push(write(503, "busy"));
    exchanges.push(write(201, "made"));
    exchanges.push(write(201, "made again"));
    let kept = last.case(&exchanges, &Run::default()).unwrap();
    let bodies: Vec<_> = kept.iter().map(|kept| &kept["response"]["body"]).collect();
    assert_eq!(
        bodies,
        [
            "done",
            "one day",
            "challenge",
            "another day",
            "made",
            "made again"
        ]
    );

    // An answer that isn't kept is checked for secrets too.
    exchanges[0]["response"]["headers"]["x-ms-trace"] = json!("key2026-01-02");
    let error = last.case(&exchanges, &run("http://a", "a")).unwrap_err();
    assert_eq!(
        error,
        "the response header x-ms-trace holds a secret of the run"
    );
}

#[test]
fn the_pages_of_one_list_are_one_exchange_when_the_rules_name_them() {
    let page = |target: &str, body: &str| {
        let mut page = raw("Azure", body);
        page["request"]["target"] = json!(target);
        page
    };
    let pages = [
        page(
            "/items",
            r#"{"value":[{"b":1,"a":2}],"nextLink":"https://service/items?skip=1"}"#,
        ),
        page(
            "/items?skip=1",
            r#"{"value":[],"nextLink":"https://service/items?skip=2"}"#,
        ),
        page(
            "/items?skip=2",
            r#"{"value":[{"c":"2026-01-02"}],"nextLink":null}"#,
        ),
        page("/items", r#"{"value":[],"nextLink":null}"#),
        page(
            "/other",
            r#"{"value":[{"d":4}],"nextLink":null,"more":true}"#,
        ),
    ];
    // The pages are joined before a pattern replaces the date, which leaves a body that isn't JSON.
    let whole = r#"{"value":[{"b":1,"a":2},{"c":"{day}"}],"nextLink":null}"#;

    let apart = Rules::parse(RULES).unwrap();
    assert_eq!(apart.case(&pages, &Run::default()).unwrap().len(), 5);

    let named = r#""pages": {"items": "value", "next": "nextLink"}, "redact""#;
    let joined = Rules::parse(&RULES.replace("\"redact\"", named)).unwrap();
    let kept = joined.case(&pages, &Run::default()).unwrap();
    let bodies: Vec<_> = kept.iter().map(|kept| &kept["response"]["body"]).collect();
    assert_eq!(
        bodies,
        [
            whole,
            pages[3]["response"]["body"].as_str().unwrap(),
            pages[4]["response"]["body"].as_str().unwrap()
        ]
    );
    assert_eq!(kept[0]["request"]["target"], "/items");
    assert_eq!(
        kept[0]["response"]["headers"]["content-length"],
        whole.len().to_string()
    );
}

/// A `429` between two pages is dropped before the pages are joined, and a whole list that the
/// client reads again is dropped after. Both are still checked for secrets.
#[test]
fn a_page_asked_again_does_not_split_its_list() {
    let read = |target: &str, status: u16, body: &str| {
        let mut read = raw("Azure", body);
        read["request"]["method"] = json!("GET");
        read["request"]["target"] = json!(target);
        read["response"]["status"] = json!(status);
        read
    };
    let first = || {
        read(
            "/items",
            200,
            r#"{"value":[1],"nextLink":"https://s/items?skip=1"}"#,
        )
    };
    let second = |body: &str| read("/items?skip=1", 200, body);
    let mut exchanges = [
        first(),
        read("/items?skip=1", 429, "busy"),
        second(r#"{"value":[2],"nextLink":null}"#),
        first(),
        second(r#"{"value":[3],"nextLink":null}"#),
    ];
    let named = r#""pages": {"items": "value", "next": "nextLink"}, "redact""#;
    let every = RULES.replace("\"redact\"", named);
    let last = every.replace("\"redact\"", "\"repeats\": \"last\", \"redact\"");
    let run = run("http://account-q", "account-q");
    let bodies = |rules: &str| -> Vec<_> {
        let kept = Rules::parse(rules).unwrap().case(&exchanges, &run).unwrap();
        kept.iter()
            .map(|kept| kept["response"]["body"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(bodies(&last), [r#"{"value":[1,3],"nextLink":null}"#]);
    // Rules that keep every answer keep the refusal, which splits the list.
    assert_eq!(bodies(&every).len(), 4);

    exchanges[1]["response"]["headers"]["x-ms-trace"] = json!("key2026-01-02");
    let error = Rules::parse(&last)
        .unwrap()
        .case(&exchanges, &run)
        .unwrap_err();
    assert!(error.ends_with(" holds a secret of the run"), "{error}");
}

#[test]
fn a_secret_in_a_page_that_joining_drops_is_refused() {
    let named = r#""pages": {"items": "value", "next": "nextLink"}, "redact""#;
    let rules = Rules::parse(&RULES.replace("\"redact\"", named)).unwrap();
    let mut pages = [
        (
            "/items",
            r#"{"value":[],"nextLink":"https://s/items?skip=1"}"#,
        ),
        (
            "/items?skip=1",
            r#"{"value":[],"nextLink":"https://s/items?skip=2"}"#,
        ),
        ("/items?skip=2", r#"{"value":[],"nextLink":null}"#),
    ]
    .map(|(target, body)| {
        let mut page = raw("Azure", body);
        page["request"]["target"] = json!(target);
        page
    });
    let run = run("http://a", "a");
    assert_eq!(rules.case(&pages, &run).unwrap().len(), 1);

    pages[1]["response"]["headers"]["x-ms-trace"] = json!("key2026-01-02");
    let error = rules.case(&pages, &run).unwrap_err();
    assert!(error.ends_with(" holds a secret of the run"), "{error}");
}

#[test]
fn the_items_of_an_unordered_list_are_compared_in_the_order_of_their_comparable_text() {
    let list = |target: &str, body: &str| {
        let mut list = raw("Azure", body);
        list["request"]["target"] = json!(target);
        list
    };
    // The service lists versions by identifiers it makes up, which the pattern replaces.
    let one = r#"{"value":[{"id":"2026-01-02","kind":"b"},{"id":"2026-03-04","kind":"a"}],"nextLink":null}"#;
    let other = r#"{"value":[{"id":"2026-05-06","kind":"a"},{"id":"2026-07-08","kind":"b"}],"nextLink":null}"#;
    let named =
        r#""pages": {"items": "value", "next": "nextLink", "unordered": ["/versions$"]}, "redact""#;
    let rules = Rules::parse(&RULES.replace("\"redact\"", named)).unwrap();
    let body = |target: &str, body: &str| {
        rules.case(&[list(target, body)], &Run::default()).unwrap()[0]["response"]["body"].clone()
    };
    let sorted =
        r#"{"value":[{"id":"{day}","kind":"a"},{"id":"{day}","kind":"b"}],"nextLink":null}"#;
    assert_eq!(body("/box/versions", one), sorted);
    assert_eq!(body("/box/versions", other), sorted);
    assert_ne!(body("/box", one), body("/box", other));

    let bad = named.replace("/versions$", "(");
    assert!(
        Rules::parse(&RULES.replace("\"redact\"", &bad))
            .unwrap_err()
            .starts_with("invalid rules")
    );
}

/// HTTP gives a 204 answer no body. Azure states a length of 0 for it, and the HTTP library of
/// another server leaves the length out, so rules that name the status don't record the length.
#[test]
fn the_length_of_an_answer_without_a_body_isnt_recorded_when_the_rules_name_its_status() {
    let answer = |status: u64, headers: Value| {
        json!({
            "request": {"method": "DELETE", "target": "/box", "headers": {}, "length": 0, "body": ""},
            "response": {"status": status, "headers": headers, "length": 0, "body": ""},
        })
    };
    let rules = Rules::parse(
        r#"{"description": "", "redact": [], "connection": [], "patterns": [], "bodiless": [204]}"#,
    )
    .unwrap();
    let recorded = |raw: &Value| rules.exchange(raw, &Run::default()).unwrap();
    let stated = recorded(&answer(204, json!({"Content-Length": "0"})));
    assert_eq!(stated, recorded(&answer(204, json!({}))));
    assert_eq!(stated["response"]["headers"], json!({}));
    // An answer with another status keeps its length.
    let created = recorded(&answer(201, json!({"Content-Length": "0"})));
    assert_eq!(created["response"]["headers"]["content-length"], "0");
    // Rules that name no status keep the length of a 204 too.
    let kept = Rules::parse(RULES)
        .unwrap()
        .exchange(
            &answer(204, json!({"Content-Length": "0"})),
            &Run::default(),
        )
        .unwrap();
    assert_eq!(kept["response"]["headers"]["content-length"], "0");
}

#[test]
fn a_digest_is_replaced_only_for_a_body_that_differs_in_each_run() {
    let rules = Rules::parse(
        r#"{
            "description": "Made-up rules.",
            "redact": [],
            "connection": [],
            "patterns": [
                {"pattern": "[0-9]{18}", "placeholder": "{unique}"},
                {"pattern": "^[a-z]{8}$", "placeholder": "{digest}", "body": "{unique}"}
            ]
        }"#,
    )
    .unwrap();
    let headers = |sent: &str, received: &str| {
        let message = |body: &str| json!({"headers": {"digest": "abcdefgh"}, "body": body});
        let raw = json!({"request": message(sent), "response": message(received)});
        let exchange = rules.exchange(&raw, &Run::default()).unwrap();
        ["request", "response"].map(|side| exchange[side]["headers"]["digest"].clone())
    };
    let changing = "text 123456789012345678";
    assert_eq!(headers("text", "abcdefgh"), ["abcdefgh", "abcdefgh"]);
    assert_eq!(headers(changing, ""), ["{digest}", "{digest}"]);
    assert_eq!(headers("", changing), ["{digest}", "{digest}"]);
}

/// The rules of the Queue Storage suites replace a pop receipt only when the whole value has one of
/// the two forms that Azure gave, so the comparison sees any other value as the client sent it.
/// The shorter form holds 20 bytes, so the character before its `=` ends in two zero bits. Queue
/// Storage refuses a receipt with other bits there, because it isn't Base64 text.
#[test]
fn only_a_whole_pop_receipt_of_an_observed_form_is_replaced() {
    let digits = "bcdefghijklmnopq";
    let received = format!("AgAAAAMAAAAAAAAA{}o=", &digits[..10]);
    let updated = format!("AwAAAAMAAAAAAAAA{digits}");
    let escaped = received.replace('=', "%3D").replace('b', "%2F");
    for text in [
        include_str!("../../../tests/acceptance/storage/exchange-rules.json"),
        include_str!("../../../tests/acceptance/storage/javascript/exchange-rules.json"),
    ] {
        let rules = Rules::parse(text).unwrap();
        let places = |receipt: &str| {
            let mut exchange = raw("Azure", &format!("<PopReceipt>{receipt}</PopReceipt>"));
            exchange["response"]["headers"]["x-ms-popreceipt"] = json!(receipt);
            let mut kept = Vec::new();
            for rest in ["", "&visibilitytimeout=0"] {
                exchange["request"]["target"] = json!(format!("/m?popreceipt={receipt}{rest}"));
                let run = run("http://account-q", "account-q");
                let normal = rules.exchange(&exchange, &run).unwrap();
                let target = normal["request"]["target"].as_str().unwrap();
                let value = target.strip_prefix("/m?popreceipt=").unwrap();
                kept.push(value.strip_suffix(rest).unwrap().to_owned());
                kept.push(text_of(&normal["response"]["headers"]["x-ms-popreceipt"]));
                let body = text_of(&normal["response"]["body"]);
                let body = body.strip_prefix("<PopReceipt>").unwrap();
                kept.push(body.strip_suffix("</PopReceipt>").unwrap().to_owned());
            }
            kept
        };
        for receipt in [&received, &updated] {
            assert_eq!(places(receipt), ["{pop-receipt}"; 6], "{receipt}");
        }
        // A client escapes a receipt in an address only.
        assert_eq!(places(&escaped)[0], "{pop-receipt}");
        assert_eq!(places(&escaped)[3], "{pop-receipt}");
        for last in ["p", "q", "r"] {
            let malformed = received.replace("o=", &format!("{last}="));
            assert_eq!(places(&malformed), [malformed.as_str(); 6]);
            let malformed = escaped.replace("o%3D", &format!("{last}%3D"));
            assert_eq!(places(&malformed), [malformed.as_str(); 6]);
        }
        for receipt in [
            updated[..31].to_owned(),
            format!("{updated}r"),
            format!("{updated}="),
            received[..27].to_owned(),
            format!("{}=", &received[..26]),
            format!("{received}="),
            format!("{received}r"),
            updated.replacen("Aw", "Bw", 1),
            "invalid".to_owned(),
        ] {
            assert_eq!(places(&receipt), [receipt.as_str(); 6]);
        }
    }
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

#[test]
fn a_rules_file_with_an_unknown_field_or_a_bad_pattern_is_refused() {
    let unknown = RULES.replace("\"redact\"", "\"exceptions\": [], \"redact\"");
    assert!(
        Rules::parse(&unknown)
            .unwrap_err()
            .starts_with("invalid rules")
    );
    let bad = RULES.replace("[0-9]{4}-", "(");
    assert!(
        Rules::parse(&bad)
            .unwrap_err()
            .starts_with("invalid pattern")
    );
}

/// A known difference requires Azure Double's own answer: Azure's answer is a difference there,
/// and so is any other change of the same part.
#[test]
fn a_known_difference_requires_the_answer_the_rules_name() {
    let mut file: Value = serde_json::from_str(RULES).unwrap();
    file["known"] = json!([
        {"part": "response.headers.server", "azure": "Azure", "double": "Double", "reason": ""},
        {"part": "response.body", "azure": "<Code>Taken<", "double": "<Code>Kept<", "reason": ""},
    ]);
    let rules = Rules::parse(&file.to_string()).unwrap();
    let recording = Recording {
        suite: "sample".to_owned(),
        region: "eastus".to_owned(),
        versions: BTreeMap::new(),
        skipped: BTreeMap::new(),
        cases: [("case".to_owned(), vec![azure()])].into(),
    };
    let found = |server: &str, code: &str| {
        let mut ours = azure();
        ours["response"]["headers"]["server"] = json!(server);
        ours["response"]["body"] = json!(
            ours["response"]["body"]
                .as_str()
                .unwrap()
                .replace("Taken", code)
        );
        recording
            .differences(&rules, "case", &[ours], &BTreeMap::new())
            .unwrap()
    };
    assert_eq!(found("Double", "Kept"), [""; 0]);
    assert_eq!(
        found("Azure", "Kept"),
        [
            "exchange 1 (PUT /box?restype=container) response.headers.server: Azure with the \
          known differences \"Double\", Azure Double \"Azure\""
        ]
    );
    assert_eq!(found("Double", "Taken").len(), 1);
    assert_eq!(found("Double", "Other").len(), 1);
}

#[test]
fn a_known_difference_outside_a_response_or_without_a_text_is_refused() {
    for (part, azure, error) in [
        (
            "request.body",
            "a",
            "request.body isn't a response's header or body",
        ),
        (
            "response.status",
            "409",
            "response.status isn't a response's header or body",
        ),
        ("response.body", "", "response.body has no Azure text"),
    ] {
        let mut file: Value = serde_json::from_str(RULES).unwrap();
        file["known"] = json!([{"part": part, "azure": azure, "double": "b", "reason": ""}]);
        assert_eq!(
            Rules::parse(&file.to_string()).unwrap_err(),
            format!("invalid known difference: {error}")
        );
    }
}

/// A made-up key, as long as a storage account's and with both symbols of Base64.
const KEY: &str =
    "c3ludGhldGljLWtleS1mb3ItdGVzdHMtb25seS0rLz8+Pj8/Pz8+Pj4rKysvLy8vPz8/Pz4+Pj4rKysvLy8vPw==";

fn recording(exchange: Value) -> Recording {
    Recording {
        suite: "sample".to_owned(),
        region: "eastus".to_owned(),
        versions: [("Client".to_owned(), "1.2.3".to_owned())].into(),
        skipped: [(
            "left-out".to_owned(),
            "Azure's clock can't be moved.".to_owned(),
        )]
        .into(),
        cases: [("case".to_owned(), vec![exchange])].into(),
    }
}

/// What the check finds in a recording whose response has `body`, when `private` is the run's.
fn found(body: &str, private: &[&str]) -> Result<(), String> {
    let mut exchange = azure();
    exchange["response"]["body"] = json!(body);
    let private: Vec<_> = private.iter().map(|value| (*value).to_owned()).collect();
    recording(exchange).check(&Rules::parse(RULES).unwrap(), &private)
}

#[test]
fn a_recording_with_only_listed_headers_and_words_can_be_public() {
    let body = "<Error><Code>ContainerAlreadyExists</Code><Uri>{endpoint}/box?restype=container\
                </Uri><Digest>XUFAKq22sMUaZ2DhQfLfHA==</Digest></Error>";
    assert_eq!(found(body, &[KEY, "name0123"]), Ok(()));
}

/// Each encoding in which a message can carry a value, on its own and inside another.
#[test]
fn a_recording_holds_no_private_value_in_any_encoding() {
    let base64 = |text: &str| STANDARD.encode(text);
    let percent = |text: &str| utf8_percent_encode(text, NON_ALPHANUMERIC).to_string();
    let hexadecimal = |text: &[u8]| -> String {
        text.iter().fold(String::new(), |mut all, byte| {
            write!(all, "{byte:02x}").unwrap();
            all
        })
    };
    let json = |text: &str| text.replace('+', "\\u002B").replace('/', "\\/");
    let xml = |text: &str| text.replace('+', "&#x2B;").replace('/', "&#47;");
    let separated = |text: &str, separator: &str| -> String {
        let pairs: Vec<_> = text.as_bytes().chunks(2).collect();
        String::from_utf8(pairs.join(separator.as_bytes())).unwrap()
    };
    let name = "name-of-the-run";
    let bodies = [
        KEY.to_owned(),
        KEY.trim_end_matches('=').to_owned(),
        KEY.replace('+', "-").replace('/', "_"),
        KEY.to_uppercase(),
        percent(KEY),
        percent(&percent(KEY)),
        json(KEY),
        xml(KEY),
        base64(KEY),
        base64(&format!("user:{KEY}")),
        format!("x{}", base64(KEY)),
        percent(&base64(KEY)),
        base64(&percent(KEY)),
        hexadecimal(KEY.as_bytes()),
        hexadecimal(&STANDARD.decode(KEY).unwrap()),
        separated(KEY, "\r\n"),
        separated(KEY, "\0"),
        separated(KEY, r"\r\n"),
        separated(KEY, r"\t"),
        separated(&hexadecimal(KEY.as_bytes()), "-"),
        separated(&hexadecimal(&STANDARD.decode(KEY).unwrap()), " "),
        name.to_owned(),
        name.to_uppercase(),
        base64(name),
        base64(&format!("ab{name}")),
        name.replace('-', "%2D"),
        hexadecimal(name.as_bytes()),
    ];
    for body in bodies {
        let error = "The response.body in exchange 1 of the case case holds a private value of the \
                     run, so the recording can't be public";
        assert_eq!(
            found(&format!("a <B>{body}</B>"), &[KEY, name]),
            Err(error.to_owned()),
            "{body}"
        );
    }
}

/// A value that the run doesn't know is recognized by its form, and the error doesn't repeat it.
#[test]
fn a_recording_holds_no_value_that_looks_private() {
    for (body, form) in [
        ("id 01234567-89AB-cdef-0123-456789abcdef", "a GUID"),
        ("0123456789ab%63def", "an encoded value"),
        ("addr=192.0.2.7;", "an IP address"),
        ("addr=2001:db8:0:1::7;", "an IP address"),
        ("addr=2001:db8::7;", "an IP address"),
        ("by someone@example", "an email address"),
        ("by someone@{endpoint}", "an email address"),
        ("by someone%40%65xample", "an email address"),
        ("https://made-up.vault.azure.net/", "a host name"),
        ("https://made-up:8080/", "a host name"),
        ("from made-up.blob.core.windows.net", "a host name"),
        ("from made-up.example", "a host name"),
        ("from made-up.example.cloud.", "a host name"),
        ("from made-up.xn--p1ai", "a host name"),
        ("sig=dGhpcyBpcyBtYWRlIHVwIDEyMw==", "an encoded value"),
        (
            "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9.e30",
            "an encoded value",
        ),
        ("machine-0123456789abcdef", "an encoded value"),
        ("receipt 638000000000000000", "an encoded value"),
        ("ND0aAGlVeJ8=", "an encoded value"),
    ] {
        let error = found(body, &[]).expect_err(body);
        assert_eq!(
            error,
            format!(
                "The response.body in exchange 1 of the case case holds {form}, so the recording \
                 can't be public"
            ),
            "{body}"
        );
    }
    // No domain starts with a symbol.
    assert_eq!(found("the symbols !@#$%^&*()", &[]), Ok(()));
}

/// Every text of a recording is checked, and a header with a value only if the rules list it.
#[test]
fn every_part_of_a_recording_is_checked() {
    let rules = Rules::parse(RULES).unwrap();
    let check = |recording: &Recording| recording.check(&rules, &["private-name".to_owned()]);
    assert_eq!(check(&recording(azure())), Ok(()));

    for part in [
        "/request/method",
        "/request/target",
        "/request/body",
        "/request/headers/x-ms-date",
        "/response/status",
        "/response/body",
        "/response/headers/server",
    ] {
        let mut exchange = azure();
        *exchange.pointer_mut(part).unwrap() = json!("a private-name");
        let error = check(&recording(exchange)).unwrap_err();
        assert!(error.contains(" a private value of the run"), "{error}");
    }

    let text = || "private-name".to_owned();
    let changes: [fn(&mut Recording, String); 5] = [
        |recording, text| recording.region = text,
        |recording, text| {
            recording.versions.insert("Other".to_owned(), text);
        },
        |recording, text| {
            recording.skipped.insert("left-out".to_owned(), text);
        },
        |recording, text| {
            recording.cases.insert(text, Vec::new());
        },
        |recording, text| recording.cases.get_mut("case").unwrap()[0]["request"][text] = json!(""),
    ];
    for change in changes {
        let mut recording = recording(azure());
        change(&mut recording, text());
        let error = check(&recording).unwrap_err();
        assert!(error.contains(" a private value of the run"), "{error}");
    }

    let mut other = azure();
    other["response"]["headers"]["x-owner"] = json!("someone");
    assert_eq!(
        check(&recording(other.clone())),
        Err(
            "The response.headers.x-owner in exchange 1 of the case case is a header that the \
             rules don't list, so the recording can't be public"
                .to_owned()
        )
    );
    other["response"]["headers"]["x-owner"] = json!("\"{owner}\"");
    assert_eq!(check(&recording(other.clone())), Ok(()));
    other["note"] = json!("someone");
    let mut in_place_of_an_object = azure();
    in_place_of_an_object["request"] = json!("someone");
    let mut in_a_list = azure();
    in_a_list["response"] = json!(["someone"]);
    let mut incomplete = azure();
    incomplete.as_object_mut().unwrap().remove("response");
    for exchange in [
        other,
        in_place_of_an_object,
        in_a_list,
        incomplete,
        json!("someone"),
        json!(["someone"]),
    ] {
        assert_eq!(
            check(&recording(exchange)),
            Err(
                "The recording can't be public, because exchange 1 of the case case isn't one \
                 object with a request and a response"
                    .to_owned()
            )
        );
    }
}

/// The run's secrets are looked for in every encoding also before anything is replaced, so a
/// pattern can't hide one.
#[test]
fn an_encoded_secret_fails_the_exchange() {
    let run = Run {
        secrets: vec![KEY.to_owned()],
        ..Run::default()
    };
    let mut exchange = raw("Azure", "");
    exchange["request"]["target"] = json!(format!(
        "/box?sig={}",
        utf8_percent_encode(KEY, NON_ALPHANUMERIC)
    ));
    assert_eq!(
        Rules::parse(RULES).unwrap().exchange(&exchange, &run),
        Err("the request target holds a secret of the run".to_owned())
    );
}
