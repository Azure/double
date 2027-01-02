use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;
use serde_json::{Value, json};

use super::{BIN, Instance, queue, send};
use crate::support::instance::Answer;

#[test]
fn table_names_and_encoded_entity_keys_round_trip_over_http() {
    let (_server, send) = start();

    for (table, partition, encoded_partition, row, encoded_row, active) in [
        (
            "Riverbank",
            "west",
            "west",
            "red apple",
            "red%20apple",
            true,
        ),
        (
            "Hillside",
            "west',RowKey='east",
            "west'',RowKey=''east",
            "grower's pear",
            "grower''s%20pear",
            false,
        ),
    ] {
        let created = send(
            "POST",
            "/Tables",
            &[],
            json!({"TableName": table}).to_string().as_bytes(),
        );
        assert_eq!(created.status, 201, "{}", created.text());
        assert_eq!(created.json()["TableName"], table);
        let fields =
            json!({"PartitionKey": partition, "RowKey": row, "Active": active, "Label": "Fruit"});
        let inserted = send(
            "POST",
            &format!("/{table}"),
            &[("Prefer", "return-no-content")],
            fields.to_string().as_bytes(),
        );
        assert_eq!(inserted.status, 204, "{}", inserted.text());
        let point = format!("/{table}(PartitionKey='{encoded_partition}',RowKey='{encoded_row}')");
        let read = send("GET", &point, &[], &[]);
        assert_eq!(read.status, 200, "{}", read.text());
        assert_eq!(read.json()["PartitionKey"], partition);
        assert_eq!(read.json()["RowKey"], row);
        assert_eq!(read.json()["Active"], active);
        let tag = read.header("etag").expect("the current ETag");
        assert_preserved(
            &send("GET", &point, &[("If-Match", "*")], &[]),
            tag,
            &fields,
        );
        let duplicate =
            json!({"PartitionKey": partition, "RowKey": row, "Active": !active, "Label": "Other"});
        let refused = send(
            "POST",
            &format!("/{table}"),
            &[("Prefer", "return-no-content")],
            duplicate.to_string().as_bytes(),
        );
        assert_error(&refused, 409, "EntityAlreadyExists");

        assert_error(
            &send("DELETE", &point, &[], &[]),
            400,
            "MissingRequiredHeader",
        );
        assert_preserved(&send("GET", &point, &[], &[]), tag, &fields);
        assert_error(
            &send("DELETE", &point, &[("If-Match", "W/\"0-0\"")], &[]),
            412,
            "UpdateConditionNotSatisfied",
        );
        assert_preserved(&send("GET", &point, &[], &[]), tag, &fields);
        assert_eq!(
            send("DELETE", &point, &[("If-Match", tag)], &[]).status,
            204
        );
        assert_error(&send("GET", &point, &[], &[]), 404, "EntityNotFound");
    }

    let listed = send("GET", "/Tables", &[], &[]);
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(
        listed.json()["value"],
        json!([{"TableName": "Hillside"}, {"TableName": "Riverbank"}])
    );
    assert_eq!(send("DELETE", "/Tables('Riverbank')", &[], &[]).status, 204);
    assert_eq!(
        send("GET", "/Tables", &[], &[]).json()["value"],
        json!([{"TableName": "Hillside"}])
    );
}

