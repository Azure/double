//! Generates the list of declarations this build serves, so that no source file keeps it.
//!
//! A provider crate declares itself in its own manifest:
//!
//! ```toml
//! [package.metadata.azure-double]
//! provider = true
//! ```
//!
//! This script reads the path dependencies of `azure-double`, and for each one that has that
//! key, adds a call to `<crate>::declaration()`. A crate without the key is a library and is
//! never started. The script fails, naming the crate, when a path dependency with the key is
//! `optional`, because an optional dependency may not be linked, and when a workspace crate has
//! the key and `azure-double` doesn't depend on it, because that provider would silently never
//! run. The generated `declarations()` function is included by `main.rs`.
//!
//! The script also sets `AZURE_DOUBLE_BUILD_VERSION`, the version that `azure-double --version`
//! and `/api/status` report, by the rule in `build/version.rs`. It reads no Git, so a build
//! without `AZURE_DOUBLE_VERSION` reports the version of a build without a commit, and `cargo
//! xtask package` sets `AZURE_DOUBLE_VERSION` to the commit's version.
//!
//! A proof package builds `src/graph/range.rs` as its own library with a `verus` feature, which
//! this package doesn't define, so the script declares that feature to the compiler.

#[path = "build/version.rs"]
mod version;

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = cargo_directory("CARGO_MANIFEST_DIR");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/version.rs");
    println!("cargo:rerun-if-env-changed={}", version::VARIABLE);
    println!("cargo::rustc-check-cfg=cfg(feature, values(\"verus\"))");
    let identity = version::identity(
        &variable("CARGO_PKG_VERSION").expect("cargo sets it"),
        variable(version::VARIABLE).as_deref(),
        None,
    )
    .unwrap_or_else(|problem| panic!("{problem}"));
    println!("cargo:rustc-env=AZURE_DOUBLE_BUILD_VERSION={identity}");
    let manifest = read(&manifest_dir.join("Cargo.toml"));

    let mut calls = Vec::new();
    let mut depended = BTreeSet::new();
    if let Some(dependencies) = manifest.get("dependencies").and_then(toml::Value::as_table) {
        for (name, dependency) in dependencies {
            let Some(path) = dependency.get("path").and_then(toml::Value::as_str) else {
                continue;
            };
            let dependency_manifest = manifest_dir.join(path).join("Cargo.toml");
            println!("cargo:rerun-if-changed={}", dependency_manifest.display());
            depended.insert(name.clone());
            if !is_provider(&read(&dependency_manifest)) {
                continue;
            }
            let optional = dependency
                .get("optional")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false);
            assert!(
                !optional,
                "The crate '{name}' declares a provider, so azure-double can't depend on it with \
                 `optional = true`: an optional dependency may not be linked."
            );
            calls.push(format!("{}::declaration()", name.replace('-', "_")));
        }
    }

    // A workspace crate that declares a provider must be a dependency, or it would never run.
    if let Some(crates) = manifest_dir.parent() {
        for entry in fs::read_dir(crates)
            .expect("the crates directory is readable")
            .flatten()
        {
            let candidate = entry.path().join("Cargo.toml");
            if !candidate.is_file() {
                continue;
            }
            println!("cargo:rerun-if-changed={}", candidate.display());
            let found = read(&candidate);
            let name = found
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(toml::Value::as_str)
                .unwrap_or_default();
            assert!(
                !is_provider(&found) || depended.contains(name),
                "The crate '{name}' declares a provider, but azure-double doesn't depend on it, so \
                 the provider would never start. Add a path dependency on it to azure-double's \
                 Cargo.toml."
            );
        }
    }

    let mut source = String::from(
        "/// Every declaration of a provider crate this build serves, generated from the manifests.\n\
         fn declarations() -> Vec<Declaration> {\n    vec![\n",
    );
    for call in &calls {
        writeln!(source, "        {call},").expect("a string accepts text");
    }
    source.push_str("    ]\n}\n");
    let out = cargo_directory("OUT_DIR").join("declarations.rs");
    fs::write(out, source).expect("the output directory is writable");
}

/// The directory that Cargo's environment variable `name` names. Cargo declares a build script's
/// configuration in its environment, so this is the script's only reader of it.
#[expect(
    clippy::disallowed_methods,
    reason = "Cargo declares a build script's configuration in its environment variables"
)]
fn cargo_directory(name: &str) -> PathBuf {
    PathBuf::from(env::var_os(name).expect("cargo sets it"))
}

/// The value of the environment variable `name`, or `None` when it isn't set.
#[expect(
    clippy::disallowed_methods,
    reason = "Cargo and the person who builds declare a build's version in environment variables"
)]
fn variable(name: &str) -> Option<String> {
    match env::var(name) {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(value)) => panic!("{name} is not UTF-8: {}", value.display()),
    }
}

/// Whether a manifest says its crate declares a provider.
fn is_provider(manifest: &toml::Value) -> bool {
    manifest
        .get("package")
        .and_then(|package| package.get("metadata"))
        .and_then(|metadata| metadata.get("azure-double"))
        .and_then(|table| table.get("provider"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

fn read(path: &Path) -> toml::Value {
    let text = fs::read_to_string(path).expect("a manifest the build names is readable");
    toml::from_str(&text).expect("a manifest is valid TOML")
}
