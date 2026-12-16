//! Bounded, in-memory local VSIX installation. Nothing is extracted to disk or fetched remotely.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use azure_double_provider::http::{HeaderValue, Method, StatusCode};
use azure_double_provider::{
    Bytes, Call, Field, Host, Kind, Manage, ManagementError, Operation, Origins, Output, Record,
    Reply, Response,
};
use azure_double_state::{Precondition, Store};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use crate::protocol::{error, origin};

const ARCHIVE_LIMIT: usize = 8 * 1024 * 1024;
const FILE_LIMIT: usize = 4 * 1024 * 1024;
const TOTAL_LIMIT: usize = 16 * 1024 * 1024;

pub(crate) fn list_operation() -> Operation {
    let install = operation();
    Operation {
        id: "devops.extension.list",
        verb: "list",
        summary: "List the local extension packages installed in an organization.",
        method: Method::GET,
        input: &install.input[..1],
        output: match install.output {
            Output::Item(fields) => Output::List(fields),
            _ => unreachable!("installation returns one package"),
        },
        ..install
    }
}

pub(crate) fn operation() -> Operation {
    Operation {
        id: "devops.extension.install",
        noun: "devops extension",
        verb: "install",
        summary: "Install a trusted local VSIX package in memory, without contacting the Marketplace.",
        method: Method::POST,
        path: "/devops/extensions/{organization}",
        input: &[
            Field {
                name: "organization",
                kind: Kind::Text,
                required: true,
                summary: "The local Azure DevOps organization.",
            },
            Field {
                name: "package",
                kind: Kind::Document,
                required: true,
                summary: "A JSON object with base64 containing the original VSIX bytes.",
            },
        ],
        output: Output::Item(&[
            Field {
                name: "publisherId",
                kind: Kind::Text,
                required: true,
                summary: "The VSIX publisher.",
            },
            Field {
                name: "extensionId",
                kind: Kind::Text,
                required: true,
                summary: "The extension ID.",
            },
            Field {
                name: "version",
                kind: Kind::Text,
                required: true,
                summary: "The packaged version.",
            },
            Field {
                name: "displayName",
                kind: Kind::Text,
                required: true,
                summary: "The extension's display name.",
            },
            Field {
                name: "contributionId",
                kind: Kind::Text,
                required: true,
                summary: "The qualified PR tab contribution ID.",
            },
            Field {
                name: "tabName",
                kind: Kind::Text,
                required: true,
                summary: "The PR tab's label.",
            },
            Field {
                name: "baseUri",
                kind: Kind::Text,
                required: true,
                summary: "The local base URL for the original packaged assets.",
            },
            Field {
                name: "uri",
                kind: Kind::Text,
                required: true,
                summary: "The local tab URL.",
            },
        ]),
    }
}

#[derive(Debug)]
pub(crate) struct Extensions {
    store: Store<Installed>,
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;

    use super::{ARCHIVE_LIMIT, FILE_LIMIT, read_archive};

