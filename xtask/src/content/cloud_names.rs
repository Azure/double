//! The cloud name rule: product code names no public cloud host. Each of a cloud's names comes
//! from the cloud profile Azure Double runs under, so a host written into the code would stay the
//! public cloud's under Azure Double's own cloud.
//!
//! The rule tokenizes each tracked Rust file under a crate's `src`, except the cloud profile
//! crate's, and reads every literal outside a doc comment. A literal breaks the rule when it names
//! a public cloud host, or a name under one, in any letter case. The hosts are the public
//! profile's: each Resource Manager audience's, Microsoft Graph's and Key Vault's host, the v1.0
//! issuer host, and the instance discovery host. A literal also breaks the rule when it holds one of
//! the profile's application IDs, Resource Manager's, Microsoft Graph's or Key Vault's, as a whole
//! ID. The cloud profile crate holds the hosts and IDs, so this rule keeps no list.
//!
//! Test code sets up names of its own, so the rule skips each item under `#[cfg(test)]` and each
//! module file that a `#[cfg(test)] mod` declaration names. A module file is found from the file
//! that declares it, so only the full check runs the rule.

use std::collections::BTreeMap;
use std::path::Path;
use std::str::FromStr;

use azure_double_cloud::{CloudProfile, MSAL_DISCOVERY_HOST};
use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};

use super::Finding;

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
    let applications = applications();
    let mut findings = Vec::new();
    let mut test_modules = Vec::new();
    for (path, text) in sources {
        let mut scan = Scan {
            path,
            hosts: &hosts,
            applications: &applications,
            findings: Vec::new(),
            test_modules: Vec::new(),
        };
        match TokenStream::from_str(text) {
            Ok(tokens) => scan.items(tokens, &module_folder(path)),
            Err(error) => scan.findings.push(Finding::error(
                path,
                error.span().start().line,
                "The cloud name rule can't read this file as Rust tokens.",
            )),
        }
        findings.extend(scan.findings);
        test_modules.extend(scan.test_modules);
    }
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

/// Each application ID the public profile holds, with the service it identifies.
fn applications() -> [(&'static str, &'static str); 3] {
    let public = CloudProfile::public();
    [
        ("Resource Manager", public.resource_manager_app_id),
        ("Microsoft Graph", public.graph_app_id),
        ("Key Vault", public.key_vault_app_id),
    ]
}

/// The folder that holds the files of the modules `path` declares: a crate root's or `mod.rs`'s
/// own folder, and for any other file, the folder named for it.
fn module_folder(path: &str) -> String {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    match file {
        "lib.rs" | "main.rs" | "mod.rs" => folder.to_owned(),
        _ => format!("{folder}/{}", file.trim_end_matches(".rs")),
    }
}

/// What the rule finds in one file.
struct Scan<'s> {
    path: &'s str,
    hosts: &'s [String],
    /// Each application ID, with the service it identifies.
    applications: &'s [(&'static str, &'static str)],
    findings: Vec<Finding>,
    /// Each module that a `#[cfg(test)] mod <name>;` declaration names, as its folder and name
    /// without an extension.
    test_modules: Vec<String>,
}

