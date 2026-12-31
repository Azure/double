//! The proof list in the pins file, the packages that opt in, and the production source each
//! proof package builds.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::{Inputs, PINS, Result, output};
use crate::cargo;
use crate::rust_modules::{self, Build, module_folder};

const KEYS: [&str; 5] = ["version", "x86-linux-sha256", "rust", "z3", "proofs"];
const FIELDS: [&str; 5] = ["manifest", "package", "production", "source", "functions"];

/// A proof package, the production package and source it builds, and the full paths of the
/// executable functions it must verify.
#[derive(Debug)]
pub(super) struct Proof {
    pub(super) manifest: String,
    pub(super) package: String,
    pub(super) production: String,
    pub(super) source: String,
    pub(super) functions: Vec<String>,
}

/// A listed function and the name Verus reports for it in the proof package.
#[derive(Debug)]
pub(super) struct Target {
    pub(super) function: String,
    pub(super) reported: String,
}

/// Reads the manifests, the pins and each proof's source and lockfile, and checks that the
/// listed proof packages are exactly the ones that opt in.
pub(super) fn read(root: &Path) -> Result<(Inputs, Vec<Proof>)> {
    // The proof workspaces aren't members of the product workspace. Include new manifests in
    // the working tree, but leave out dependency policy and lint fixtures.
    let manifests = output(Command::new("git").current_dir(root).args([
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
        "Cargo.toml",
        "**/Cargo.toml",
        ":!tests",
    ]))?;
    let mut inputs = Inputs::new();
    let mut enabled = BTreeSet::new();
    for path in manifests.split_terminator('\0') {
        let text = read_file(root, path)?;
        let manifest: Value =
            toml::from_str(&text).map_err(|error| format!("cannot parse {path}: {error}"))?;
        if manifest["package"]["metadata"]["verus"]["verify"] == true {
            enabled.insert(path.to_owned());
        }
        inputs.insert(path.to_owned(), text);
    }
    for path in [PINS, "rust-toolchain.toml", "deny.toml"] {
        inputs.insert(path.to_owned(), read_file(root, path)?);
    }
    let proofs = parse(&inputs[PINS])?;
    for path in &enabled {
        if !proofs.iter().any(|proof| &proof.manifest == path) {
            return Err(format!(
                "{path} sets package.metadata.verus.verify = true, but {PINS} doesn't list it"
            )
            .into());
        }
    }
    for proof in &proofs {
        if !enabled.contains(&proof.manifest) {
            return Err(format!(
                "{PINS} lists {}, so it must set package.metadata.verus.verify = true",
                proof.manifest
            )
            .into());
        }
        let lock = Path::new(&proof.manifest).with_file_name("Cargo.lock");
        for path in [proof.source.clone(), slash(&lock)] {
            let text = read_file(root, &path)?;
            inputs.insert(path, text);
        }
    }
    Ok((inputs, proofs))
}

/// The manifest of each proof that the pins file lists, read as [`read`] reads the list.
pub(super) fn manifests(root: &Path) -> Result<Vec<String>> {
    Ok(parse(&read_file(root, PINS)?)?
        .into_iter()
        .map(|proof| proof.manifest)
        .collect())
}

