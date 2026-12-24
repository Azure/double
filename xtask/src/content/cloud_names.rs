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
//! is false outside tests, such as `#[cfg(test)]`, and each module file that only test code
//! loads, as [`crate::rust_modules`] reads the declarations. Each declaration counts for the file it
//! loads, which a `path` attribute can name. A file that any other declaration may load may be
//! compiled in production, so the rule reads it, and a declaration whose file can't be told keeps
//! every file it may load read. A module file is found from the file that declares it, so only the
//! full check runs the rule.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use azure_double_cloud::{CloudProfile, MSAL_DISCOVERY_HOST};
use proc_macro2::{Literal, TokenStream};

use super::Finding;
use crate::rust_modules::{Build, File, Item, Module, module_folder, walk};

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
    let mut declarations = Vec::new();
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
        walk(tokens, &mut |item| match item {
            Item::Literal(literal) => findings.extend(finding(path, &hosts, literal)),
            Item::Module(module) => declarations.push((path.as_str(), module)),
        });
    }
    let test = test_files(sources, &declarations);
    findings.retain(|finding| !test.contains(&finding.path));
    findings
}

/// The files a declaration may load, as the compiler finds them.
struct Loads {
    /// Every file the declaration may load.
    files: Vec<String>,
    /// The files among them that a `path` attribute names.
    paths: Vec<String>,
    /// The folder of the module's own declared modules, when its file is settled and found by name.
    folder: Option<String>,
    /// Whether the declaration loads one settled file, or one of a pair found by name.
    settled: bool,
}

/// The source files that only test code compiles. A file is test code when a test-only declaration
/// loads it or the module whose folder holds it, and every declaration that may load it is test
/// code. A declaration in a test file is test code. A declaration whose file can't be told keeps
/// each file in its crate, so the rule reads them.
fn test_files(
    sources: &BTreeMap<String, String>,
    declarations: &[(&str, Module)],
) -> BTreeSet<String> {
    // A file that a `path` attribute may load can hold module declarations relative to its own
    // folder or to the folder named for it, so the rule considers both.
    let path_loaded: BTreeSet<String> = declarations
        .iter()
        .filter_map(|(from, module)| loads(from, module, false))
        .flat_map(|found| found.paths)
        .collect();
    let loads: Vec<(&str, &Module, Option<Loads>)> = declarations
        .iter()
        .map(|(from, module)| {
            (
                *from,
                module,
                loads(from, module, path_loaded.contains(*from)),
            )
        })
        .collect();
    let mut test = BTreeSet::new();
    loop {
        let test_code =
            |from: &str, module: &Module| module.build == Build::Test || test.contains(from);
        let unknown: BTreeSet<&str> = loads
            .iter()
            .filter(|(from, module, found)| found.is_none() && !test_code(from, module))
            .map(|(from, _, _)| crate_of(from))
            .collect();
        let next: BTreeSet<String> = sources
            .keys()
            .filter(|file| !unknown.contains(crate_of(file)))
            .filter(|file| {
                let mut covered = false;
                for (from, module, found) in &loads {
                    let Some(found) = found else { continue };
                    let named = found.files.iter().any(|loaded| loaded == *file);
                    if !test_code(from, module) {
                        if named {
                            return false;
                        }
                    } else if found.settled {
                        covered |= named
                            || found.folder.as_ref().is_some_and(|folder| {
                                file.strip_prefix(folder.as_str())
                                    .is_some_and(|rest| rest.starts_with('/'))
                            });
                    }
                }
                covered
            })
            .cloned()
            .collect();
        if next == test {
            return test;
        }
        test = next;
    }
}

/// The crate folder that holds `file`, such as `crates/a`.
fn crate_of(file: &str) -> &str {
    file.match_indices('/')
        .nth(1)
        .map_or(file, |(index, _)| &file[..index])
}

/// The files that `module`, declared in `from`, may load, or `None` when a `path` value can't be
/// read or leaves the repository. When `path_loaded`, `from` itself was loaded by a `path`
/// attribute, so its declared modules may be in either of two folders.
fn loads(from: &str, module: &Module, path_loaded: bool) -> Option<Loads> {
    let file = Path::new(from);
    let root = file
        .file_name()
        .is_some_and(|name| name == "lib.rs" || name == "main.rs");
    let mut folders = vec![module_folder(file, root)];
    if path_loaded {
        folders.push(module_folder(file, true));
        folders.dedup();
    }
    let slash = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let (inline, _) = module.path.split_at(module.path.len() - 1);
    let named: Vec<String> = folders
        .iter()
        .map(|folder| slash(&folder.join(module.path.join("/"))))
        .collect();
    let by_name = || {
        named
            .iter()
            .flat_map(|base| [format!("{base}.rs"), format!("{base}/mod.rs")])
            .collect::<Vec<_>>()
    };
    // A `path` outside inline modules is relative to the declaring file's folder, and inside them,
    // to the folder of the inline module.
    let bases: Vec<PathBuf> = if inline.is_empty() {
        vec![file.parent().map(Path::to_path_buf).unwrap_or_default()]
    } else {
        folders
            .iter()
            .map(|folder| folder.join(inline.join("/")))
            .collect()
    };
    let resolve = |paths: &[String]| -> Option<Vec<String>> {
        bases
            .iter()
            .flat_map(|base| paths.iter().map(move |path| normal(&base.join(path))))
            .collect()
    };
    let settled = folders.len() == 1;
    Some(match &module.file {
        File::Named => Loads {
            files: by_name(),
            paths: Vec::new(),
            folder: settled.then(|| named[0].clone()),
            settled,
        },
        File::Path(path) => {
            let paths = resolve(std::slice::from_ref(path))?;
            Loads {
                files: paths.clone(),
                paths,
                folder: None,
                settled: bases.len() == 1,
            }
        }
        File::Unsettled(paths) => {
            let paths = resolve(paths.as_deref()?)?;
            let mut files = by_name();
            files.extend(paths.iter().cloned());
            Loads {
                files,
                paths,
                folder: None,
                settled: false,
            }
        }
    })
}

