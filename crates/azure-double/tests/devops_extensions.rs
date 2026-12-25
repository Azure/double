//! Installs a fictional extension package through the management API, reads its files from the
//! Azure DevOps listener, sets its project feature, and checks what each refusal says.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::devops_agents::{Organization, PAT};
use crate::devops_jobs::zip;
use crate::devops_pipelines::named_project;
use crate::support::instance::{Answer, Instance};

const BIN: &str = env!("CARGO_BIN_EXE_azure-double");
const EXTENSIONS: &str = "/api/management/devops/extensions/contoso";
const ASSETS: &str = "/contoso/_extensions/fabrikam/review/1.0.0";
const REPOSITORY: &str = "20000000-0000-4000-8000-000000000001";

/// Files of each type the listener names, at each depth it serves, with their content types.
const TYPED_FILES: [(&str, &str); 13] = [
    ("index.html", "text/html; charset=utf-8"),
    ("dist/client.js", "text/javascript; charset=utf-8"),
    ("dist/module.mjs", "text/javascript; charset=utf-8"),
    ("dist/theme.css", "text/css; charset=utf-8"),
    ("dist/images/logo.PNG", "image/png"),
    ("dist/images/busy.gif", "image/gif"),
    ("dist/images/icon.svg", "image/svg+xml"),
    ("dist/fonts/text.woff", "font/woff"),
    ("dist/fonts/text.woff2", "font/woff2"),
    ("dist/fonts/text.ttf", "font/ttf"),
    ("dist/fonts/text.otf", "font/otf"),
    ("dist/notes.md", "text/plain; charset=utf-8"),
    ("LICENSE", "text/plain; charset=utf-8"),
];

/// The parts of an extension package, which a test changes before packing them.
struct Package {
    identity: String,
    manifest: Value,
    files: Vec<(String, Vec<u8>)>,
}

