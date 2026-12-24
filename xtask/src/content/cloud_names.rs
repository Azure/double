//! The cloud name rule: product code names no public cloud host. Each of a cloud's names comes
//! from the cloud profile Azure Double runs under, so a host written into the code would stay the
//! public cloud's under Azure Double's own cloud.
//!
//! The rule tokenizes each tracked Rust file under a crate's `src`, except the cloud profile
//! crate's, and reads every literal outside a doc comment. A literal breaks the rule when it names
//! a public cloud host, or a name under one, in any letter case. The hosts are the public
//! profile's: each Resource Manager audience's, Microsoft Graph's and Key Vault's host, the v1.0
//! issuer host, and the instance discovery host. The cloud profile crate holds them, so this rule
//! keeps no list.
//!
//! Test code sets up names of its own, so the rule skips each item behind a `cfg` condition that
//! is false outside tests, such as `#[cfg(test)]`, and each module file that only such `mod`
//! declarations name, as [`crate::rust_modules`] reads them. A file that any other declaration
//! names may be compiled in production, so the rule reads it. A module file is found from the file
//! that declares it, so only the full check runs the rule.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

use azure_double_cloud::{CloudProfile, MSAL_DISCOVERY_HOST};
use proc_macro2::{Literal, TokenStream};

use super::Finding;
use crate::rust_modules::{Build, Item, module_folder, walk};

/// The cloud profile crate, which writes the public cloud's names down.
const PROFILES: &str = "crates/azure-double-cloud/";

/// Whether the rule reads the file: a Rust file under a crate's `src`, outside the cloud profile
/// crate.
pub(super) fn applies(path: &str) -> bool {
    !path.starts_with(PROFILES)
        && path
            .strip_prefix("crates/")
            .and_then(|path| path.split_once('/'))
            .is_some_and(|(_, file)| file.starts_with("src/"))
        && Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "rs")
}