    fn archive(path: &str, body: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(path, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(body).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn rejects_non_zip_and_overlarge_compressed_input() {
        assert!(read_archive(b"not a VSIX").unwrap_err().contains("ZIP"));
        assert!(
            read_archive(&vec![0; ARCHIVE_LIMIT + 1])
                .unwrap_err()
                .contains("8 MiB")
        );
    }

    #[test]
    fn rejects_traversal_without_extracting_any_file() {
        assert!(
            read_archive(&archive("../outside.js", b"untrusted"))
                .unwrap_err()
                .contains("traversal")
        );
    }

    #[test]
    fn rejects_a_compressed_file_above_the_decompression_limit() {
        let bytes = archive("dist/large.js", &vec![0; FILE_LIMIT + 1]);
        assert!(bytes.len() < ARCHIVE_LIMIT);
        assert!(read_archive(&bytes).unwrap_err().contains("4 MiB"));
    }

    #[test]
    fn rejects_a_valid_tab_with_an_unsupported_addressable_asset() {
        let xml = br#"<PackageManifest><Metadata>
            <Identity Publisher="demo" Id="review" Version="0.1.0"/>
            <DisplayName>Review</DisplayName></Metadata><Assets>
            <Asset Addressable="true" Path="dist/tab.html"/>
            <Asset Addressable="true" Path="dist/nested/script.js"/>
            </Assets></PackageManifest>"#;
        let manifest = serde_json::json!({
            "manifestVersion": 1, "scopes": ["vso.code_write"], "contributionTypes": [],
            "contributions": [{
                "id": "reviewers", "type": "ms.vss-web.tab",
                "targets": ["ms.vss-code-web.pr-tabs"],
                "properties": {"uri": "dist/tab.html", "name": "Reviewers"},
            }],
        })
        .to_string();
        let files: [(&str, &[u8]); 4] = [
            ("extension.vsixmanifest", xml),
            ("extension.vsomanifest", manifest.as_bytes()),
            ("dist/tab.html", b"<script src='nested/script.js'></script>"),
            ("dist/nested/script.js", b"void 0;"),
        ];
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, body) in files {
            writer
                .start_file(path, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(body).unwrap();
        }
        let bytes = writer.finish().unwrap().into_inner();
        assert!(
            read_archive(&bytes)
                .unwrap_err()
                .contains("Addressable assets must be one folder and a filename")
        );
    }
}

#[derive(Debug)]
struct Installed {
    publisher: String,
    id: String,
    version: String,
    name: String,
    contribution_id: String,
    tab_name: String,
    tab_uri: String,
    assets: BTreeMap<String, Bytes>,
}

impl Extensions {
    pub(crate) fn new() -> Self {
        Self {
            store: Store::new(),
        }
    }

    pub(crate) fn list(&self, call: &Call<'_>) -> Value {
        let organization = call
            .param("organization")
            .expect("the route captures organization");
        let entries: Vec<_> = self
            .store
            .snapshot()
            .iter()
            .filter(|(key, item)| {
                *key == store_key(organization, &item.value.publisher, &item.value.id)
            })
            .map(|(_, item)| item.value.metadata(call.origins, organization))
            .collect();
        Value::Array(entries)
    }

    pub(crate) fn install(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        if call.if_match.is_some() {
            return Err(ManagementError::invalid_input(
                "Local VSIX installation only creates packages. Leave out --if-match; upgrades are not implemented.",
            ));
        }
        if call.origins.get(Host::DevOps).is_none() {
            return Err(ManagementError::invalid_input(
                "Start Azure Double with --devops-port before installing a local extension.",
            ));
        }
        let package = call
            .document("package")
            .expect("management checks the document input");
        let encoded = package.get("base64").and_then(Value::as_str)
            .filter(|_| package.len() == 1)
            .ok_or_else(|| ManagementError::invalid_input("The package document must contain only base64, holding the original VSIX bytes."))?;
        if encoded.len() > ARCHIVE_LIMIT.div_ceil(3) * 4 {
            return Err(ManagementError::invalid_input(
                "The local VSIX limit is 8 MiB compressed.",
            ));
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|why| ManagementError::invalid_input(format!("Invalid VSIX base64: {why}")))?;
        let installed = read_archive(&bytes).map_err(|message| {
            ManagementError::new(StatusCode::BAD_REQUEST, "InvalidVsix", message)
        })?;
        let organization = call
            .text("organization")
            .expect("management checks organization");
        if !segment(organization) {
            return Err(ManagementError::invalid_input(
                "The local organization must be one URL-safe segment.",
            ));
        }
        let metadata = installed.metadata(call.origins, organization);
        let key = store_key(organization, &installed.publisher, &installed.id);
        let version = self.store.put(&key, installed, Precondition::Absent).map_err(|_failed| {
            ManagementError::new(StatusCode::CONFLICT, "ExtensionAlreadyInstalled", "This publisher and extension are already installed in this organization. Local upgrades and Marketplace installation are not implemented.")
        })?;
        Ok(Reply::Item(Record {
            fields: metadata.as_object().expect("metadata is an object").clone(),
            version: Some(version.get()),
        }))
    }

    pub(crate) fn list_managed(&self, call: &Manage<'_>) -> Reply {
        let organization = call.text("organization").unwrap_or_default();
        let entries = self
            .store
            .snapshot()
            .iter()
            .filter(|(key, item)| {
                *key == store_key(organization, &item.value.publisher, &item.value.id)
            })
            .map(|(_, item)| Record {
                fields: item
                    .value
                    .metadata(call.origins, organization)
                    .as_object()
                    .expect("metadata is an object")
                    .clone(),
                version: Some(item.version.get()),
            })
            .collect();
        Reply::List(entries)
    }

    pub(crate) fn asset(&self, call: &Call<'_>) -> Response {
        let parameter = |name| {
            call.param(name)
                .expect("the asset route captures its identity and path")
        };
        let key = store_key(
            parameter("organization"),
            parameter("publisher"),
            parameter("extension"),
        );
        let Some(current) = self.store.get(&key) else {
            return error(
                StatusCode::NOT_FOUND,
                "ExtensionNotInstalled",
                "The extension is not installed in this organization.",
            );
        };
        let path = call.param("folder").map_or_else(
            || parameter("asset").to_owned(),
            |folder| format!("{folder}/{}", parameter("asset")),
        );
        let Some(body) = current
            .value
            .assets
            .get(&path)
            .filter(|_| current.value.version == parameter("version"))
        else {
            return error(
                StatusCode::NOT_FOUND,
                "ExtensionAssetNotFound",
                "No addressable asset exists at this version and path.",
            );
        };
        let suffix = path
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let content_type = match suffix.as_str() {
            "html" => "text/html; charset=utf-8",
            "js" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "png" => "image/png",
            "gif" => "image/gif",
            _ => "text/plain; charset=utf-8",
        };
        let mut response = Response::new(body.clone());
        let headers = response.headers_mut();
        headers.insert("content-type", HeaderValue::from_static(content_type));
        headers.insert(
            "x-content-type-options",
            HeaderValue::from_static("nosniff"),
        );
        headers.insert("cache-control", HeaderValue::from_static("no-store"));
        headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
        let policy = format!(
            "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; object-src 'none'; frame-src 'none'; frame-ancestors {}",
            origin(call, Host::Portal),
        );
        headers.insert(
            "content-security-policy",
            HeaderValue::from_str(&policy).expect("origins are validated URLs"),
        );
        response
    }
}

impl Installed {
    fn metadata(&self, origins: &Origins, organization: &str) -> Value {
        let base = format!(
            "{}{organization}/_extensions/{}/{}/{}/",
            origins
                .get(Host::DevOps)
                .expect("installation requires the DevOps listener"),
            self.publisher,
            self.id,
            self.version,
        );
        json!({
            "publisherId": self.publisher, "extensionId": self.id, "version": self.version,
            "displayName": self.name, "contributionId": format!("{}.{}.{}", self.publisher, self.id, self.contribution_id),
            "tabName": self.tab_name, "baseUri": base, "uri": format!("{base}{}", self.tab_uri),
        })
    }
}

fn store_key(organization: &str, publisher: &str, extension: &str) -> String {
    json!([organization, publisher, extension]).to_string()
}

fn segment(text: &str) -> bool {
    !text.is_empty()
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

fn unzip(body: &[u8]) -> Result<BTreeMap<String, Bytes>, String> {
    if body.len() > ARCHIVE_LIMIT {
        return Err("The local VSIX limit is 8 MiB compressed.".to_owned());
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(body))
        .map_err(|why| format!("Cannot read this VSIX ZIP archive: {why}"))?;
    if archive.len() > 256 {
        return Err("The local VSIX limit is 256 archive entries.".to_owned());
    }
    let mut files = BTreeMap::new();
    let mut total = 0;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|why| format!("Cannot read a VSIX entry: {why}"))?;
        let path = file
            .name()
            .map_err(|why| format!("Cannot decode a VSIX path: {why}"))?
            .into_owned();
        if path.contains('\\')
            || path.starts_with('/')
            || path.contains(':')
            || path
                .trim_end_matches('/')
                .split('/')
                .any(|part| part.is_empty() || matches!(part, "." | ".."))
        {
            return Err(
                "VSIX paths must be relative and contain no traversal segments or backslashes."
                    .to_owned(),
            );
        }
        if file.is_dir() {
            continue;
        }
        if file.size() > FILE_LIMIT as u64 {
            return Err("The local VSIX limit is 4 MiB per file.".to_owned());
        }
        let mut contents = Vec::new();
        file.take((FILE_LIMIT + 1) as u64)
            .read_to_end(&mut contents)
            .map_err(|why| format!("Cannot decompress a VSIX entry: {why}"))?;
        total += contents.len();
        if contents.len() > FILE_LIMIT || total > TOTAL_LIMIT {
            return Err(
                "The local VSIX limit is 16 MiB decompressed and 4 MiB per file.".to_owned(),
            );
        }
        if files.insert(path, Bytes::from(contents)).is_some() {
            return Err("VSIX entries must have distinct paths.".to_owned());
        }
    }
    Ok(files)
}

fn read_archive(body: &[u8]) -> Result<Installed, String> {
    let files = unzip(body)?;
    let xml = files
        .get("extension.vsixmanifest")
        .ok_or("The VSIX is missing extension.vsixmanifest.")?;
    let xml =
        std::str::from_utf8(xml).map_err(|_invalid| "The VSIX identity manifest must be UTF-8.")?;
    let document = roxmltree::Document::parse(xml)
        .map_err(|why| format!("Invalid VSIX identity XML: {why}"))?;
    let identity = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "Identity")
        .ok_or("The VSIX has no Identity.")?;
    let attribute = |name| {
        identity
            .attribute(name)
            .filter(|value| segment(value))
            .map(str::to_owned)
            .ok_or_else(|| format!("The VSIX needs a URL-safe Identity {name}."))
    };
    let manifest: Value = serde_json::from_slice(
        files
            .get("extension.vsomanifest")
            .ok_or("The VSIX is missing extension.vsomanifest.")?,
    )
    .map_err(|why| format!("Invalid VSIX extension JSON: {why}"))?;
    let contributions = manifest["contributions"]
        .as_array()
        .ok_or("The VSIX needs one PR tab contribution.")?;
    if manifest["manifestVersion"] != 1
        || manifest["scopes"] != json!(["vso.code_write"])
        || !manifest["contributionTypes"]
            .as_array()
            .is_some_and(Vec::is_empty)
        || contributions.len() != 1
        || contributions[0]["type"] != "ms.vss-web.tab"
        || contributions[0]["targets"] != json!(["ms.vss-code-web.pr-tabs"])
    {
        return Err("Only manifest version 1 with vso.code_write and one ms.vss-code-web.pr-tabs web tab is supported locally.".to_owned());
    }
    let contribution = &contributions[0];
    let tab_uri = contribution["properties"]["uri"]
        .as_str()
        .ok_or("The tab needs a local asset URI.")?;
    if tab_uri.split('/').count() != 2
        || !tab_uri.split('/').all(segment)
        || !tab_uri
            .rsplit('.')
            .next()
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("html"))
    {
        return Err("The local tab URI must be one folder and an HTML filename, without URL or traversal syntax.".to_owned());
    }
    let mut assets = BTreeMap::new();
    for asset in document.descendants().filter(|node| {
        node.is_element()
            && node.tag_name().name() == "Asset"
            && node.attribute("Addressable") == Some("true")
    }) {
        let path = asset
            .attribute("Path")
            .ok_or("An addressable asset has no Path.")?;
        if path.split('/').count() > 2 || !path.split('/').all(segment) {
            return Err("Addressable assets must be one folder and a filename at most, without URL or traversal syntax.".to_owned());
        }
        assets.insert(
            path.to_owned(),
            files
                .get(path)
                .ok_or("An addressable asset is missing from the VSIX.")?
                .clone(),
        );
    }
    if !assets.contains_key(tab_uri) {
        return Err("The tab HTML is missing or not addressable in the VSIX.".to_owned());
    }
    let contribution_id = contribution["id"]
        .as_str()
        .filter(|value| segment(value))
        .ok_or("The tab needs a URL-safe contribution ID.")?;
    let tab_name = contribution["properties"]["name"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or("The tab needs a display name.")?;
    let name = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "DisplayName")
        .and_then(|node| node.text())
        .filter(|value| !value.is_empty())
        .ok_or("The VSIX needs a DisplayName.")?;
    Ok(Installed {
        publisher: attribute("Publisher")?,
        id: attribute("Id")?,
        version: attribute("Version")?,
        name: name.to_owned(),
        contribution_id: contribution_id.to_owned(),
        tab_name: tab_name.to_owned(),
        tab_uri: tab_uri.to_owned(),
        assets,
    })
}
