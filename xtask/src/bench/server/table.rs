use std::error::Error;
use std::path::Path;

use azure_double_cloud::CloudProfile;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::hmac;
use serde_json::{Value, json};

use super::{Instance, Measurements, Moment, Response, signed_in_tenant, succeeded, token};

const ACCOUNT: &str = "tablebenchmark";
const POINT: &str = "/tablebenchmark/Orchard(PartitionKey='north',RowKey='pear')";
const DATE: &str = "Thu, 01 Jan 2026 00:00:00 GMT";
const SUBSCRIPTION: &str = "00000000-0000-4000-9000-000000000001";

pub(super) fn requests(
    executable: &Path,
    samples: usize,
    measurements: &mut Measurements,
) -> Result<(), Box<dyn Error>> {
    let instance = Instance::start_with(executable, &["--table-port", "0"])?;
    let key = account(&instance)?;
    let fields = json!({"PartitionKey":"north","RowKey":"pear","Label":"Fruit","Active":true});
    let body = fields.to_string();
    let operations = [
        (
            "request: Table create table",
            "POST",
            "/tablebenchmark/Tables",
            r#"{"TableName":"Orchard"}"#,
            "",
            201,
            json!({"TableName":"Orchard"}),
        ),
        (
            "request: Table list tables",
            "GET",
            "/tablebenchmark/Tables",
            "",
            "",
            200,
            json!({"value":[{"TableName":"Orchard"}]}),
        ),
        (
            "request: Table insert entity",
            "POST",
            "/tablebenchmark/Orchard",
            body.as_str(),
            "Prefer: return-no-content\r\n",
            204,
            Value::Null,
        ),
        (
            "request: Table read entity",
            "GET",
            POINT,
            "",
            "",
            200,
            fields,
        ),
        (
            "request: Table delete entity",
            "DELETE",
            POINT,
            "",
            "If-Match: *\r\n",
            204,
            Value::Null,
        ),
        (
            "request: Table delete table",
            "DELETE",
            "/tablebenchmark/Tables('Orchard')",
            "",
            "",
            204,
            Value::Null,
        ),
    ];
    for _ in 0..samples {
        for (name, method, path, body, extra, status, expected) in &operations {
            let headers = signed(&key, path, body, extra);
            let started = Moment::now();
            let response = instance.request("table", method, path, &headers, body)?;
            checked(&response, *status, expected)?;
            measurements.add(name, started.until(response.ended));
            if *method == "DELETE" && *path == POINT {
                let headers = signed(&key, POINT, "", "");
                let absent = instance.request("table", "GET", POINT, &headers, "")?;
                checked(&absent, 404, &Value::Null)?;
                let error: Value = serde_json::from_slice(&absent.body)?;
                if error["odata.error"]["code"] != "EntityNotFound" {
                    return Err("the Table benchmark's entity deletion left another error".into());
                }
            }
        }
        let path = "/tablebenchmark/Tables";
        let headers = signed(&key, path, "", "");
        let empty = instance.request("table", "GET", path, &headers, "")?;
        checked(&empty, 200, &json!({"value":[]}))?;
    }
    Ok(())
}

fn account(instance: &Instance) -> Result<hmac::Key, Box<dyn Error>> {
    let cloud = CloudProfile::public();
    let mut tenant = signed_in_tenant();
    tenant["servicePrincipals"]
        .as_array_mut()
        .ok_or("no service principals")?
        .push(json!({
            "id":"00000000-0000-4000-8000-000000000009",
            "appId":"797f4846-ba00-4fd7-ba43-dac1f8f63013",
            "servicePrincipalNames":cloud.resource_manager_audiences,
        }));
    tenant["subscriptions"] = json!([{"subscriptionId":SUBSCRIPTION,
        "displayName":"Table Benchmark","state":"Enabled"}]);
    let imported = instance.send(
        "portal",
        "POST",
        "/api/management/tenants",
        &json!({"document":tenant}).to_string(),
    )?;
    succeeded("importing the Table benchmark tenant", &imported)?;
    let token = token(
        instance,
        &format!("{}/.default", cloud.resource_manager_audience()),
    )?;
    let group = format!("/subscriptions/{SUBSCRIPTION}/resourcegroups/table-benchmark");
    let created = arm(
        instance,
        &token,
        "PUT",
        &format!("{group}?api-version=2024-11-01"),
        r#"{"location":"westus"}"#,
    )?;
    checked(&created, 201, &Value::Null)?;
    let path = format!("{group}/providers/Microsoft.Storage/storageAccounts/{ACCOUNT}");
    let created = arm(
        instance,
        &token,
        "PUT",
        &format!("{path}?api-version=2026-09-01"),
        r#"{"location":"westus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}"#,
    )?;
    checked(&created, 200, &json!({"name":ACCOUNT}))?;
    let keys = arm(
        instance,
        &token,
        "POST",
        &format!("{path}/listKeys?api-version=2026-09-01"),
        "",
    )?;
    checked(&keys, 200, &Value::Null)?;
    let keys: Value = serde_json::from_slice(&keys.body)?;
    let value = keys["keys"][0]["value"]
        .as_str()
        .ok_or("the account returned no key")?;
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &STANDARD.decode(value)?))
}

fn arm(
    instance: &Instance,
    token: &str,
    method: &str,
    path: &str,
    body: &str,
) -> Result<Response, Box<dyn Error>> {
    let length = body.len();
    let headers = format!(
        "Authorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n"
    );
    instance.request("resourceManager", method, path, &headers, body)
}

fn signed(key: &hmac::Key, path: &str, body: &str, extra: &str) -> String {
    let signature = STANDARD.encode(hmac::sign(
        key,
        format!("{DATE}\n/{ACCOUNT}{path}").as_bytes(),
    ));
    let length = body.len();
    format!(
        "Authorization: SharedKeyLite {ACCOUNT}:{signature}\r\nx-ms-date: {DATE}\r\nx-ms-version: 2019-02-02\r\nContent-Type: application/json;odata=nometadata\r\nContent-Length: {length}\r\n{extra}"
    )
}

fn checked(response: &Response, status: u16, expected: &Value) -> Result<(), Box<dyn Error>> {
    if response.status != status {
        return Err(format!(
            "the Table benchmark answered {}, expected {status}: {}",
            response.status,
            String::from_utf8_lossy(&response.body)
        )
        .into());
    }
    if let Some(fields) = expected.as_object() {
        let actual: Value = serde_json::from_slice(&response.body)?;
        if fields
            .iter()
            .any(|(name, value)| actual.get(name) != Some(value))
        {
            return Err("the Table benchmark response did not preserve the expected data".into());
        }
    }
    Ok(())
}