#[test]
fn table_checks_explicit_odata_types_before_storing_an_entity() {
    let (_server, send) = start();
    let created = send("POST", "/Tables", &[], br#"{"TableName":"Orchard"}"#);
    assert_eq!(created.status, 201, "{}", created.text());
    let fields = json!({
        "PartitionKey": "north", "RowKey": "pear",
        "Label": "Fruit", "Label@odata.type": "Edm.String",
        "Active": true, "Active@odata.type": "Edm.Boolean",
    });
    let insert = |fields: &Value| {
        send(
            "POST",
            "/Orchard",
            &[("Prefer", "return-no-content")],
            fields.to_string().as_bytes(),
        )
    };
    let inserted = insert(&fields);
    assert_eq!(inserted.status, 204, "{}", inserted.text());
    let etag = inserted.header("etag").expect("the inserted ETag");
    assert_preserved(
        &send(
            "GET",
            "/Orchard(PartitionKey='north',RowKey='pear')",
            &[],
            &[],
        ),
        etag,
        &json!({"PartitionKey": "north", "RowKey": "pear", "Label": "Fruit", "Active": true}),
    );

    let rejected = [
        json!({"PartitionKey":"north","RowKey":"apple","Active":"true","Active@odata.type":"Edm.Boolean"}),
        json!({"PartitionKey":"north","RowKey":"apple","Label@odata.type":"Edm.String"}),
    ];
    for fields in &rejected {
        assert_error(&insert(fields), 501, "NotImplemented");
        assert_error(
            &send(
                "GET",
                "/Orchard(PartitionKey='north',RowKey='apple')",
                &[],
                &[],
            ),
            404,
            "EntityNotFound",
        );
    }
}

#[test]
fn table_refuses_entities_beyond_the_string_and_property_limits() {
    let (_server, send) = start();
    let created = send("POST", "/Tables", &[], br#"{"TableName":"Orchard"}"#);
    assert_eq!(created.status, 201, "{}", created.text());
    let entity = |row: &str, custom: &[(String, String)]| {
        let mut fields = json!({"PartitionKey": "north", "RowKey": row});
        for (name, value) in custom {
            fields[name] = json!(value);
            // Annotations describe a property and don't count as one.
            fields[format!("{name}@odata.type")] = json!("Edm.String");
        }
        fields
    };
    let label = |value: String| vec![("Label".to_owned(), value)];
    let numbered = |count: usize| -> Vec<_> {
        (0..count)
            .map(|index| (format!("P{index}"), "Fruit".to_owned()))
            .collect()
    };
    // U+1F350 takes two UTF-16 code units.
    let cases = [
        ("longest", label("x".repeat(32_768)), None),
        ("paired", label("\u{1f350}".repeat(16_384)), None),
        ("widest", numbered(252), None),
        (
            "long",
            label("x".repeat(32_769)),
            Some("PropertyValueTooLarge"),
        ),
        (
            "overpaired",
            label(format!("{}x", "\u{1f350}".repeat(16_384))),
            Some("PropertyValueTooLarge"),
        ),
        ("wide", numbered(253), Some("TooManyProperties")),
    ];
    for (row, custom, refusal) in cases {
        let fields = entity(row, &custom);
        let inserted = send(
            "POST",
            "/Orchard",
            &[("Prefer", "return-no-content")],
            fields.to_string().as_bytes(),
        );
        let point = format!("/Orchard(PartitionKey='north',RowKey='{row}')");
        let read = send("GET", &point, &[], &[]);
        if let Some(code) = refusal {
            assert_error(&inserted, 400, code);
            assert_error(&read, 404, "EntityNotFound");
        } else {
            assert_eq!(inserted.status, 204, "{row}: {}", inserted.text());
            assert_eq!(read.status, 200, "{row}: {}", read.text());
            for (name, value) in &custom {
                assert_eq!(read.json()[name], *value, "{row}");
            }
        }
    }
}

#[test]
fn management_refuses_entities_beyond_the_string_and_property_limits() {
    let (server, send) = start();
    let root = "/api/management/storage/accounts";
    let get = |path: &str| {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 200, "{}", answer.text());
        serde_json::from_slice::<Value>(&answer.body).expect("management JSON")
    };
    let account = get(root)[0]["etag"]
        .as_str()
        .expect("account version")
        .replace('"', "");
    let tables = format!("{root}/orchardfixture/tables");
    let table = format!("{tables}/Orchard");
    let body = json!({"accountVersion": account}).to_string();
    assert_eq!(server.call("PUT", &table, None, Some(&body)).status, 200);
    let version = get(&format!("{tables}?accountVersion={account}"))[0]["etag"]
        .as_str()
        .expect("table version")
        .replace('"', "");
    let numbered = |count: usize| -> Value {
        (0..count)
            .map(|index| (format!("P{index}"), json!("Fruit")))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let cases = [
        ("widest", numbered(252), None),
        (
            "long",
            json!({"Label": "x".repeat(32_769)}),
            Some("PropertyValueTooLarge"),
        ),
        ("wide", numbered(253), Some("TooManyProperties")),
    ];
    for (row, properties, refusal) in cases {
        let input = json!({
            "accountVersion": account, "tableVersion": version,
            "partition": "north", "row": row, "properties": properties
        });
        let inserted = server.call(
            "PUT",
            &format!("{table}/entity"),
            None,
            Some(&input.to_string()),
        );
        let read = send(
            "GET",
            &format!("/Orchard(PartitionKey='north',RowKey='{row}')"),
            &[],
            &[],
        );
        if let Some(code) = refusal {
            assert_eq!(inserted.status, 400, "{row}: {}", inserted.text());
            assert!(inserted.text().contains(code), "{row}: {}", inserted.text());
            assert_error(&read, 404, "EntityNotFound");
        } else {
            assert_eq!(inserted.status, 200, "{row}: {}", inserted.text());
            assert_eq!(read.status, 200, "{row}: {}", read.text());
        }
    }
}

#[test]
fn table_answers_do_not_name_another_storage_service() {
    let (server, signed) = start();
    let version = [("x-ms-version", "2019-02-02")];
    let port = server.port("table");
    let unsigned = send(port, "GET", "/orchardfixture/Tables", &version, &[]);

    for (answer, status) in [
        (signed("GET", "/Tables", &[], &[]), 200),
        (unsigned, 401),
        (signed("GET", "/Tables?$top=1", &[], &[]), 501),
    ] {
        assert_eq!(answer.status, status, "{}", answer.text());
        assert_eq!(answer.header("server"), None, "{status}");
        assert_eq!(answer.header("cache-control"), None, "{status}");
    }
}

type TableRequest = dyn Fn(&str, &str, &[(&str, &str)], &[u8]) -> Answer;

fn start() -> (Instance, Box<TableRequest>) {
    let server = Instance::start(BIN, &["--table-port", "0"]);
    let port = server.port("table");
    let account = "orchardfixture";
    let keys = queue::create_account(&server, account);
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys[0]);
    let request = move |method: &str, suffix: &str, headers: &[(&str, &str)], body: &[u8]| {
        let path = format!("/{account}{suffix}");
        let date = "Thu, 01 Jan 2026 00:00:00 GMT";
        let signed = format!("{date}\n/{account}{path}");
        let signature = STANDARD.encode(hmac::sign(&key, signed.as_bytes()));
        let authorization = format!("SharedKeyLite {account}:{signature}");
        let mut all = vec![
            ("Authorization", authorization.as_str()),
            ("x-ms-date", date),
            ("x-ms-version", "2019-02-02"),
            ("Content-Type", "application/json;odata=nometadata"),
        ];
        all.extend_from_slice(headers);
        send(port, method, &path, &all, body)
    };
    (server, Box::new(request))
}

#[track_caller]
fn assert_preserved(answer: &Answer, etag: &str, fields: &Value) {
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.header("etag"), Some(etag));
    let entity = answer.json();
    for (field, expected) in fields.as_object().expect("entity fields") {
        assert_eq!(&entity[field], expected);
    }
}