fn read_file(root: &Path, path: &str) -> Result<String> {
    fs::read_to_string(root.join(path))
        .map_err(|error| format!("cannot read {path}: {error}").into())
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn parse(text: &str) -> Result<Vec<Proof>> {
    let pins: Value =
        toml::from_str(text).map_err(|error| format!("cannot parse {PINS}: {error}"))?;
    let table = pins.as_object().ok_or("the pins must be a table")?;
    if let Some(key) = table.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(
            format!("{PINS} has an unknown key {key}. List each proof in [[proofs]].").into(),
        );
    }
    let entries = pins["proofs"]
        .as_array()
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| format!("{PINS} must list at least one proof in [[proofs]]"))?;
    let mut seen = BTreeSet::new();
    let mut proofs = Vec::new();
    for entry in entries {
        let fields = entry
            .as_object()
            .ok_or_else(|| format!("each [[proofs]] in {PINS} must be a table"))?;
        if let Some(key) = fields.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("[[proofs]] in {PINS} has an unknown key {key}").into());
        }
        let field = |key: &str| {
            entry[key]
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("each [[proofs]] in {PINS} must set {key}"))
        };
        let proof = Proof {
            manifest: field("manifest")?,
            package: field("package")?,
            production: field("production")?,
            source: field("source")?,
            functions: entry["functions"]
                .as_array()
                .filter(|functions| !functions.is_empty())
                .and_then(|functions| {
                    functions
                        .iter()
                        .map(|f| f.as_str().filter(|f| !f.is_empty()).map(str::to_owned))
                        .collect()
                })
                .ok_or_else(|| format!("each [[proofs]] in {PINS} must list its functions"))?,
        };
        // Preparation reads the listed manifests one per line.
        if proof.manifest.contains(['\n', '\r']) {
            return Err(format!(
                "[[proofs]] for {} in {PINS} has the manifest {:?}, but manifest paths can't contain line breaks",
                proof.package, proof.manifest
            )
            .into());
        }
        for path in [&proof.manifest, &proof.source] {
            if !Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            {
                return Err(format!("{path} in {PINS} must be relative to the repository").into());
            }
        }
        if !proof.manifest.ends_with("/Cargo.toml") {
            return Err(format!("{} in {PINS} must name a Cargo.toml", proof.manifest).into());
        }
        // A function belongs to one source, so listing each source once keeps functions apart.
        let mut functions = BTreeSet::new();
        let duplicate = [&proof.manifest, &proof.package, &proof.source]
            .into_iter()
            .find(|name| !seen.insert((*name).clone()))
            .or_else(|| proof.functions.iter().find(|f| !functions.insert(*f)));
        if let Some(name) = duplicate {
            return Err(format!("{name} is listed more than once in {PINS}").into());
        }
        proofs.push(proof);
    }
    Ok(proofs)
}

/// Checks that the proof package builds the listed production source, and that the production
/// package's library or one of its binaries compiles that source as a module. Returns the name
/// Verus reports for each listed function and the module files that link the source to each
/// production crate that compiles it.
pub(super) fn check(root: &Path, proof: &Proof) -> Result<(Vec<Target>, Inputs)> {
    let source = fs::canonicalize(root.join(&proof.source))
        .map_err(|error| format!("cannot resolve {}: {error}", proof.source))?;
    let (name, built, features) = library(root, &proof.manifest, &proof.package)?;
    if features["default"] != json!(["verus"]) || features["verus"] != json!(["dep:vstd"]) {
        return Err(format!(
            "{} must enable verus and its vstd dependency by default",
            proof.manifest
        )
        .into());
    }
    if built != source {
        return Err(format!(
            "{} must build its library from {}",
            proof.package, proof.source
        )
        .into());
    }
    let production = package(root, "Cargo.toml", &proof.production)?;
    let mut prefixes = Vec::new();
    let mut links = Inputs::new();
    for (krate, from) in crates(&production, &proof.production)? {
        if let Some(found) = modules(root, &from, &source) {
            let (module, files) = found?;
            prefixes.push(
                module
                    .into_iter()
                    .fold(krate, |path, name| format!("{path}::{name}")),
            );
            links.extend(files);
        }
    }
    if prefixes.is_empty() {
        return Err(format!("{} is not a module of {}", proof.source, proof.production).into());
    }
    let mut targets = Vec::new();
    for function in &proof.functions {
        let inner = prefixes
            .iter()
            .find_map(|prefix| {
                function
                    .strip_prefix(prefix.as_str())
                    .and_then(|rest| rest.strip_prefix("::"))
                    .filter(|rest| !rest.is_empty())
            })
            .ok_or_else(|| {
                format!(
                    "{function} is not in {}, which {} verifies",
                    proof.source, proof.package
                )
            })?;
        targets.push(Target {
            function: function.clone(),
            reported: format!("{name}::{inner}"),
        });
    }
    Ok((targets, links))
}

/// The library target's name, its canonical source file and the package's features.
fn library(root: &Path, manifest: &str, name: &str) -> Result<(String, PathBuf, Value)> {
    let package = package(root, manifest, name)?;
    let target = package["targets"]
        .as_array()
        .and_then(|targets| {
            targets
                .iter()
                .find(|target| target["kind"] == json!(["lib"]))
        })
        .ok_or_else(|| format!("{name} must have a library"))?;
    let source = canonical(target, name)?;
    let library = target["name"].as_str().ok_or("missing library name")?;
    Ok((library.to_owned(), source, package["features"].clone()))
}

