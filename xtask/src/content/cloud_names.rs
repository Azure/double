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
//! Test code sets up names of its own, so the rule skips each item behind a `cfg` condition that
//! is false outside tests, such as `#[cfg(test)]`, and each module file that only test code
//! loads, as [`crate::rust_modules`] reads the declarations. Each declaration counts for the file it
//! loads, which a `path` attribute, on it or on an inline module around it, can name. A file that
//! another declaration the rule reads may load is read, and so is a Cargo target's root, which
//! production compiles whatever loads it. A declaration whose file can't be told keeps every file it
//! may load read. A file outside `src` that only test code loads is test code too, so a declaration
//! in it loads only test code, and a declaration outside test code keeps each file it loads read.
//! A module file is found from the file that declares it, so only the full check runs the rule.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};
use std::str::FromStr;

use azure_double_cloud::{CloudProfile, MSAL_DISCOVERY_HOST};
use proc_macro2::{LexError, Literal, TokenStream};

use super::Finding;
use crate::rust_modules::{Build, File, Item, Module, inline_folders, module_folder, walk};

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

/// Whether `path` is a crate's manifest, which tells the rule the crate's target roots.
pub(super) fn is_manifest(path: &str) -> bool {
    !path.starts_with(PROFILES)
        && path
            .strip_prefix("crates/")
            .and_then(|path| path.split_once('/'))
            .is_some_and(|(_, file)| file == "Cargo.toml")
}

/// Whether `path` is a crate's Rust file outside `src`, such as a build script, whose module
/// declarations the rule follows when production code compiles it.
pub(super) fn is_outside_source(path: &str) -> bool {
    !path.starts_with(PROFILES)
        && path
            .strip_prefix("crates/")
            .and_then(|path| path.split_once('/'))
            .is_some_and(|(_, file)| !file.starts_with("src/"))
        && Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "rs")
}

/// Checks the product code in `sources`, which maps each file the rule reads to its text.
/// `manifests` maps each crate's `Cargo.toml` to its text, and `outside` maps each crate's Rust
/// file outside `src` to its text.
pub(super) fn check(
    sources: &BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
    outside: &BTreeMap<String, String>,
) -> Vec<Finding> {
    let hosts = public_hosts();
    let applications = applications();
    let mut findings = Vec::new();
    let declared = declarations(sources, manifests, outside, |path, item| match item {
        Ok(Item::Literal(literal)) => {
            findings.extend(finding(path, &hosts, &applications, literal));
        }
        Ok(_) => {}
        Err(error) => findings.push(Finding::error(
            path,
            error.span().start().line,
            "The cloud name rule can't read this file as Rust tokens.",
        )),
    });
    let test = test_files(
        sources,
        outside,
        &declared.roots,
        &declared.untold,
        &declared.modules,
    );
    findings.retain(|finding| !test.contains(&finding.path));
    findings
}

/// The files among `files`, one workspace member's Rust files under `src`, that only test code
/// compiles, as this rule decides them. `manifests` maps the member's `Cargo.toml` to its text, and
/// `outside` maps each of its other Rust files to its text.
pub(super) fn test_only(
    files: &BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
    outside: &BTreeMap<String, String>,
) -> BTreeSet<String> {
    let declared = declarations(files, manifests, outside, |_, _| {});
    test_files(
        files,
        outside,
        &declared.roots,
        &declared.untold,
        &declared.modules,
    )
}

/// The `mod name;` declarations of one or more crates, with the roots of their Cargo targets and
/// the crates whose targets can't be told.
struct Declarations<'a> {
    modules: Vec<(&'a str, Module)>,
    roots: BTreeSet<String>,
    untold: BTreeSet<String>,
}

