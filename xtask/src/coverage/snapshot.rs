//! The operations snapshot: each pinned specification's operations, read once from the specs
//! repository and checked in, so the coverage check runs offline.

use std::process::Command;

use serde_json::{Value, json};

use super::pins::Pin;

/// The raw file host of the specs repository.
const RAW: &str = "https://raw.githubusercontent.com/Azure/azure-rest-api-specs";
/// The HTTP methods a path item of an `OpenAPI` 2.0 document can hold, in lowercase.
const METHODS: [&str; 7] = ["get", "put", "post", "patch", "delete", "head", "options"];

/// One operation of a specification file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Operation {
    pub(crate) id: String,
    pub(crate) method: String,
    pub(crate) path: String,
    pub(crate) file: String,
    /// The line of the operation's `operationId` in the file.
    pub(crate) line: u64,
}

/// One pinned specification as the snapshot records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) short: String,
    pub(crate) commit: String,
    pub(crate) api_version: String,
    pub(crate) files: Vec<String>,
    pub(crate) operations: Vec<Operation>,
}

impl Spec {
    /// Whether the snapshot entry was read for `pin`'s commit, version, and files.
    pub(crate) fn matches(&self, pin: &Pin) -> bool {
        self.short == pin.short
            && self.commit == pin.commit
            && self.api_version == pin.api_version
            && self.files == pin.files
    }
}

/// Writes `specs` as the snapshot's JSON text, ending with a newline.
pub(crate) fn to_text(specs: &[Spec]) -> String {
    let services: Vec<Value> = specs
        .iter()
        .map(|spec| {
            let operations: Vec<Value> = spec
                .operations
                .iter()
                .map(|operation| {
                    json!({
                        "id": operation.id,
                        "method": operation.method,
                        "path": operation.path,
                        "file": operation.file,
                        "line": operation.line,
                    })
                })
                .collect();
            json!({
                "short": spec.short,
                "commit": spec.commit,
                "api_version": spec.api_version,
                "files": spec.files,
                "operations": operations,
            })
        })
        .collect();
    let text = serde_json::to_string_pretty(&json!({ "services": services }))
        .unwrap_or_else(|error| unreachable!("a JSON value always serializes: {error}"));
    text + "\n"
}

