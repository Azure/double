//! Local management of containers and block blobs in the account's Blob Storage data.

use std::time::SystemTime;

use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{
    Field, Kind, Manage, ManagementError, Operation, Output, Record, Reply,
};
use azure_double_state::{Precondition, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest as _, Md5};
use serde_json::{Map, Value};

use super::{Blob, Blobs, Contents, DEFAULT_CONTENT_TYPE, Metadata, scope, valid_name, wire};
use crate::accounts::{ACCOUNT_VERSION, NAME};

const LIST: &str = "storage-container-list";
pub(crate) const CREATE: &str = "storage-container-create";
const DELETE: &str = "storage-container-delete";
const BLOBS: &str = "storage-blob-list";
pub(crate) const UPLOAD: &str = "storage-blob-upload";
const DOWNLOAD: &str = "storage-blob-download";
const REMOVE: &str = "storage-blob-delete";

const CONTAINER: Field = Field {
    name: "container",
    kind: Kind::Text,
    required: true,
    summary: "The container name, from 3 to 63 lowercase letters, digits and single internal hyphens.",
};
const MODIFIED: Field = Field {
    name: "modified",
    kind: Kind::Text,
    required: true,
    summary: "The last modification time in UTC.",
};
const FIELDS: &[Field] = &[CONTAINER, MODIFIED];
const GENERATION: Field = Field {
    name: "containerVersion",
    kind: Kind::Text,
    required: true,
    summary: "The number inside the container's quoted ETag.",
};
const BLOB: Field = Field {
    name: "blob",
    kind: Kind::Text,
    required: true,
    summary: "The full blob name, including any slashes.",
};
const CONTENT: Field = Field {
    name: "content",
    kind: Kind::Text,
    required: true,
    summary: "The blob bytes encoded as base64.",
};
const SIZE: Field = Field {
    name: "size",
    kind: Kind::Integer,
    required: true,
    summary: "The size in bytes.",
};
const DETAILS: &[Field] = &[BLOB, SIZE, MODIFIED];

pub(crate) fn operations() -> Vec<Operation> {
    let item = "/storage/accounts/{name}/containers/{container}";
    let blob = "/storage/accounts/{name}/containers/{container}/blob";
    vec![
        Operation {
            id: LIST,
            summary: "List an account's blob containers in name order.",
            noun: "storage container",
            verb: "list",
            method: Method::GET,
            path: "/storage/accounts/{name}/containers",
            input: &[NAME, ACCOUNT_VERSION],
            output: Output::List(FIELDS),
        },
        Operation {
            id: CREATE,
            summary: "Create a blob container without replacing an existing one.",
            noun: "storage container",
            verb: "create",
            method: Method::PUT,
            path: item,
            input: &[NAME, CONTAINER, ACCOUNT_VERSION],
            output: Output::Item(FIELDS),
        },
        Operation {
            id: DELETE,
            summary: "Delete a blob container and its blobs at the version you read.",
            noun: "storage container",
            verb: "delete",
            method: Method::DELETE,
            path: item,
            input: &[NAME, CONTAINER, ACCOUNT_VERSION],
            output: Output::Nothing,
        },
        Operation {
            id: BLOBS,
            summary: "List block blobs without downloading their contents.",
            noun: "storage blob",
            verb: "list",
            method: Method::GET,
            path: "/storage/accounts/{name}/containers/{container}/blobs",
            input: &[NAME, CONTAINER, ACCOUNT_VERSION, GENERATION],
            output: Output::List(DETAILS),
        },
        Operation {
            id: UPLOAD,
            summary: "Upload a new block blob without replacing an existing one.",
            noun: "storage blob",
            verb: "upload",
            method: Method::PUT,
            path: blob,
            input: &[NAME, CONTAINER, ACCOUNT_VERSION, GENERATION, BLOB, CONTENT],
            output: Output::Item(DETAILS),
        },
        Operation {
            id: DOWNLOAD,
            summary: "Download a block blob.",
            noun: "storage blob",
            verb: "download",
            method: Method::GET,
            path: blob,
            input: &[NAME, CONTAINER, ACCOUNT_VERSION, GENERATION, BLOB],
            output: Output::Item(&[BLOB, SIZE, MODIFIED, CONTENT]),
        },
        Operation {
            id: REMOVE,
            summary: "Delete a block blob at the version you read.",
            noun: "storage blob",
            verb: "delete",
            method: Method::DELETE,
            path: blob,
            input: &[NAME, CONTAINER, ACCOUNT_VERSION, GENERATION, BLOB],
            output: Output::Nothing,
        },
    ]
}

pub(crate) fn handles(operation: &str) -> bool {
    matches!(
        operation,
        LIST | CREATE | DELETE | BLOBS | UPLOAD | DOWNLOAD | REMOVE
    )
}

fn container(name: &str, modified: SystemTime, version: Version) -> Record {
    Record {
        fields: Map::from_iter([
            ("container".to_owned(), Value::from(name)),
            (
                "modified".to_owned(),
                Value::from(wire::timestamp(modified)),
            ),
        ]),
        version: Some(version.get()),
    }
}