/// Reads the declarations in `sources`, the files under `src`, and in each file in `outside` that
/// production code may load. `visit` gets each other item of each file in `sources`, or the error
/// that keeps the file from being read as Rust tokens.
fn declarations<'a>(
    sources: &'a BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
    outside: &'a BTreeMap<String, String>,
    mut visit: impl FnMut(&str, Result<Item<'_>, LexError>),
) -> Declarations<'a> {
    let mut modules = Vec::new();
    let (roots, mut untold) = targets(sources, outside, manifests);
    for (path, text) in sources {
        match TokenStream::from_str(text) {
            Ok(tokens) => walk(tokens, &mut |item| match item {
                Item::Module(module) => modules.push((path.as_str(), module)),
                item => visit(path, Ok(item)),
            }),
            Err(error) => visit(path, Err(error)),
        }
    }
    // Modules can leave `src` and come back, so the rule follows each declaration outside a
    // test-only item, from every file under `src` and every root outside it, into each file outside
    // `src` it may load, and reads that file's declarations in turn. Whether a file is test code is
    // settled afterwards, over files in `src` and outside it alike.
    let mut queue: Vec<&str> = roots
        .iter()
        .filter_map(|root| outside.get_key_value(root))
        .map(|(path, _)| path.as_str())
        .collect();
    let mut followed: BTreeSet<&str> = queue.iter().copied().collect();
    for (path, module) in &modules {
        follow(outside, &roots, path, module, &mut followed, &mut queue);
    }
    while let Some(path) = queue.pop() {
        let Ok(tokens) = TokenStream::from_str(&outside[path]) else {
            untold.insert(crate_of(path).to_owned());
            continue;
        };
        let mut found = Vec::new();
        walk(tokens, &mut |item| {
            if let Item::Module(module) = item {
                found.push(module);
            }
        });
        for module in found {
            follow(outside, &roots, path, &module, &mut followed, &mut queue);
            modules.push((path, module));
        }
    }
    Declarations {
        modules,
        roots,
        untold,
    }
}