/// `path` with `.` and `..` resolved, written with `/`, or `None` when it leaves the repository.
fn normal(path: &Path) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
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

    /// The files in `files` that hold a finding, each with the same public host literal.
    fn reported(files: &[(&str, &str)]) -> Vec<String> {
        let product = "const HOST: &str = \"management.azure.com\";\n";
        let sources: BTreeMap<String, String> = files
            .iter()
            .map(|(path, text)| {
                let text = if text.is_empty() { product } else { text };
                ((*path).to_owned(), text.to_owned())
            })
            .collect();
        check(&sources)
            .into_iter()
            .map(|finding| finding.path)
            .collect()
    }

    #[test]
    fn a_declaration_counts_for_the_file_it_loads() {
        // A `path` names the file, also when a `cfg_attr` that production applies sets it, and
        // inside an inline module it is relative to that module's folder.
        let root = "#[cfg_attr(not(test), cfg(test))]\n#[path = \"fixtures.rs\"]\nmod shared;\n\
                    #[path = \"shared.rs\"]\nmod product;\n#[cfg(test)]\n\
                    #[cfg_attr(not(test), path = \"./data/../checks.rs\")]\nmod checks;\n\
                    mod inner {\n    #[cfg(test)]\n    #[path = \"cases.rs\"]\n    mod cases;\n}\n";
        assert_eq!(
            reported(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/shared.rs", ""),
                ("crates/a/src/fixtures.rs", ""),
                ("crates/a/src/product.rs", ""),
                ("crates/a/src/checks.rs", ""),
                ("crates/a/src/inner/cases.rs", ""),
            ]),
            ["crates/a/src/product.rs", "crates/a/src/shared.rs"]
        );
    }

    #[test]
    fn a_file_that_only_test_code_declares_is_test_code() {
        // A declaration in a test file is test code, and the folder of a test module that its name
        // finds holds test code, but a file that a test `path` loads keeps its own modules read.
        let root =
            "#[cfg(test)]\nmod tests;\n#[cfg(test)]\n#[path = \"support.rs\"]\nmod fixtures;\n";
        assert_eq!(
            reported(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/tests.rs", "mod helpers;\n"),
                ("crates/a/src/tests/helpers.rs", ""),
                ("crates/a/src/tests/stray.rs", ""),
                ("crates/a/src/support.rs", "mod data;\n"),
                ("crates/a/src/data.rs", ""),
                ("crates/a/src/support/data.rs", ""),
            ]),
            ["crates/a/src/data.rs", "crates/a/src/support/data.rs"]
        );
    }

    #[test]
    fn a_declaration_whose_file_is_unsettled_keeps_each_candidate_read() {
        // A `path` that only some builds apply may load either file.
        let root = "#[cfg(test)]\nmod shared;\n#[cfg(test)]\nmod product;\n\
                    #[cfg_attr(feature = \"live\", path = \"shared.rs\")]\nmod product;\n";
        assert_eq!(
            reported(&[
                ("crates/a/src/lib.rs", root),
                ("crates/a/src/shared.rs", ""),
                ("crates/a/src/product.rs", ""),
            ]),
            ["crates/a/src/product.rs", "crates/a/src/shared.rs"]
        );
        // A `path` the rule can't resolve may load any file, so the crate's files are all read,
        // while another crate's test files stay skipped.
        for path in [
            "concat!(\"x\", \".rs\")",
            "\"../../../../x.rs\"",
            "\"/x.rs\"",
        ] {
            let root = format!("#[cfg(test)]\nmod tests;\n#[path = {path}]\nmod other;\n");
            assert_eq!(
                reported(&[
                    ("crates/a/src/lib.rs", &root),
                    ("crates/a/src/tests.rs", ""),
                    ("crates/b/src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
                    ("crates/b/src/tests.rs", ""),
                ]),
                ["crates/a/src/tests.rs"],
                "{path}"
            );
        }
    }
}