/// Checks the product code in `sources`, which maps each file the rule reads to its text.
pub(super) fn check(sources: &BTreeMap<String, String>) -> Vec<Finding> {
    let hosts = public_hosts();
    let mut findings = Vec::new();
    // Each declared module file, and whether every declaration that names it is test code.
    let mut modules = BTreeMap::new();
    for (path, text) in sources {
        let tokens = match TokenStream::from_str(text) {
            Ok(tokens) => tokens,
            Err(error) => {
                findings.push(Finding::error(
                    path,
                    error.span().start().line,
                    "The cloud name rule can't read this file as Rust tokens.",
                ));
                continue;
            }
        };
        let file = Path::new(path);
        let root = file
            .file_name()
            .is_some_and(|name| name == "lib.rs" || name == "main.rs");
        let folder = module_folder(file, root);
        walk(tokens, &mut |item| match item {
            Item::Literal(literal) => findings.extend(finding(path, &hosts, literal)),
            Item::Module(module) => {
                let test = modules
                    .entry(format!(
                        "{}/{}",
                        folder.to_string_lossy(),
                        module.path.join("/")
                    ))
                    .or_insert(true);
                *test &= module.build == Build::Test;
            }
        });
    }
    let test_modules: Vec<&String> = modules
        .iter()
        .filter_map(|(module, test)| test.then_some(module))
        .collect();
    findings.retain(|finding| {
        !test_modules.iter().any(|module| {
            finding
                .path
                .strip_prefix(module.as_str())
                .is_some_and(|rest| rest == ".rs" || rest.starts_with('/'))
        })
    });
    findings
}
/// The public cloud's hosts, as the public profile names them.
fn public_hosts() -> Vec<String> {
    let public = CloudProfile::public();
    let mut hosts: Vec<String> = public
        .resource_manager_audiences
        .iter()
        .chain([&public.graph_resource_id, &public.key_vault_audience])
        .map(|url| {
            let name = url.strip_prefix("https://").unwrap_or(url);
            name.split(['/', ':']).next().unwrap_or(name).to_owned()
        })
        .chain([
            public.v1_issuer_host.clone(),
            MSAL_DISCOVERY_HOST.to_owned(),
        ])
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// A finding when `literal`, in the file at `path`, names a public cloud host.
fn finding(path: &str, hosts: &[String], literal: &Literal) -> Option<Finding> {
    let text = literal.to_string().to_ascii_lowercase();
    let host = hosts.iter().find(|host| names(&text, host))?;
    Some(Finding::error(
        path,
        literal.span().start().line,
        format!(
            "This literal names the public cloud host {host}. Read the name from the cloud profile Azure Double runs under."
        ),
    ))
}
/// Whether lowercase `text` names `host`, or a name under it, as a whole name: not as part of a
/// longer label, and not with more labels after it, though an absolute name's final `.` counts.
fn names(text: &str, host: &str) -> bool {
    let name_character =
        |character: char| character.is_ascii_alphanumeric() || "-.".contains(character);
    text.match_indices(host).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = &text[at + host.len()..];
        let after = after.strip_prefix('.').unwrap_or(after);
        before.is_none_or(|character| character == '.' || !name_character(character))
            && after
                .chars()
                .next()
                .is_none_or(|character| !name_character(character))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages(files: &[(&str, &str)]) -> Vec<String> {
        let sources = files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        check(&sources).iter().map(ToString::to_string).collect()
    }

    fn message(path: &str, line: usize, host: &str) -> String {
        format!(
            "error: {path}:{line}: This literal names the public cloud host {host}. Read the name from the cloud profile Azure Double runs under."
        )
    }

    #[test]
    fn the_rule_reads_product_rust_outside_the_cloud_profile_crate() {
        for (path, read) in [
            ("crates/azure-double/src/cli/init.rs", true),
            ("crates/azure-double-entra/src/lib.rs", true),
            ("crates/azure-double-cloud/src/lib.rs", false),
            ("crates/azure-double/tests/addressing.rs", false),
            ("crates/azure-double/build.rs", false),
            ("crates/azure-double/src/README.md", false),
            ("xtask/src/content.rs", false),
        ] {
            assert_eq!(applies(path), read, "{path}");
        }
    }

    #[test]
    fn a_literal_that_names_a_public_host_fails() {
        let text = "fn seed() -> [&'static str; 5] {\n    [\n        \"https://management.azure.com/\",\n        \"HTTPS://Management.Core.Windows.Net\", r#\"graph.microsoft.com.\"#,\n        \"https://x.sts.windows.net/tenant/\",\n        \"*.Vault.Azure.Net\",\n    ]\n}\n";

        assert_eq!(
            messages(&[("crates/a/src/lib.rs", text)]),
            [
                message("crates/a/src/lib.rs", 3, "management.azure.com"),
                message("crates/a/src/lib.rs", 4, "management.core.windows.net"),
                message("crates/a/src/lib.rs", 4, "graph.microsoft.com"),
                message("crates/a/src/lib.rs", 5, "sts.windows.net"),
                message("crates/a/src/lib.rs", 6, "vault.azure.net"),
            ]
        );
    }

    #[test]
    fn a_literal_in_an_attribute_other_than_a_doc_comment_fails() {
        let text = "#[expect(dead_code, reason = \"login.microsoftonline.com\")]\nfn f() {}\n";

        assert_eq!(
            messages(&[("crates/a/src/lib.rs", text)]),
            [message(
                "crates/a/src/lib.rs",
                1,
                "login.microsoftonline.com"
            )]
        );
    }

    #[test]
    fn a_name_that_only_contains_a_public_host_passes() {
        let text = "const NAMES: [&str; 3] = [\"management.azure.com.example\", \"my-graph.microsoft.com\", \"xsts.windows.net\"];\n";

        assert_eq!(
            messages(&[("crates/a/src/lib.rs", text)]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_code_and_doc_comments_pass() {
        let root = "//! Serves https://management.azure.com/ names.\n\n/// Like `graph.microsoft.com`.\nfn f() {}\n\n#[cfg(test)]\nmod tests {\n    const HOST: &str = \"graph.microsoft.com\";\n}\n\n#[cfg(test)]\nconst ISSUER: &str = \"https://sts.windows.net/\";\n\n#[cfg(test)]\npub(crate) mod race;\n\nmod routes {\n    #[cfg(test)]\n    mod tests;\n}\n";
        let test = "const HOST: &str = \"management.azure.com\";\n";

        assert_eq!(
            messages(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/race.rs", test),
                ("crates/a/src/routes/tests.rs", test),
                ("crates/a/src/routes/tests/more.rs", test),
            ]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_module_without_cfg_test_is_product_code() {
        let root = "#[cfg(not(test))]\nmod live;\nmod tests;\n";
        let product = "const HOST: &str = \"management.azure.com\";\n";

        assert_eq!(
            messages(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/live.rs", product),
                ("crates/a/src/tests.rs", product),
            ]),
            [
                message("crates/a/src/live.rs", 1, "management.azure.com"),
                message("crates/a/src/tests.rs", 1, "management.azure.com"),
            ]
        );
    }

    #[test]
    fn a_file_that_a_production_declaration_compiles_is_product_code() {
        let root = "#[cfg(all(test))]\nmod shared;\n#[cfg(not(test))]\nmod shared;\n";
        let product = "const HOST: &str = \"management.azure.com\";\n";

        assert_eq!(
            messages(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/shared.rs", product),
            ]),
            [message("crates/a/src/shared.rs", 1, "management.azure.com")]
        );
    }
}