impl Package {
    /// A package with one contribution of each supported kind, whose files hold their own paths.
    fn review() -> Self {
        let assets = TYPED_FILES
            .map(|(path, _)| format!(r#"<Asset Addressable="true" Path="{path}"/>"#))
            .concat();
        let gate =
            json!([{"name": "Feature", "properties": {"featureId": "fabrikam.review.preview"}}]);
        Self {
            identity: format!(
                r#"<PackageManifest><Metadata><Identity Publisher="fabrikam" Id="review" Version="1.0.0"/><DisplayName>Review</DisplayName></Metadata><Assets>{assets}</Assets></PackageManifest>"#
            ),
            manifest: json!({
                "manifestVersion": 1,
                "scopes": ["vso.code"],
                "contributions": [
                    {"id": "tab", "type": "ms.vss-web.tab",
                        "targets": ["ms.vss-code-web.pr-tabs"], "constraints": [],
                        "properties": {"name": "Review tab", "uri": "index.html"}},
                    {"id": "preview", "type": "ms.vss-web.feature",
                        "targets": ["ms.vss-web.managed-features"],
                        "properties": {"name": "Preview", "hostScopes": ["project"],
                            "hostConfigurable": true, "userConfigurable": false,
                            "defaultState": false}},
                    {"id": "hub", "type": "ms.vss-web.hub",
                        "targets": ["ms.vss-code-web.code-hub-group"],
                        "properties": {"name": "Review hub", "uri": "index.html"}},
                    {"id": "settings", "type": "ms.vss-web.hub",
                        "targets": ["ms.vss-web.project-admin-hub-group"], "constraints": gate,
                        "properties": {"name": "Review settings", "uri": "index.html"}},
                    {"id": "action", "type": "ms.vss-web.action",
                        "targets": ["ms.vss-code-web.pull-request-action-menu"],
                        "properties": {"text": "Review action", "uri": "index.html",
                            "registeredObjectId": "review"}},
                ],
            }),
            files: TYPED_FILES
                .iter()
                .map(|(path, _)| ((*path).to_owned(), path.as_bytes().to_vec()))
                .collect(),
        }
    }

    /// Replaces `from`, which the identity XML holds, with `to`.
    fn identify(&mut self, from: &str, to: &str) {
        assert!(self.identity.contains(from), "{from}: {}", self.identity);
        self.identity = self.identity.replace(from, to);
    }

    fn zip(&self) -> Vec<u8> {
        let manifest = self.manifest.to_string();
        let mut files = vec![
            ("extension.vsixmanifest", self.identity.as_bytes()),
            ("extension.vsomanifest", manifest.as_bytes()),
        ];
        files.extend(
            self.files
                .iter()
                .map(|(path, body)| (path.as_str(), body.as_slice())),
        );
        zip(&files)
    }
}

fn install(instance: &Instance, path: &str, package: &Value) -> Answer {
    let body = json!({ "package": package }).to_string();
    instance.call("POST", path, None, Some(&body))
}

fn install_bytes(instance: &Instance, bytes: &[u8]) -> Answer {
    install(
        instance,
        EXTENSIONS,
        &json!({"base64": STANDARD.encode(bytes)}),
    )
}

#[track_caller]
fn assert_refused(answer: &Answer, status: u16, code: &str, message: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({"error": {"code": code, "message": message}})
    );
}

/// Checks how a refusal starts when a parser words the rest of its message.
#[track_caller]
fn assert_refused_starting(answer: &Answer, code: &str, start: &str) {
    assert_eq!(answer.status, 400, "{}", answer.text());
    let error = answer.json()["error"].clone();
    assert_eq!(error["code"], code, "{error}");
    let message = error["message"].as_str().expect("a message");
    assert!(message.starts_with(start), "{message}");
}

/// An installed package is listed with its contributions, and the listener serves each file it
/// declares with the type its name implies.
#[test]
fn an_installed_package_is_listed_and_its_files_are_served() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let installed = install_bytes(instance, &Package::review().zip());
    assert_eq!(installed.status, 200, "{}", installed.text());
    let base = format!("{}{}/", instance.endpoint("devOps"), &ASSETS[1..]);
    let index = format!("{base}index.html");
    let gate = "fabrikam.review.preview";
    let mut listed = installed.json();
    assert_eq!(
        instance.call("GET", EXTENSIONS, None, None).json(),
        json!([listed])
    );
    listed
        .as_object_mut()
        .and_then(|item| item.remove("etag"))
        .expect("the package has an etag");
    assert_eq!(
        listed,
        json!({
            "publisherId": "fabrikam",
            "extensionId": "review",
            "version": "1.0.0",
            "displayName": "Review",
            "baseUri": base,
            "scopes": ["vso.code"],
            "contributionId": "fabrikam.review.tab",
            "tabName": "Review tab",
            "uri": index,
            "contributions": [
                {"id": "fabrikam.review.tab", "kind": "tab", "name": "Review tab",
                    "uri": index, "featureId": null, "objectId": null},
                {"id": gate, "kind": "feature", "name": "Preview",
                    "uri": null, "featureId": null, "objectId": null},
                {"id": "fabrikam.review.hub", "kind": "repos", "name": "Review hub",
                    "uri": index, "featureId": null, "objectId": null},
                {"id": "fabrikam.review.settings", "kind": "settings", "name": "Review settings",
                    "uri": index, "featureId": gate, "objectId": null},
                {"id": "fabrikam.review.action", "kind": "action", "name": "Review action",
                    "uri": index, "featureId": null, "objectId": "review"},
            ],
        })
    );
    for (path, content_type) in TYPED_FILES {
        let file = instance.send("devOps", "GET", &format!("{ASSETS}/{path}"), &[]);
        assert_eq!(file.status, 200, "{path}: {}", file.text());
        assert_eq!(file.header("content-type"), Some(content_type), "{path}");
        assert_eq!(file.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(file.body, path.as_bytes(), "{path}");
    }
}

/// A file is served only for the organization, the version, and the path it was installed under.
#[test]
fn a_file_that_is_not_installed_says_what_is_missing() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let installed = install_bytes(instance, &Package::review().zip());
    assert_eq!(installed.status, 200, "{}", installed.text());
    let no_extension = json!({
        "message": "The extension is not installed in this organization.",
        "typeKey": "ExtensionNotInstalled",
    });
    let no_file = json!({
        "message": "No addressable asset exists at this version and path.",
        "typeKey": "ExtensionAssetNotFound",
    });
    for (path, expected) in [
        (
            "/other/_extensions/fabrikam/review/1.0.0/index.html",
            &no_extension,
        ),
        (
            "/contoso/_extensions/fabrikam/other/1.0.0/index.html",
            &no_extension,
        ),
        (
            "/contoso/_extensions/fabrikam/review/2.0.0/index.html",
            &no_file,
        ),
        (
            "/contoso/_extensions/fabrikam/review/1.0.0/dist/other.js",
            &no_file,
        ),
        (
            "/contoso/_extensions/fabrikam/review/1.0.0/extension.vsomanifest",
            &no_file,
        ),
    ] {
        let refused = instance.send("devOps", "GET", path, &[]);
        assert_eq!(refused.status, 404, "{path}: {}", refused.text());
        assert_eq!(refused.json(), *expected, "{path}");
    }
}