impl Blobs {
    pub(crate) fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        let account = self.accounts.data(call)?;
        let contents = &account.blobs;
        let prefix = format!("{}/", call.text(NAME.name).unwrap_or_default());
        if call.operation == LIST {
            let snapshot = contents.containers.snapshot();
            let records = snapshot
                .iter()
                .filter_map(|(key, entry)| {
                    let name = key.strip_prefix(&prefix)?;
                    Some(container(name, entry.value.modified, entry.version))
                })
                .collect();
            return Ok(Reply::List(records));
        }
        let name = call.text(CONTAINER.name).unwrap_or_default();
        if !valid_name(name) {
            return Err(ManagementError::invalid_input(
                "Use 3 to 63 lowercase letters, digits and single internal hyphens.",
            ));
        }
        let key = format!("{prefix}{name}");
        if matches!(call.operation, BLOBS | UPLOAD | DOWNLOAD | REMOVE) {
            return self.manage_blob(call, contents, &key);
        }
        if call.operation == CREATE {
            let now = self.clock.now();
            let Ok(version) = contents.create_container(&key, now) else {
                return Err(ManagementError::new(
                    StatusCode::CONFLICT,
                    "ContainerAlreadyExists",
                    format!("Container '{name}' already exists. Choose another name."),
                ));
            };
            return Ok(Reply::Item(container(name, now, version)));
        }
        let target = format!("Container '{name}'");
        let Some(sent) = call.if_match else {
            let current = contents.generation(&key).map(Version::get);
            return Err(ManagementError::stale(&target, None, current));
        };
        contents
            .delete_generation(&key, Version::new(sent))
            .map_err(|failed| {
                ManagementError::stale(&target, call.if_match, failed.current.map(Version::get))
            })?;
        Ok(Reply::Nothing)
    }

    fn manage_blob(
        &self,
        call: &Manage<'_>,
        contents: &Contents,
        container: &str,
    ) -> Result<Reply, ManagementError> {
        let changed = || {
            ManagementError::new(
                StatusCode::PRECONDITION_FAILED,
                "ContainerChanged",
                "The container changed. Refresh the list and reopen it.",
            )
        };
        let generation = contents.generation(container).ok_or_else(changed)?;
        if call.text(GENERATION.name).unwrap_or_default() != generation.get().to_string() {
            return Err(changed());
        }
        let prefix = scope(container, generation);
        if call.operation == BLOBS {
            let records = contents
                .blobs
                .snapshot()
                .iter()
                .filter_map(|(key, entry)| {
                    let name = key.strip_prefix(&prefix)?;
                    Some(details(name, &entry.value, entry.version))
                })
                .collect();
            return Ok(Reply::List(records));
        }
        let name = call.text(BLOB.name).unwrap_or_default();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(ManagementError::invalid_input(
                "Enter a blob name without control characters.",
            ));
        }
        let key = format!("{prefix}{name}");
        if call.operation == DOWNLOAD {
            let entry = contents.blobs.get(&key).ok_or_else(|| {
                ManagementError::not_found("Blob not found. Refresh the blob list.")
            })?;
            let mut record = details(name, &entry.value, entry.version);
            record.fields.insert(
                CONTENT.name.to_owned(),
                Value::from(STANDARD.encode(&entry.value.content)),
            );
            return Ok(Reply::Item(record));
        }
        if call.operation == REMOVE {
            let target = format!("Blob '{name}'");
            let Some(sent) = call.if_match else {
                let current = contents.blobs.get(&key).map(|entry| entry.version.get());
                return Err(ManagementError::stale(&target, None, current));
            };
            contents
                .blobs
                .delete(&key, Precondition::Matches(Version::new(sent)))
                .map_err(|failed| {
                    ManagementError::stale(&target, call.if_match, failed.current.map(Version::get))
                })?;
            return Ok(Reply::Nothing);
        }
        let content = STANDARD
            .decode(call.text(CONTENT.name).unwrap_or_default())
            .map_err(|error| ManagementError::invalid_input(format!("Invalid base64: {error}")))?;
        let now = self.clock.now();
        let blob = Blob {
            content_md5: STANDARD.encode(Md5::digest(&content)),
            content: content.into(),
            media_type: HeaderValue::from_static(DEFAULT_CONTENT_TYPE),
            metadata: Metadata::new(),
            created: now,
            modified: now,
        };
        let Ok(version) = contents
            .put_blob(
                container,
                generation,
                name,
                blob.clone(),
                Precondition::Absent,
            )
            .ok_or_else(changed)?
        else {
            return Err(ManagementError::new(
                StatusCode::CONFLICT,
                "BlobAlreadyExists",
                "This blob already exists. Choose another name.",
            ));
        };
        Ok(Reply::Item(details(name, &blob, version)))
    }
}

fn details(name: &str, blob: &Blob, version: Version) -> Record {
    Record {
        fields: Map::from_iter([
            (BLOB.name.to_owned(), Value::from(name)),
            (SIZE.name.to_owned(), Value::from(blob.content.len())),
            (
                MODIFIED.name.to_owned(),
                Value::from(wire::timestamp(blob.modified)),
            ),
        ]),
        version: Some(version.get()),
    }
}