/// The crates that a production package compiles, its library and its binaries, by crate name
/// and canonical root source.
fn crates(package: &Value, name: &str) -> Result<Vec<(String, PathBuf)>> {
    let mut crates = Vec::new();
    for target in package["targets"].as_array().into_iter().flatten() {
        if target["kind"] == json!(["lib"]) || target["kind"] == json!(["bin"]) {
            let krate = target["name"].as_str().ok_or("missing target name")?;
            crates.push((krate.replace('-', "_"), canonical(target, name)?));
        }
    }
    Ok(crates)
}

/// The canonical root source file of a Cargo target.
fn canonical(target: &Value, name: &str) -> Result<PathBuf> {
    Ok(target["src_path"]
        .as_str()
        .map(fs::canonicalize)
        .transpose()
        .map_err(|error| format!("cannot resolve a target source for {name}: {error}"))?
        .ok_or_else(|| format!("{name} must have a target source"))?)
}

/// The package called `name` in the metadata of `manifest`, without its dependencies.
fn package(root: &Path, manifest: &str, name: &str) -> Result<Value> {
    let metadata: Value = serde_json::from_str(&output(
        Command::new(cargo())
            .current_dir(root)
            .args([
                "metadata",
                "--locked",
                "--offline",
                "--no-deps",
                "--format-version=1",
            ])
            .args(["--manifest-path", manifest]),
    )?)?;
    let package = metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|package| package["name"] == name))
        .ok_or_else(|| format!("{manifest} must include {name}"))?;
    Ok(package.clone())
}

/// `folder` joined with the value of a `path` attribute, or `None` when the value is absolute.
/// `..` is resolved here, because Windows doesn't resolve it in a canonical path.
fn join(folder: &Path, path: &str) -> Option<PathBuf> {
    let mut joined = folder.to_path_buf();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(name) => joined.push(name),
            Component::CurDir => {}
            Component::ParentDir if joined.pop() => {}
            _ => return None,
        }
    }
    Some(joined)
}

/// The folders that may hold the files of a declaration in `file` inside the inline modules
/// `names`, whose `path` attributes say `paths`. `folder` holds the files of the modules that
/// `file` declares outside them. `None` when a `path` can't be followed.
fn inline_folders(
    file: &Path,
    folder: PathBuf,
    names: &[String],
    paths: &[rust_modules::File],
) -> Option<Vec<PathBuf>> {
    let mut folders = vec![folder];
    for (depth, (name, named)) in names.iter().zip(paths).enumerate() {
        // The outermost `path` starts at the declaring file's folder, even when the file isn't a
        // crate root or `mod.rs`, and any other at the folder of the inline module around it.
        let starts = match file.parent() {
            Some(parent) if depth == 0 => vec![parent.to_path_buf()],
            _ => folders.clone(),
        };
        let by_name = folders.iter().map(|folder| folder.join(name));
        let by_path = |paths: &[String]| -> Option<Vec<PathBuf>> {
            starts
                .iter()
                .flat_map(|start| paths.iter().map(move |path| join(start, path)))
                .collect()
        };
        folders = match named {
            rust_modules::File::Named => by_name.collect(),
            rust_modules::File::Path(path) => by_path(std::slice::from_ref(path))?,
            rust_modules::File::Unsettled(paths) => {
                by_name.chain(by_path(paths.as_deref()?)?).collect()
            }
        };
        folders.sort();
        folders.dedup();
    }
    Some(folders)
}

/// Follows `mod name;` declarations from a crate root to `target`. Returns the module path
/// and the files on the way, or `None` when no declaration reaches it. A module that only a test
/// build compiles, or whose file a `path` attribute on its `mod name;` names, doesn't count. A
/// `path` attribute on an inline module selects the folder of the files declared inside it. A
/// declaration behind a condition that depends on more than whether the build is a test, or in an
/// inline module whose folder can't be told, fails the check, because it can't be settled which
/// file production compiles.
fn modules(root: &Path, from: &Path, target: &Path) -> Option<Result<(Vec<String>, Inputs)>> {
    follow(root, from, true, target, &mut BTreeSet::new())
}