/// A project can have the name `_extensions`. Nine reads of the Git REST API then also match a
/// route for extension files. The REST API's routes are declared first, so they still answer.
/// This test makes one of those reads for each of the three routes for extension files.
#[test]
fn a_project_named_extensions_keeps_its_git_reads() {
    let organization = Organization::start();
    named_project(&organization, "_extensions");
    let create = |path: &str, body: &Value| {
        let path = format!("{path}?api-version=7.1");
        let created = organization.call("POST", &path, PAT, body.to_string().as_bytes());
        assert_eq!(created.status, 201, "{path}: {}", created.text());
        created.json()
    };
    let read = |path: &str| {
        let path = format!("{path}?api-version=7.1");
        organization.json("GET", &path, PAT, &Value::Null)
    };
    let repositories = "_extensions/_apis/git/repositories";
    let id = create(repositories, &json!({"name": "review"}))["id"].clone();
    let repository = format!("{repositories}/{}", id.as_str().expect("an ID"));
    let file = json!({
        "changeType": "add",
        "item": {"path": "/README.md"},
        "newContent": {"content": "text\n", "contentType": "rawtext"},
    });
    let push = json!({
        "refUpdates": [{"name": "refs/heads/main", "oldObjectId": "0".repeat(40)}],
        "commits": [{"comment": "Add a file", "changes": [file]}],
    });
    let pushed = create(&format!("{repository}/pushes"), &push);
    let commit = pushed["refUpdates"][0]["newObjectId"].clone();
    let commit_path = format!("{repository}/commits/{}", commit.as_str().expect("an ID"));

    assert_eq!(read(&repository)["id"], id);
    let refs = read(&format!("{repository}/refs"));
    assert_eq!(refs["value"][0]["objectId"], commit, "{refs}");
    assert_eq!(read(&commit_path)["commitId"], commit);
}

/// A feature starts off, and setting it changes what the portal reads for its own project only.
#[test]
fn a_feature_is_set_for_one_project() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let installed = install_bytes(instance, &Package::review().zip());
    assert_eq!(installed.status, 200, "{}", installed.text());
    let scenario: Value = serde_json::from_str(include_str!(
        "../../../tests/clients/azure-devops/review-scenario.json"
    ))
    .expect("the sample scenario is JSON");
    let [project, other] = ["Merge", "Release"].map(|name| {
        let project = named_project(&organization, name);
        let imported = instance.call(
            "POST",
            &format!("/api/management/devops/scenarios/contoso/{project}"),
            None,
            Some(&json!({ "scenario": scenario }).to_string()),
        );
        assert_eq!(imported.status, 200, "{}", imported.text());
        project
    });

    let enabled = |project: &str| {
        let context = instance.call(
            "GET",
            &format!("/api/devops/context/contoso/{project}/{REPOSITORY}/42"),
            None,
            None,
        );
        assert_eq!(context.status, 200, "{}", context.text());
        context.json()["extensions"][0]["contributions"][1]["enabled"].clone()
    };
    let set = |extension: &str, project: &str, feature: &str, enabled: bool| {
        instance.call(
            "PUT",
            &format!("{EXTENSIONS}/fabrikam/{extension}/projects/{project}/features/{feature}"),
            None,
            Some(&json!({ "enabled": enabled }).to_string()),
        )
    };
    assert_eq!(enabled(&project), json!(false));
    for state in [true, false, true] {
        let answer = set("review", &project, "fabrikam.review.preview", state);
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(answer.json(), json!({ "enabled": state }));
        assert_eq!(enabled(&project), json!(state));
        assert_eq!(enabled(&other), json!(false));
    }

    assert_refused(
        &set("review", "unknown", "fabrikam.review.preview", false),
        404,
        "ProjectNotFound",
        "No such local project in this organization.",
    );
    for (extension, feature) in [
        ("other", "fabrikam.review.preview"),
        ("review", "fabrikam.review.other"),
        ("review", "fabrikam.review.tab"),
    ] {
        assert_refused(
            &set(extension, &project, feature, false),
            404,
            "FeatureNotFound",
            "No such feature in this installed local extension.",
        );
    }
    assert_eq!(enabled(&project), json!(true));
}