impl Scan<'_> {
    /// Reads the items in `tokens`, whose module files are in `folder`.
    fn items(&mut self, tokens: TokenStream, folder: &str) {
        let mut tokens = tokens.into_iter().peekable();
        let mut after_mod = false;
        let mut module = None;
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Punct(punct) if punct.as_char() == '#' => {
                    let inner = tokens.next_if(|token| is_punct(token, '!')).is_some();
                    let Some(TokenTree::Group(attribute)) = tokens.next() else {
                        continue;
                    };
                    match attribute_name(&attribute.stream()).as_deref() {
                        Some("doc") => {}
                        Some("cfg") if test_only(&attribute.stream()) => {
                            if inner {
                                return;
                            }
                            self.skip_item(&mut tokens, folder);
                        }
                        _ => self.items(attribute.stream(), folder),
                    }
                }
                TokenTree::Ident(ident) => {
                    module = after_mod.then(|| ident.to_string());
                    after_mod = ident == "mod";
                }
                TokenTree::Group(group) => {
                    // An inline module's own modules are in the folder named for it.
                    let inner = match module.take() {
                        Some(name) if group.delimiter() == Delimiter::Brace => {
                            format!("{folder}/{name}")
                        }
                        _ => folder.to_owned(),
                    };
                    after_mod = false;
                    self.items(group.stream(), &inner);
                }
                TokenTree::Literal(literal) => {
                    (after_mod, module) = (false, None);
                    self.literal(&literal);
                }
                TokenTree::Punct(_) => (after_mod, module) = (false, None),
            }
        }
    }

    /// Skips the item after a `#[cfg(test)]` attribute, through its body or its final `;`, and
    /// records the module file a `mod <name>;` declaration names.
    fn skip_item(&mut self, tokens: &mut impl Iterator<Item = TokenTree>, folder: &str) {
        let mut after_mod = false;
        let mut name = None;
        for token in tokens {
            match token {
                TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => return,
                TokenTree::Punct(punct) if punct.as_char() == ';' => {
                    if let Some(name) = name {
                        self.test_modules.push(format!("{folder}/{name}"));
                    }
                    return;
                }
                TokenTree::Ident(ident) => {
                    if after_mod {
                        name = Some(ident.to_string());
                    }
                    after_mod = ident == "mod";
                }
                _ => after_mod = false,
            }
        }
    }

    /// Adds a finding when `literal` names a public cloud host or holds an application ID.
    fn literal(&mut self, literal: &Literal) {
        let text = literal.to_string().to_ascii_lowercase();
        let message = if let Some(host) = self.hosts.iter().find(|host| names(&text, host)) {
            format!(
                "This literal names the public cloud host {host}. Read the name from the cloud profile Azure Double runs under."
            )
        } else if let Some((service, id)) =
            self.applications.iter().find(|(_, id)| holds(&text, id))
        {
            format!(
                "This literal holds {service}'s application ID {id}. Read it from the cloud profile Azure Double runs under."
            )
        } else {
            return;
        };
        let line = literal.span().start().line;
        self.findings.push(Finding::error(self.path, line, message));
    }
}

/// Whether `token` is the punctuation `character`.
fn is_punct(token: &TokenTree, character: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == character)
}

/// The name of the attribute whose tokens inside the brackets are `tokens`.
fn attribute_name(tokens: &TokenStream) -> Option<String> {
    match tokens.clone().into_iter().next() {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

/// Whether the attribute is `cfg(test)`, which leaves its item out of every build but a test's.
fn test_only(tokens: &TokenStream) -> bool {
    let Some(TokenTree::Group(condition)) = tokens.clone().into_iter().nth(1) else {
        return false;
    };
    let condition: Vec<String> = condition
        .stream()
        .into_iter()
        .map(|token| token.to_string())
        .collect();
    condition == ["test"]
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

/// Whether lowercase `text` holds `id` as a whole ID: not inside a longer run of letters, digits
/// and hyphens.
fn holds(text: &str, id: &str) -> bool {
    let id_character = |character: char| character.is_ascii_alphanumeric() || character == '-';
    text.match_indices(id).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + id.len()..].chars().next();
        !before.is_some_and(id_character) && !after.is_some_and(id_character)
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
    fn a_literal_that_holds_an_application_id_of_the_profile_fails() {
        let text = "const ARM: &str = \"797f4846-ba00-4fd7-ba43-dac1f8f63013\";\nconst AUDIENCES: [&str; 2] = [\n    \"00000003-0000-0000-C000-000000000000\",\n    \"api://cfa8b339-82a2-471a-a3c9-0fc0be7a4093/.default\",\n];\nconst OTHER: [&str; 2] = [\"x797f4846-ba00-4fd7-ba43-dac1f8f63013\", \"00000003-0000-0000-c000-0000000000001\"];\n";
        let finding = |line, service, id| {
            format!(
                "error: crates/a/src/lib.rs:{line}: This literal holds {service}'s application ID {id}. Read it from the cloud profile Azure Double runs under."
            )
        };

        assert_eq!(
            messages(&[("crates/a/src/lib.rs", text)]),
            [
                finding(
                    1,
                    "Resource Manager",
                    "797f4846-ba00-4fd7-ba43-dac1f8f63013"
                ),
                finding(3, "Microsoft Graph", "00000003-0000-0000-c000-000000000000"),
                finding(4, "Key Vault", "cfa8b339-82a2-471a-a3c9-0fc0be7a4093"),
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
}