/// Queues each file in `outside` that `module`, declared in `from` outside a test-only item, may
/// load and that the rule hasn't followed yet.
fn follow<'a>(
    outside: &'a BTreeMap<String, String>,
    roots: &BTreeSet<String>,
    from: &str,
    module: &Module,
    followed: &mut BTreeSet<&'a str>,
    queue: &mut Vec<&'a str>,
) {
    if module.build == Build::Test {
        return;
    }
    let loaded = loads(from, module, roots.contains(from), true);
    for file in loaded.iter().flat_map(|loaded| &loaded.files) {
        if let Some((file, _)) = outside.get_key_value(file)
            && followed.insert(file)
        {
            queue.push(file);
        }
    }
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

/// The files that only test code compiles, in `src` or outside it. A file is test code when a
/// test-only declaration loads it or the module whose folder holds it, every declaration that may
/// load it is test code, and it isn't a Cargo target's root. A declaration in a test file is test
/// code, so test code carries through files outside `src`, and a production declaration anywhere
/// keeps a file production. A declaration whose file can't be told, or a crate whose targets can't
/// be told, keeps each file in its crate, so the rule reads them.
fn test_files(
    sources: &BTreeMap<String, String>,
    outside: &BTreeMap<String, String>,
    roots: &BTreeSet<String>,
    untold: &BTreeSet<String>,
    declarations: &[(&str, Module)],
) -> BTreeSet<String> {
    // A file that a `path` attribute may load can hold module declarations relative to its own
    // folder or to the folder named for it, so the rule considers both.
    let path_loaded: BTreeSet<String> = declarations
        .iter()
        .filter_map(|(from, module)| loads(from, module, roots.contains(*from), false))
        .flat_map(|found| found.paths)
        .collect();
    let loads: Vec<(&str, &Module, Option<Loads>)> = declarations
        .iter()
        .map(|(from, module)| {
            (
                *from,
                module,
                loads(
                    from,
                    module,
                    roots.contains(*from),
                    path_loaded.contains(*from),
                ),
            )
        })
        .collect();
    let mut test = BTreeSet::new();
    loop {
        let test_code =
            |from: &str, module: &Module| module.build == Build::Test || test.contains(from);
        let mut unknown: BTreeSet<&str> = loads
            .iter()
            .filter(|(from, module, found)| found.is_none() && !test_code(from, module))
            .map(|(from, _, _)| crate_of(from))
            .collect();
        unknown.extend(untold.iter().map(String::as_str));
        let next: BTreeSet<String> = sources
            .keys()
            .chain(outside.keys())
            .filter(|file| !unknown.contains(crate_of(file)) && !roots.contains(*file))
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
/// read or leaves the repository. When `root`, `from` is a Cargo target's root. When `path_loaded`,
/// `from` itself was loaded by a `path` attribute, so its declared modules may be in either of two
/// folders.
fn loads(from: &str, module: &Module, root: bool, path_loaded: bool) -> Option<Loads> {
    let file = Path::new(from);
    let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut folders = vec![module_folder(file, root)];
    if path_loaded {
        folders.push(module_folder(file, true));
        folders.dedup();
    }
    let (name, inline) = module.path.split_last()?;
    let unsettled = module
        .inline
        .iter()
        .any(|named| matches!(named, File::Unsettled(_)));
    let dirs = inline_folders(file, folders, module, |dir, path| Some(dir.join(path)))?;
    let settled = dirs.len() == 1 && !unsettled;
    let named: Vec<String> = dirs
        .iter()
        .map(|dir| normal(&dir.join(name)))
        .collect::<Option<_>>()?;
    let by_name = || {
        named
            .iter()
            .flat_map(|base| [format!("{base}.rs"), format!("{base}/mod.rs")])
            .collect::<Vec<_>>()
    };
    // A `path` outside inline modules is relative to the declaring file's folder, and inside them,
    // to the folder of the inline module.
    let bases = if inline.is_empty() {
        std::slice::from_ref(&parent)
    } else {
        dirs.as_slice()
    };
    let resolve = |paths: &[String]| -> Option<Vec<String>> {
        bases
            .iter()
            .flat_map(|base| paths.iter().map(move |path| normal(&base.join(path))))
            .collect()
    };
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
                settled: bases.len() == 1 && !unsettled,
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

/// The roots of each crate's Cargo targets among `sources` and `outside`, which production builds
/// compile whatever loads them, and the crates whose targets can't be told. Cargo finds a crate's
/// `src/lib.rs`, `src/main.rs`, each file in `src/bin`, each `main.rs` one folder below it, and
/// `build.rs` itself, and the crate's manifest in `manifests` may name a library, binary or build
/// script root. A root that the manifest names for a target replaces the one Cargo would find for
/// it: a `[lib]` `path` replaces `src/lib.rs`, a `[[bin]]` `path` replaces the binary of the same
/// name, `src/main.rs` for the package's own name, and a `build` value replaces `build.rs`. A
/// manifest that doesn't parse, names a root that can't be read, or turns off Cargo's own search
/// for targets leaves its crate's targets untold.
fn targets(
    sources: &BTreeMap<String, String>,
    outside: &BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut roots: BTreeSet<String> = sources
        .keys()
        .chain(outside.keys())
        .filter(|path| {
            let Some(rest) = path.strip_prefix(crate_of(path)) else {
                return false;
            };
            if rest == "/build.rs" {
                return true;
            }
            match rest
                .strip_prefix("/src/")
                .map(|source| (source, source.strip_prefix("bin/")))
            {
                Some((_, Some(bin))) => bin
                    .split_once('/')
                    .is_none_or(|(_, rest)| rest == "main.rs"),
                Some((source, None)) => source == "lib.rs" || source == "main.rs",
                None => false,
            }
        })
        .cloned()
        .collect();
    let mut untold = BTreeSet::new();
    let crates: BTreeSet<&str> = sources
        .keys()
        .chain(outside.keys())
        .map(|path| crate_of(path))
        .collect();
    for krate in crates {
        let Some(text) = manifests.get(&format!("{krate}/Cargo.toml")) else {
            continue;
        };
        match named_roots(krate, text) {
            Some((named, replaced)) => {
                roots.retain(|root| !replaced.contains(root));
                roots.extend(named);
            }
            None => {
                untold.insert(krate.to_owned());
            }
        }
    }
    (roots, untold)
}

/// The target roots that the manifest `text` of the crate in `krate` names, and the roots Cargo
/// would find that they replace, or `None` when they can't be told.
fn named_roots(krate: &str, text: &str) -> Option<(Vec<String>, BTreeSet<String>)> {
    let manifest: toml::Table = toml::from_str(text).ok()?;
    let package = manifest.get("package").and_then(toml::Value::as_table);
    let searches = ["autolib", "autobins"].iter().all(|key| {
        package
            .and_then(|package| package.get(*key))
            .is_none_or(|value| value.as_bool() != Some(false))
    });
    if !searches {
        return None;
    }
    let at = |path: &str| normal(&Path::new(krate).join(path));
    let mut paths = Vec::new();
    let mut replaced = BTreeSet::new();
    if let Some(path) = manifest.get("lib").and_then(|lib| lib.get("path")) {
        paths.push(at(path.as_str()?)?);
        replaced.insert(format!("{krate}/src/lib.rs"));
    }
    match package.and_then(|package| package.get("build")) {
        Some(toml::Value::Boolean(true)) | None => {}
        Some(toml::Value::Boolean(false)) => {
            replaced.insert(format!("{krate}/build.rs"));
        }
        Some(build) => {
            paths.push(at(build.as_str()?)?);
            replaced.insert(format!("{krate}/build.rs"));
        }
    }
    let name = package.and_then(|package| package.get("name"));
    if let Some(bins) = manifest.get("bin") {
        for bin in bins.as_array()? {
            let Some(path) = bin.get("path") else {
                continue;
            };
            paths.push(at(path.as_str()?)?);
            let Some(bin) = bin.get("name") else {
                continue;
            };
            let bin = bin.as_str()?;
            replaced.insert(format!("{krate}/src/bin/{bin}.rs"));
            replaced.insert(format!("{krate}/src/bin/{bin}/main.rs"));
            if name.and_then(toml::Value::as_str) == Some(bin) {
                replaced.insert(format!("{krate}/src/main.rs"));
            }
        }
    }
    for path in &paths {
        replaced.remove(path);
    }
    Some((paths, replaced))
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

/// Each application ID the public profile holds, with the service it identifies.
fn applications() -> [(&'static str, &'static str); 3] {
    let public = CloudProfile::public();
    [
        ("Resource Manager", public.resource_manager_app_id),
        ("Microsoft Graph", public.graph_app_id),
        ("Key Vault", public.key_vault_app_id),
    ]
}

/// A finding when `literal`, in the file at `path`, names a public cloud host or holds one of
/// the profile's application IDs.
fn finding(
    path: &str,
    hosts: &[String],
    applications: &[(&'static str, &'static str)],
    literal: &Literal,
) -> Option<Finding> {
    let text = literal.to_string().to_ascii_lowercase();
    let message = if let Some(host) = hosts.iter().find(|host| names(&text, host)) {
        format!(
            "This literal names the public cloud host {host}. Read the name from the cloud profile Azure Double runs under."
        )
    } else if let Some((service, id)) = applications.iter().find(|(_, id)| holds(&text, id)) {
        format!(
            "This literal holds {service}'s application ID {id}. Read it from the cloud profile Azure Double runs under."
        )
    } else {
        return None;
    };
    Some(Finding::error(path, literal.span().start().line, message))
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
        check(&sources, &BTreeMap::new(), &BTreeMap::new())
            .iter()
            .map(ToString::to_string)
            .collect()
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
        reported_with(files, &[])
    }

    /// The files in `files` that hold a finding, each with the same public host literal, when each
    /// crate's manifest in `manifests` names its targets.
    fn reported_with(files: &[(&str, &str)], manifests: &[(&str, &str)]) -> Vec<String> {
        let product = "const HOST: &str = \"management.azure.com\";\n";
        let sources: BTreeMap<String, String> = files
            .iter()
            .map(|(path, text)| {
                let text = if text.is_empty() { product } else { text };
                ((*path).to_owned(), text.to_owned())
            })
            .collect();
        let manifests: BTreeMap<String, String> = manifests
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        check(&sources, &manifests, &BTreeMap::new())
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
    fn a_crate_whose_targets_cant_be_told_keeps_each_file_read() {
        // A manifest that doesn't parse, turns off Cargo's own search for targets, or names a root
        // outside the repository leaves the crate's roots untold, so no file in it is test code.
        let files = [
            ("crates/a/src/lib.rs", "#[cfg(test)]\nmod tests;\n"),
            ("crates/a/src/tests.rs", ""),
        ];
        let package = "[package]\nname = \"a\"\n";
        for manifest in [
            "[package\n".to_owned(),
            format!("{package}autobins = false\n"),
            format!("{package}autolib = false\n"),
            format!("{package}\n[lib]\npath = \"../../../lib.rs\"\n"),
            format!("{package}\n[[bin]]\nname = \"b\"\npath = 1\n"),
        ] {
            assert_eq!(
                reported_with(&files, &[("crates/a/Cargo.toml", &manifest)]),
                ["crates/a/src/tests.rs"],
                "{manifest}"
            );
        }
        assert_eq!(
            reported_with(&files, &[("crates/a/Cargo.toml", package)]),
            Vec::<String>::new()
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