/// An install that names no usable package or organization, or repeats one, is refused.
#[test]
fn an_install_request_that_cannot_be_used_is_refused() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let bytes = Package::review().zip();
    let package = json!({"base64": STANDARD.encode(&bytes)});
    let shape = "The package document must contain only base64, holding the original VSIX bytes.";
    for malformed in [
        json!({}),
        json!({"base64": 1}),
        json!({"base64": package["base64"], "name": "review.vsix"}),
    ] {
        let refused = install(instance, EXTENSIONS, &malformed);
        assert_refused(&refused, 400, "InvalidInput", shape);
    }
    let refused = install(instance, EXTENSIONS, &json!({"base64": "%"}));
    assert_refused_starting(&refused, "InvalidInput", "Invalid VSIX base64: ");
    // Base64 encodes three bytes at a time, so one byte over the limit has the length of the limit.
    let limit = 8 * 1024 * 1024;
    assert_refused(
        &install_bytes(instance, &vec![0; limit + 3]),
        400,
        "InvalidInput",
        "The local VSIX limit is 8 MiB compressed.",
    );
    assert_refused(
        &install(
            instance,
            "/api/management/devops/extensions/contoso%20team",
            &package,
        ),
        400,
        "InvalidInput",
        "The local organization must be one URL-safe segment.",
    );
    assert_eq!(
        instance.call("GET", EXTENSIONS, None, None).json(),
        json!([])
    );

    let installed = install(instance, EXTENSIONS, &package);
    assert_eq!(installed.status, 200, "{}", installed.text());
    assert_refused(
        &install(instance, EXTENSIONS, &package),
        409,
        "ExtensionAlreadyInstalled",
        "This publisher and extension are already installed in this organization. Local upgrades and Marketplace installation are not implemented.",
    );
}

/// Without the Azure DevOps listener, no address could serve the package's files.
#[test]
fn an_install_without_the_devops_listener_says_how_to_start_it() {
    let instance = Instance::start(BIN, &[]);
    assert_refused(
        &install_bytes(&instance, &Package::review().zip()),
        400,
        "InvalidInput",
        "Start Azure Double with --devops-port before installing a local extension.",
    );
}

/// A change that makes the working package one the installer refuses.
type Change = fn(&mut Package);

/// Installs the working package with each change, and checks that every install is refused with its
/// message and leaves nothing installed.
#[track_caller]
fn assert_changes_refused(cases: &[(Change, &str)]) {
    let organization = Organization::start();
    let instance = &organization.instance;
    for (change, message) in cases {
        let mut package = Package::review();
        change(&mut package);
        let refused = install_bytes(instance, &package.zip());
        assert_refused(&refused, 400, "InvalidVsix", message);
    }
    assert_eq!(
        instance.call("GET", EXTENSIONS, None, None).json(),
        json!([])
    );
}