/// Reads the snapshot's JSON text.
pub(crate) fn from_text(text: &str) -> Result<Vec<Spec>, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("The operations snapshot isn't JSON: {error}."))?;
    let malformed = || {
        "The operations snapshot doesn't have the shape `cargo xtask coverage --refresh` writes. Run it again.".to_owned()
    };
    let string = |value: &Value, key: &str| value[key].as_str().map(str::to_owned);
    value["services"]
        .as_array()
        .ok_or_else(malformed)?
        .iter()
        .map(|service| {
            let operations = service["operations"]
                .as_array()
                .ok_or_else(malformed)?
                .iter()
                .map(|operation| {
                    Some(Operation {
                        id: string(operation, "id")?,
                        method: string(operation, "method")?,
                        path: string(operation, "path")?,
                        file: string(operation, "file")?,
                        line: operation["line"].as_u64()?,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(malformed)?;
            let files = service["files"]
                .as_array()
                .ok_or_else(malformed)?
                .iter()
                .map(|file| file.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(malformed)?;
            Ok(Spec {
                short: string(service, "short").ok_or_else(malformed)?,
                commit: string(service, "commit").ok_or_else(malformed)?,
                api_version: string(service, "api_version").ok_or_else(malformed)?,
                files,
                operations,
            })
        })
        .collect()
}

/// Reads each pin's specification files through `fetch`, which returns the body of a URL.
pub(crate) fn refresh(
    pins: &[Pin],
    fetch: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Vec<Spec>, String> {
    pins.iter()
        .map(|pin| {
            let mut operations = Vec::new();
            for file in &pin.files {
                let text = fetch(&format!("{RAW}/{}/{file}", pin.commit))?;
                operations.extend(operations_in(file, &text)?);
            }
            Ok(Spec {
                short: pin.short.clone(),
                commit: pin.commit.clone(),
                api_version: pin.api_version.clone(),
                files: pin.files.clone(),
                operations,
            })
        })
        .collect()
}

/// Returns the body of `url` from `curl`, which fails on an HTTP error.
pub(crate) fn curl(url: &str) -> Result<String, String> {
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location"])
        .args(["--proto", "=https", "--header", "Accept: application/json"])
        .arg(url)
        .output()
        .map_err(|error| format!("Couldn't start curl to read {url}: {error}."))?;
    if !output.status.success() {
        return Err(format!(
            "curl couldn't read {url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("The body of {url} isn't UTF-8: {error}."))
}

/// The operations of the `OpenAPI` 2.0 document `text`, which `file` names, in file order.
pub(crate) fn operations_in(file: &str, text: &str) -> Result<Vec<Operation>, String> {
    let document: Value = serde_json::from_str(text)
        .map_err(|error| format!("The specification {file} isn't JSON: {error}."))?;
    let mut operations = Vec::new();
    for key in ["paths", "x-ms-paths"] {
        let Some(paths) = document[key].as_object() else {
            continue;
        };
        for (path, item) in paths {
            for method in METHODS {
                let Some(id) = item[method]["operationId"].as_str() else {
                    continue;
                };
                operations.push(Operation {
                    id: id.to_owned(),
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                    file: file.to_owned(),
                    line: line_of(text, id).ok_or_else(|| {
                        format!("The specification {file} has no `operationId` line for {id}.")
                    })?,
                });
            }
        }
    }
    operations.sort_by_key(|operation| operation.line);
    Ok(operations)
}

/// The 1-based line that holds the `operationId` key with the value `id`.
fn line_of(text: &str, id: &str) -> Option<u64> {
    let quoted = format!("\"{id}\"");
    let index = text
        .lines()
        .position(|line| line.contains("\"operationId\"") && line.contains(&quoted))?;
    u64::try_from(index + 1).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = r#"{
  "paths": {
    "/secrets/{name}": {
      "put": {
        "operationId": "SetSecret"
      },
      "get": {
        "operationId": "GetSecret"
      }
    }
  },
  "x-ms-paths": {
    "/secrets?restore": {
      "post": {
        "operationId": "RestoreSecret"
      }
    }
  }
}
"#;

    fn pin() -> Pin {
        Pin {
            short: "vault".to_owned(),
            name: "Vault secrets".to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            api_version: "7.5".to_owned(),
            files: vec!["specification/vault/stable/7.5/secrets.json".to_owned()],
            optional_version: Vec::new(),
            owns: Vec::new(),
        }
    }

    #[test]
    fn operations_are_read_in_file_order_with_their_lines() {
        let operations = operations_in("secrets.json", DOCUMENT).unwrap();
        let read: Vec<(&str, &str, &str, u64)> = operations
            .iter()
            .map(|operation| {
                (
                    operation.id.as_str(),
                    operation.method.as_str(),
                    operation.path.as_str(),
                    operation.line,
                )
            })
            .collect();

        assert_eq!(
            read,
            [
                ("SetSecret", "PUT", "/secrets/{name}", 5),
                ("GetSecret", "GET", "/secrets/{name}", 8),
                ("RestoreSecret", "POST", "/secrets?restore", 15),
            ]
        );
    }

    #[test]
    fn refresh_reads_each_file_at_the_pinned_commit() {
        let fetch = |url: &str| -> Result<String, String> {
            match url {
                "https://raw.githubusercontent.com/Azure/azure-rest-api-specs/0123456789abcdef0123456789abcdef01234567/specification/vault/stable/7.5/secrets.json" => {
                    Ok(DOCUMENT.to_owned())
                }
                other => Err(format!("unexpected {other}")),
            }
        };

        let specs = refresh(&[pin()], &fetch).unwrap();

        assert_eq!(specs[0].operations.len(), 3);
        assert!(specs[0].matches(&pin()));
        assert_eq!(from_text(&to_text(&specs)).unwrap(), specs);
    }
}
