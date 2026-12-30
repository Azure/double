//! The crate boundary rule, which keeps Azure Resource Manager apart from the services whose
//! resources it serves. It compares several files, so only the full check runs it.
//!
//! - Only `azure-double`, the server, depends on `azure-double-arm`, Azure Resource Manager.
//! - `azure-double-arm` depends on no provider's crate, directly or through another crate: a crate
//!   whose routes declare a resource type on Resource Manager. The rule knows such a crate by a
//!   string literal in the production code of its `src` folder that has the form of a resource
//!   type's route template, which the resource type table of `azure-double-provider` reads.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::path::Path;

use proc_macro2::TokenStream;
use toml::{Table, Value};

use super::Finding;
use super::layout::{self, Manifest};
use crate::rust_modules::{Build, Item, module_folder, walk};

const SERVER: &str = "azure-double";
const ARM: &str = "azure-double-arm";

/// A dependency of a member.
struct Dependency {
    /// The package it names, which may differ from the key it is written under.
    package: String,
    key: String,
    /// Whether only the member's tests, examples and benches use it.
    dev: bool,
}

/// Finds each member of the workspace whose root manifest is `root` that breaks the boundary.
/// `paths` lists every tracked file, and `read` gives a file's text.
pub(super) fn check(
    root: &Table,
    manifests: &[Manifest],
    paths: &[String],
    read: impl Fn(&str) -> Result<Option<String>, Box<dyn Error>>,
) -> Result<Vec<Finding>, Box<dyn Error>> {
    let members: BTreeMap<&str, &Manifest> = manifests
        .iter()
        .filter_map(|manifest| {
            let name = manifest.table.get("package")?.get("name")?.as_str()?;
            Some((name, manifest))
        })
        .collect();
    let mut findings = Vec::new();
    for (name, manifest) in &members {
        if *name == SERVER || *name == ARM {
            continue;
        }
        for dependency in dependencies(root, &manifest.table) {
            if dependency.package == ARM {
                findings.push(Finding::error(
                    &manifest.path,
                    layout::line_of(&manifest.text, &dependency.key),
                    format!(
                        "{name} depends on {ARM}. Only {SERVER}, the server, may depend on it. A provider reaches Azure Resource Manager through the contract, azure-double-provider."
                    ),
                ));
            }
        }
    }
    let Some(arm) = members.get(ARM) else {
        return Ok(findings);
    };
    // Each package to look at, with the dependency of Resource Manager that leads to it.
    let mut queue: VecDeque<(String, String, String)> = dependencies(root, &arm.table)
        .into_iter()
        .map(|dependency| {
            (
                dependency.package.clone(),
                dependency.package,
                dependency.key,
            )
        })
        .collect();
    let mut seen = BTreeSet::from([ARM.to_owned()]);
    while let Some((package, first, key)) = queue.pop_front() {
        let Some(member) = members.get(package.as_str()) else {
            continue;
        };
        if !seen.insert(package.clone()) {
            continue;
        }
        if let Some((file, line)) = resource_type_template(&member.path, paths, &read)? {
            let dependency = if package == first {
                format!("{ARM} depends on {package}")
            } else {
                format!("{ARM} depends, through {first}, on {package}")
            };
            findings.push(Finding::error(
                &arm.path,
                layout::line_of(&arm.text, &key),
                format!(
                    "{dependency}, whose route template at {file}:{line} declares a Resource Manager resource type. Azure Resource Manager doesn't depend on a provider's crate. Move what both need into a crate that declares no resource type."
                ),
            ));
        }
        // A crate's development dependencies aren't built for the crates that depend on it.
        for dependency in dependencies(root, &member.table) {
            if !dependency.dev {
                queue.push_back((dependency.package, first.clone(), key.clone()));
            }
        }
    }
    Ok(findings)
}

/// Every dependency of `manifest`, a member of the workspace whose root manifest is `root`.
fn dependencies(root: &Table, manifest: &Table) -> Vec<Dependency> {
    let shared = root
        .get("workspace")
        .and_then(|workspace| workspace.get("dependencies"));
    let mut tables: Vec<&Table> = vec![manifest];
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        tables.extend(targets.values().filter_map(Value::as_table));
    }
    let mut found = Vec::new();
    for table in tables {
        for (kind, dev) in [
            ("dependencies", false),
            ("build-dependencies", false),
            ("dev-dependencies", true),
        ] {
            let Some(entries) = table.get(kind).and_then(Value::as_table) else {
                continue;
            };
            for (key, entry) in entries {
                let inherited = entry.get("workspace").and_then(Value::as_bool) == Some(true);
                let entry = if inherited {
                    shared.and_then(|shared| shared.get(key))
                } else {
                    Some(entry)
                };
                let package = entry
                    .and_then(|entry| entry.get("package"))
                    .and_then(Value::as_str)
                    .unwrap_or(key);
                found.push(Dependency {
                    package: package.to_owned(),
                    key: key.clone(),
                    dev,
                });
            }
        }
    }
    found
}