/// The identity XML must identify the package and list files that the package holds.
#[test]
fn a_package_with_an_unusable_identity_is_refused() {
    assert_changes_refused(&[
        (
            |package| package.identify("<Identity", "<Other"),
            "The VSIX has no Identity.",
        ),
        (
            |package| package.identify(r#"Publisher="fabrikam""#, r#"Publisher="fabri kam""#),
            "The VSIX needs a URL-safe Identity Publisher.",
        ),
        (
            |package| package.identify(r#" Version="1.0.0""#, ""),
            "The VSIX needs a URL-safe Identity Version.",
        ),
        (
            |package| package.identify("<DisplayName>Review<", "<DisplayName><"),
            "The VSIX needs a DisplayName.",
        ),
        (
            |package| package.identify(r#" Path="LICENSE""#, ""),
            "An addressable asset has no Path.",
        ),
        (
            |package| package.identify("LICENSE", "NOTICE"),
            "An addressable asset is missing from the VSIX.",
        ),
    ]);
}

/// The extension manifest must hold one supported scope, and no more than the installer can host.
#[test]
fn a_package_with_an_unusable_manifest_is_refused() {
    assert_changes_refused(&[
        (
            |package| package.manifest["scopes"] = json!(["vso.code", "vso.code_write"]),
            "The local VSIX needs exactly the vso.code or vso.code_write scope.",
        ),
        (
            |package| package.manifest["manifestVersion"] = json!(2),
            "Use manifest version 1 without custom contribution types.",
        ),
        (
            |package| package.manifest["contributionTypes"] = json!([{"id": "custom"}]),
            "Use manifest version 1 without custom contribution types.",
        ),
        (
            |package| package.manifest["contributions"] = json!([]),
            "The local VSIX needs between 1 and 64 contributions.",
        ),
        (
            |package| package.manifest["scopes"] = json!(["vso.code_write"]),
            "A vso.code_write VSIX supports exactly one ungated PR tab.",
        ),
    ]);
}

/// Each contribution must hold the properties its kind needs, and nothing the installer doesn't
/// support.
#[test]
fn a_package_with_an_unusable_contribution_is_refused() {
    assert_changes_refused(&[
        (
            |package| package.manifest["contributions"][0]["id"] = json!("the tab"),
            "The VSIX contribution needs a URL-safe ID.",
        ),
        (
            |package| package.manifest["contributions"][0]["properties"]["name"] = json!(""),
            "The VSIX contribution needs a display name.",
        ),
        (
            |package| {
                package.manifest["contributions"][0]["properties"]["uri"] = json!("dist/client.js");
            },
            "The VSIX contribution needs an addressable local HTML asset.",
        ),
        (
            |package| {
                package.manifest["contributions"][1]["properties"]["overrideRules"] = json!([]);
            },
            "Local project features don't support override rules.",
        ),
        (
            |package| {
                package.manifest["contributions"][1]["properties"]["defaultState"] = json!(true);
            },
            "Local features must be off by default and configurable only by the project host.",
        ),
        (
            |package| {
                package.manifest["contributions"][3]["constraints"][0]["properties"]["featureId"] =
                    json!("the preview");
            },
            "A Feature constraint needs a local featureId.",
        ),
        (
            |package| {
                package.manifest["contributions"][3]["constraints"][0]["name"] = json!("Other");
            },
            "Only one Feature constraint per contribution is supported locally.",
        ),
        (
            |package| {
                package.manifest["contributions"][4]["properties"]["registeredObjectId"] =
                    json!("the review");
            },
            "A PR action needs a URL-safe registeredObjectId.",
        ),
    ]);
}

/// The number of entries and the unpacked sizes are limited, even when the package itself is small.
/// Each case goes just past its limit, counting the working package's 15 entries.
#[test]
fn a_package_past_the_size_limits_is_refused() {
    assert_changes_refused(&[
        (
            |package| {
                package
                    .files
                    .extend((0..242).map(|index| (format!("extra/{index}"), Vec::new())));
            },
            "The local VSIX limit is 256 archive entries.",
        ),
        (
            |package| {
                package
                    .files
                    .extend((0..4).map(|index| (format!("extra/{index}"), vec![0; 4 << 20])));
            },
            "The local VSIX limit is 16 MiB decompressed and 4 MiB per file.",
        ),
        (
            |package| {
                package
                    .files
                    .push(("extra".to_owned(), vec![0; (4 << 20) + 1]));
            },
            "The local VSIX limit is 4 MiB per file.",
        ),
    ]);
}

/// A package must hold both manifests, and each must be readable.
#[test]
fn a_package_without_readable_manifests_is_refused() {
    let organization = Organization::start();
    let instance = &organization.instance;
    let identity = Package::review().identity;
    let identity = ("extension.vsixmanifest", identity.as_bytes());
    for (files, message) in [
        (vec![], "The VSIX is missing extension.vsixmanifest."),
        (vec![identity], "The VSIX is missing extension.vsomanifest."),
        (
            vec![("extension.vsixmanifest", &b"\xff"[..])],
            "The VSIX identity manifest must be UTF-8.",
        ),
    ] {
        let refused = install_bytes(instance, &zip(&files));
        assert_refused(&refused, 400, "InvalidVsix", message);
    }
    for (files, message) in [
        (
            vec![("extension.vsixmanifest", &b"<Package"[..])],
            "Invalid VSIX identity XML: ",
        ),
        (
            vec![identity, ("extension.vsomanifest", &b"{"[..])],
            "Invalid VSIX extension JSON: ",
        ),
    ] {
        let refused = install_bytes(instance, &zip(&files));
        assert_refused_starting(&refused, "InvalidVsix", message);
    }
    assert_eq!(
        instance.call("GET", EXTENSIONS, None, None).json(),
        json!([])
    );
}