#[track_caller]
fn assert_error(answer: &Answer, status: u16, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(answer.json()["odata.error"]["code"], code);
}

#[test]
fn management_preserves_typed_entity_values_and_checks_both_table_and_row_versions() {
    let (server, send) = start();
    let root = "/api/management/storage/accounts";
    let get = |path: &str| {
        let answer = server.call("GET", path, None, None);
        assert_eq!(answer.status, 200, "{}", answer.text());
        serde_json::from_slice::<Value>(&answer.body).expect("management JSON")
    };
    let account = get(root)[0]["etag"]
        .as_str()
        .expect("account version")
        .replace('"', "");
    let path = format!("{root}/orchardfixture/tables");
    let list = || get(&format!("{path}?accountVersion={account}"));
    let table = format!("{path}/Orchard");
    let body = json!({"accountVersion": account}).to_string();
    let create = || server.call("PUT", &table, None, Some(&body));
    assert_eq!(create().status, 200);
    assert_eq!(create().status, 409);
    let tables = list();
    assert_eq!(tables[0]["table"], "Orchard");
    let version = tables[0]["etag"]
        .as_str()
        .expect("table version")
        .replace('"', "");
    let item = format!("{table}/entity");
    let scope = json!({
        "accountVersion": account, "tableVersion": version, "partition": "west", "row": "apple & pear"
    });
    let mut input = scope.clone();
    input["properties"] = json!({"Active": false, "Label": "true"});
    let entity = input.to_string();
    let insert = || server.call("PUT", &item, None, Some(&entity));
    assert_eq!(insert().status, 200);
    assert_eq!(insert().status, 409);
    let point = "/Orchard(PartitionKey='west',RowKey='apple%20%26%20pear')";
    let signed = send("GET", point, &[], &[]);
    assert_eq!(signed.status, 200, "{}", signed.text());
    assert_eq!(signed.json()["Active"], false);
    assert_eq!(signed.json()["Label"], "true");
    let query = format!(
        "{item}?accountVersion={account}&tableVersion={version}&partition=west&row=apple%20%26%20pear"
    );
    let listed = get(&query);
    assert_eq!(listed["entity"]["Active"], false);
    let deleted = send("DELETE", point, &[("If-Match", "*")], &[]);
    assert_eq!(deleted.status, 204);
    assert_eq!(insert().status, 200);
    let delete = |etag| server.call("DELETE", &item, etag, Some(&scope.to_string()));
    assert_eq!(delete(listed["etag"].as_str()).status, 412);
    assert_eq!(delete(get(&query)["etag"].as_str()).status, 204);
    let delete = || server.call("DELETE", &table, tables[0]["etag"].as_str(), Some(&body));
    assert_eq!(delete().status, 204);
    assert_eq!(list(), json!([]));
    assert_eq!(create().status, 200);
    assert_eq!(delete().status, 412);
    assert_eq!(insert().status, 412);
}