/// [`modules`] from `file`, leaving out the files in `searched`.
fn follow(
    root: &Path,
    file: &Path,
    crate_root: bool,
    target: &Path,
    searched: &mut BTreeSet<PathBuf>,
) -> Option<Result<(Vec<String>, Inputs)>> {
    if file == target {
        return Some(Ok((Vec::new(), Inputs::new())));
    }
    if !searched.insert(file.to_path_buf()) {
        return None;
    }
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) => {
            return Some(Err(
                format!("cannot read {}: {error}", file.display()).into()
            ));
        }
    };
    let declared = match rust_modules::modules(&text) {
        Ok(declared) => declared,
        Err(error) => {
            return Some(Err(format!(
                "cannot read {} as Rust tokens: {error}",
                file.display()
            )
            .into()));
        }
    };
    let relative = slash(file.strip_prefix(root).ok()?);
    let folder = module_folder(file, crate_root);
    for module in declared {
        let (name, inline) = module.path.split_last()?;
        if module.path_attribute || module.build == Build::Test {
            continue;
        }
        let unfollowed = || {
            format!(
                "{relative}:{}: the check can't tell which folder holds mod {name}; because of \
                 the path attributes on the inline modules around it. Use one relative path in a \
                 plain string without escapes.",
                module.line
            )
        };
        let Some(folders) = inline_folders(file, folder.clone(), inline, &module.inline) else {
            return Some(Err(unfollowed().into()));
        };
        let settled = folders.len() == 1;
        let mut candidates = folders.into_iter().map(|folder| folder.join(name));
        let on_the_way =
            |inner: &PathBuf| target.starts_with(inner) || target == inner.with_extension("rs");
        let holding = candidates.clone().find(on_the_way);
        if holding.is_some() {
            if let Build::Unsettled(condition) = &module.build {
                return Some(Err(format!(
                    "{relative}:{}: mod {name}; is behind {condition}, so the check can't settle \
                     whether a production build compiles it. Use cfg(test), cfg(not(test)) \
                     or no condition on the way to the listed source.",
                    module.line
                )
                .into()));
            }
            if !settled {
                return Some(Err(unfollowed().into()));
            }
        } else if !settled || module.build != Build::Production {
            continue;
        }
        let on_the_way = holding.is_some();
        let Some(inner) = holding.or_else(|| candidates.next()) else {
            continue;
        };
        let flat = inner.with_extension("rs");
        let child = if flat.is_file() {
            flat
        } else {
            inner.join("mod.rs")
        };
        // A file in another folder can still reach the target through an inline module's `path`.
        if !on_the_way && !child.is_file() {
            continue;
        }
        match follow(root, &child, false, target, searched) {
            Some(Ok((mut path, mut links))) => {
                path.splice(0..0, module.path);
                links.insert(relative, text);
                return Some(Ok((path, links)));
            }
            Some(Err(error)) => return Some(Err(error)),
            None => {}
        }
    }
    None
}
#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn rejects_an_empty_or_ambiguous_proof_list() {
        let entry = "[[proofs]]\nmanifest = \"a/Cargo.toml\"\npackage = \"a\"\nproduction = \"b\"\n\
                     source = \"b/src/lib.rs\"\nfunctions = [\"b::f\"]\n";
        assert_eq!(parse(entry).unwrap().len(), 1);
        for bad in [
            String::new(),
            "proofs = []".to_owned(),
            format!("{entry}{entry}"),
            entry.replace("[\"b::f\"]", "[]"),
            entry.replace("[\"b::f\"]", "[\"b::f\", \"b::f\"]"),
            entry.replace("a/Cargo.toml", "../a/Cargo.toml"),
            entry.replace("a/Cargo.toml", "/a/Cargo.toml"),
            entry.replace("a/Cargo.toml", "a/Other.toml"),
            entry.replace("a/Cargo.toml", "a\\n/Cargo.toml"),
            entry.replace("a/Cargo.toml", "a\\r/Cargo.toml"),
            entry.replace("package", "name"),
            format!("{entry}extra = 1\n"),
            format!("other = 1\n{entry}"),
        ] {
            parse(&bad).unwrap_err();
        }
    }
}