/// The file and line of a resource type's route template in the production code of the `src`
/// folder beside the manifest at `manifest`.
fn resource_type_template(
    manifest: &str,
    paths: &[String],
    read: &impl Fn(&str) -> Result<Option<String>, Box<dyn Error>>,
) -> Result<Option<(String, usize)>, Box<dyn Error>> {
    let Some(folder) = manifest.strip_suffix("Cargo.toml") else {
        return Ok(None);
    };
    let src = format!("{folder}src/");
    let mut templates = Vec::new();
    let mut tests = BTreeSet::new();
    for path in paths {
        let Some(name) = path.strip_prefix(&src) else {
            continue;
        };
        if Path::new(name)
            .extension()
            .is_none_or(|extension| extension != "rs")
        {
            continue;
        }
        let Some(text) = read(path)? else {
            continue;
        };
        // The cloud name rule reports a file that isn't Rust tokens.
        let Ok(tokens) = text.parse::<TokenStream>() else {
            continue;
        };
        walk(tokens, &mut |item| match item {
            Item::Literal(literal) => {
                if syn::parse_str::<syn::LitStr>(&literal.to_string())
                    .is_ok_and(|text| declares_resource_type(&text.value()))
                {
                    templates.push((path.clone(), literal.span().start().line));
                }
            }
            Item::Module(module) if module.build == Build::Test => {
                let crate_root = name == "lib.rs" || name == "main.rs";
                let file = module_folder(Path::new(path), crate_root)
                    .join(module.path.join("/"))
                    .to_string_lossy()
                    .replace('\\', "/");
                tests.insert(format!("{file}.rs"));
                tests.insert(format!("{file}/mod.rs"));
            }
            Item::Module(_) => {}
        });
    }
    Ok(templates
        .into_iter()
        .find(|(file, _)| !tests.contains(file)))
}

/// Whether `text` has the form of a route template that names a resource type: a tenant,
/// subscription or resource group scope, then `providers`, a namespace, and type segments that
/// alternate with name captures.
fn declares_resource_type(text: &str) -> bool {
    let Some(path) = text.strip_prefix('/') else {
        return false;
    };
    let segments: Vec<&str> = path.strip_suffix('/').unwrap_or(path).split('/').collect();
    let is = |segment: &str, word: &str| segment.eq_ignore_ascii_case(word);
    let Some(providers) = segments.iter().position(|segment| is(segment, "providers")) else {
        return false;
    };
    let capture =
        |segment: &str| segment.len() > 2 && segment.starts_with('{') && segment.ends_with('}');
    let literal = |segment: &str| !segment.is_empty() && !segment.contains(['{', '}']);
    let scope = match segments[..providers] {
        [] => true,
        [subscriptions, id] => is(subscriptions, "subscriptions") && capture(id),
        [subscriptions, id, groups, group] => {
            is(subscriptions, "subscriptions")
                && capture(id)
                && is(groups, "resourceGroups")
                && capture(group)
        }
        _ => false,
    };
    let Some((namespace, types)) = segments[providers + 1..].split_first() else {
        return false;
    };
    scope
        && literal(namespace)
        && !types.is_empty()
        && types.chunks(2).all(|pair| {
            literal(pair[0])
                && !is(pair[0], "providers")
                && pair.get(1).is_none_or(|name| capture(name))
        })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    /// Adds each file under `folder`, relative to `root`, to `paths`.
    fn list(root: &Path, folder: &str, paths: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(root.join(folder)) else {
            return;
        };
        for entry in entries {
            let entry = entry.expect("the folder is readable");
            let path = format!("{folder}/{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                list(root, &path, paths);
            } else {
                paths.push(path);
            }
        }
    }

    #[test]
    fn the_real_workspace_keeps_the_boundary_and_its_providers_are_found() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
        let read = |path: &str| -> Result<Option<String>, Box<dyn Error>> {
            Ok(Some(fs::read_to_string(root.join(path))?))
        };
        let manifest = |path: &str| {
            let text = fs::read_to_string(root.join(path)).expect("the manifest is readable");
            let table = layout::parse(path, &text).expect("the manifest is TOML");
            Manifest {
                path: path.to_owned(),
                text,
                table,
            }
        };
        let workspace = manifest(layout::ROOT).table;
        let folders = layout::Members::read(&workspace)
            .folders(&root)
            .expect("the members are listed");
        let mut paths = Vec::new();
        for folder in &folders {
            list(&root, &format!("{folder}/src"), &mut paths);
        }
        let mut manifests: Vec<Manifest> = folders
            .iter()
            .map(|folder| manifest(&format!("{folder}/Cargo.toml")))
            .collect();

        let kept = check(&workspace, &manifests, &paths, read).expect("the sources are readable");
        assert!(kept.is_empty(), "{kept:?}");

        // The rule finds the providers whose routes are on Resource Manager, so it isn't passing
        // for want of recognizing them.
        let providers = [
            "azure-double-event-hubs",
            "azure-double-keyvault",
            "azure-double-service-bus",
            "azure-double-storage",
        ];
        let added = manifests
            .iter_mut()
            .find(|manifest| manifest.path == "crates/azure-double-arm/Cargo.toml")
            .and_then(|arm| arm.table.get_mut("dependencies"))
            .and_then(Value::as_table_mut)
            .expect("Azure Resource Manager is a member with dependencies");
        for provider in providers {
            added.insert(provider.to_owned(), Value::Table(Table::new()));
        }
        let broken = check(&workspace, &manifests, &paths, read).expect("the sources are readable");
        for provider in providers {
            let expected = format!("{ARM} depends on {provider}, ");
            assert!(
                broken
                    .iter()
                    .any(|finding| finding.message.starts_with(&expected)),
                "{expected}{broken:?}"
            );
        }
    }
}
