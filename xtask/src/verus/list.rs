//! The proof list in the pins file, the packages that opt in, and the production source each
//! proof package builds.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use semver::{Version, VersionReq};
use serde_json::{Value, json};

use super::{Inputs, PINS, Result, output};
use crate::cargo;
use crate::rust_modules::{self, Build, inline_folders, module_folder};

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
    let (built, skipped) = crates(root, &production, &proof.production)?;
    let mut prefixes = Vec::new();
    let mut links = Inputs::new();
    for (krate, from) in built {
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
        let mut unfollowed = None;
        for (binary, from, reason) in &skipped {
            match modules(root, from, &source) {
                Some(Ok(_)) => {
                    return Err(match reason {
                        SkipReason::Disabled(required) => format!(
                            "{} is a module of {} only through binary {binary}, whose \
                             required-features {required:?} a default build doesn't enable",
                            proof.source, proof.production
                        ),
                        SkipReason::Unresolved(error) => error.clone(),
                    }
                    .into());
                }
                Some(Err(error)) => {
                    unfollowed.get_or_insert_with(|| match reason {
                        SkipReason::Disabled(_) => format!(
                            "couldn't follow binary {binary}, which a default build skips: {error}"
                        ),
                        SkipReason::Unresolved(features) => {
                            format!("couldn't follow binary {binary}: {error}; {features}")
                        }
                    });
                }
                None => {}
            }
        }
        let missing = format!("{} is not a module of {}", proof.source, proof.production);
        return Err(match unfollowed {
            Some(reason) => format!("{missing} as far as the check can tell: it {reason}"),
            None => missing,
        }
        .into());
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

/// A production crate's name and canonical root source.
type Crate = (String, PathBuf);

/// A binary that doesn't count as production: its target name, canonical root source and why
/// the check didn't count it.
type Skipped = (String, PathBuf, SkipReason);

enum SkipReason {
    Disabled(Vec<String>),
    Unresolved(String),
}

/// The crates of a production package that a default build compiles, its library and the
/// binaries whose required features that build enables, and the binaries left out.
fn crates(root: &Path, package: &Value, name: &str) -> Result<(Vec<Crate>, Vec<Skipped>)> {
    let mut resolved = None;
    let mut built = Vec::new();
    let mut skipped = Vec::new();
    for target in package["targets"].as_array().into_iter().flatten() {
        let binary = target["kind"] == json!(["bin"]);
        if target["kind"] != json!(["lib"]) && !binary {
            continue;
        }
        let krate = target["name"].as_str().ok_or("missing target name")?;
        let source = canonical(target, name)?;
        let required: Vec<String> = target["required-features"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|feature| feature.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or("a required feature isn't a string")?;
        let mut disabled = false;
        let mut unresolved = None;
        if binary && !required.is_empty() {
            let default = match &mut resolved {
                Some(default) => default,
                empty => empty.insert(DefaultBuild::resolve(root, name)?),
            };
            for feature in &required {
                match default.enables(root, package, feature) {
                    Ok(true) => {}
                    Ok(false) => {
                        disabled = true;
                        break;
                    }
                    Err(error) => {
                        unresolved.get_or_insert_with(|| {
                            format!("binary {krate} requires {feature:?}: {error}")
                        });
                    }
                }
            }
        }
        let reason = if disabled {
            Some(SkipReason::Disabled(required))
        } else {
            unresolved.map(SkipReason::Unresolved)
        };
        if let Some(reason) = reason {
            skipped.push((krate.to_owned(), source, reason));
        } else {
            built.push((krate.replace('-', "_"), source));
        }
    }
    Ok((built, skipped))
}

/// The features that Cargo resolves for a default build of a package, without dev-dependencies.
struct DefaultBuild<'a> {
    name: &'a str,
    production_label: String,
    features: BTreeSet<String>,
    metadata: Option<Value>,
    dependencies: BTreeMap<String, DependencyFeatures>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum DependencyKind {
    Normal,
    Build,
}

type DependencyFeatures = BTreeMap<DependencyKind, BTreeSet<String>>;

impl<'a> DefaultBuild<'a> {
    /// Reads `cargo tree`, because the resolve data of `cargo metadata` also turns on the
    /// features that dev-dependencies and other workspace members ask for.
    fn resolve(root: &Path, name: &'a str) -> Result<Self> {
        let tree = cargo_tree(root, name, None)?;
        let (_, production, features) = tree_rows(&tree)
            .find(|(kind, ..)| kind.is_none())
            .ok_or("cargo tree didn't print the production package")?;
        Ok(Self {
            name,
            production_label: production.to_owned(),
            features: features.split(',').map(str::to_owned).collect(),
            metadata: None,
            dependencies: BTreeMap::new(),
        })
    }

    /// Whether the build enables an entry of `required-features`: a feature of `package`, or
    /// `dependency/feature`.
    fn enables(&mut self, root: &Path, package: &Value, required: &str) -> Result<bool> {
        let Some((dependency, feature)) = required.split_once('/') else {
            return Ok(self.features.contains(required));
        };
        let metadata = match &mut self.metadata {
            Some(metadata) => metadata,
            empty => empty.insert(resolved_metadata(root)?),
        };
        for named in named_packages(metadata, package, dependency)? {
            if named.kinds.is_empty() {
                continue;
            }
            let features = match self.dependencies.entry(named.id) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let tree = cargo_tree(root, self.name, Some(entry.key()))?;
                    entry.insert(incoming_features(&tree, &self.production_label))
                }
            };
            if named
                .kinds
                .iter()
                .any(|kind| features.get(kind).is_some_and(|set| set.contains(feature)))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn cargo_tree(root: &Path, name: &str, invert: Option<&str>) -> Result<String> {
    let mut command = Command::new(cargo());
    command.current_dir(root).args([
        "tree",
        "--locked",
        "--offline",
        "--manifest-path",
        "Cargo.toml",
        "--package",
        name,
        "--edges=normal,build",
        "--depth=1",
        "--prefix=indent",
        "--charset=ascii",
        "--format=:{p}|{f}",
    ]);
    if let Some(id) = invert {
        command.args(["--invert", id, "--no-dedupe"]);
    }
    output(&mut command)
}

/// The root rows and depth-one edges in the tree, with the edge kind on each child row.
fn tree_rows(tree: &str) -> impl Iterator<Item = (Option<DependencyKind>, &str, &str)> {
    let mut kind = DependencyKind::Normal;
    tree.lines().filter_map(move |line| {
        if line == "[build-dependencies]" {
            kind = DependencyKind::Build;
            return None;
        }
        // The ASCII branches can contain `|`, so the first separator is `:`.
        let (prefix, row) = line.split_once(':')?;
        let (package, features) = row.rsplit_once('|')?;
        let edge = if prefix.is_empty() {
            kind = DependencyKind::Normal;
            None
        } else {
            Some(kind)
        };
        Some((edge, package, features.trim_end_matches(" (*)")))
    })
}

/// Features of the exact package selected by inversion, grouped by its direct role in production.
fn incoming_features(tree: &str, production_label: &str) -> DependencyFeatures {
    let mut features = DependencyFeatures::new();
    let mut root_features = "";
    for (kind, package, active) in tree_rows(tree) {
        match kind {
            None => root_features = active,
            Some(kind) if package == production_label => {
                features
                    .entry(kind)
                    .or_default()
                    .extend(root_features.split(',').map(str::to_owned));
            }
            Some(_) => {}
        }
    }
    features
}

/// A resolved package ID from Cargo metadata and the roles its declaration can claim.
struct Resolved {
    id: String,
    kinds: BTreeSet<DependencyKind>,
}

fn resolved_metadata(root: &Path) -> Result<Value> {
    let metadata = output(Command::new(cargo()).current_dir(root).args([
        "metadata",
        "--locked",
        "--offline",
        "--format-version=1",
        "--manifest-path",
        "Cargo.toml",
    ]))?;
    Ok(serde_json::from_str(&metadata)?)
}

/// The resolved packages and kinds for the normal and build declarations called `dependency`
/// in `package`. A renamed dependency uses its alias. An inactive optional dependency can still
/// appear in metadata, so the tree checks whether the default build uses it.
fn named_packages(metadata: &Value, package: &Value, dependency: &str) -> Result<Vec<Resolved>> {
    let node = entries(&metadata["resolve"]["nodes"])
        .find(|node| node["id"] == package["id"])
        .ok_or("cargo metadata didn't resolve the production package")?;
    let declared: Vec<&Value> = entries(&package["dependencies"])
        .filter(|entry| entry["kind"] != "dev")
        .collect();
    let mut named = Vec::new();
    for linked in entries(&node["deps"]) {
        let Some(found) = entries(&metadata["packages"]).find(|found| found["id"] == linked["pkg"])
        else {
            continue;
        };
        let claimed = claimants(&declared, linked, found)?;
        let declarations: BTreeSet<&str> =
            claimed.iter().copied().filter_map(declared_name).collect();
        let mut own = claimed
            .iter()
            .copied()
            .filter(|entry| declared_name(entry) == Some(dependency))
            .peekable();
        if own.peek().is_none() {
            continue;
        }
        let unconditional = |entry: &Value| entry["optional"] == false && entry["target"].is_null();
        if declarations.len() > 1 && !own.clone().any(unconditional) {
            let quoted: Vec<_> = declarations.into_iter().collect();
            return Err(format!(
                "the declarations `{}` share one resolved dependency, so the check can't tell \
                 which one a default build enables",
                quoted.join("` and `")
            )
            .into());
        }
        // An unconditional declaration in one kind can't settle competing names in another.
        let kinds = own
            .filter(|entry| {
                unconditional(entry)
                    || !claimed.iter().any(|other| {
                        other["kind"] == entry["kind"] && declared_name(other) != Some(dependency)
                    })
            })
            .map(|entry| {
                if entry["kind"] == "build" {
                    DependencyKind::Build
                } else {
                    DependencyKind::Normal
                }
            })
            .collect();
        let id = linked["pkg"]
            .as_str()
            .ok_or("missing dependency package ID")?;
        named.push(Resolved {
            id: id.to_owned(),
            kinds,
        });
    }
    Ok(named)
}

/// The declarations among `declared` that resolved to `linked`, a dependency in the resolve data,
/// whose package is `found`. The resolve data's name alone can't tell: it is a renamed
/// dependency's alias and any other dependency's library name, which can be the same as another
/// declaration's alias. A declaration matches loosely when the extern name, the kind and target
/// and the package name agree and the version satisfies its requirement, and strictly when the
/// directory or source agrees too. When any declaration matches strictly, only the strict ones
/// claim the dependency. Otherwise every loose one does, because a `[patch]` or `[replace]`
/// replaced the source, and Cargo requires the replacement to satisfy the requirement. A patch
/// doesn't apply to a path declaration, which claims only strictly.
///
/// Declarations by more than one name can claim one dependency, strictly or loosely. Cargo
/// accepts them all enabled together, and the resolve data doesn't say which of them are. An
/// unconditional, non-optional declaration is always one of them. A target-specific declaration
/// can be inactive even if it isn't optional. One name declared for two kinds or targets is one
/// dependency to `required-features`.
fn claimants<'a>(declared: &[&'a Value], linked: &Value, found: &Value) -> Result<Vec<&'a Value>> {
    let version = Version::parse(found["version"].as_str().ok_or("missing package version")?)?;
    let mut loose = Vec::new();
    for &entry in declared {
        let required = entry["req"].as_str().ok_or("missing version requirement")?;
        // `*` is also what a dependency without a version has, and that one takes a pre-release.
        if matches_names(entry, linked, found)
            && (required == "*" || VersionReq::parse(required)?.matches(&version))
        {
            loose.push(entry);
        }
    }
    let strict: Vec<_> = loose
        .iter()
        .copied()
        .filter(|entry| matches_source(entry, found))
        .collect();
    if strict.is_empty() {
        loose.retain(|entry| entry["path"].is_null());
        Ok(loose)
    } else {
        Ok(strict)
    }
}

/// The name that `required-features` gives the dependency `entry`: its alias when renamed.
fn declared_name(entry: &Value) -> Option<&str> {
    entry["rename"].as_str().or_else(|| entry["name"].as_str())
}

/// Whether the declaration `entry` agrees with a resolved dependency on the extern name, the
/// kind and target, and the package name.
fn matches_names(entry: &Value, linked: &Value, found: &Value) -> bool {
    let extern_name = entry["rename"].as_str().or_else(|| {
        entries(&found["targets"])
            .find(|target| {
                entries(&target["kind"]).any(|kind| {
                    ["lib", "rlib", "dylib", "proc-macro"]
                        .iter()
                        .any(|library| kind == library)
                })
            })
            .and_then(|target| target["name"].as_str())
    });
    extern_name.map(|name| name.replace('-', "_")).as_deref() == linked["name"].as_str()
        && entries(&linked["dep_kinds"])
            .any(|used| used["kind"] == entry["kind"] && used["target"] == entry["target"])
        && found["name"] == entry["name"]
}

/// Whether the package `found` comes from where the declaration `entry` says.
fn matches_source(entry: &Value, found: &Value) -> bool {
    if let Some(path) = entry["path"].as_str() {
        let manifest = found["manifest_path"].as_str().map(Path::new);
        manifest.and_then(Path::parent) == Some(Path::new(path))
    } else {
        // The source of a resolved git package ends with `#` and its commit.
        let source = found["source"].as_str();
        source.and_then(|source| source.split('#').next()) == entry["source"].as_str()
    }
}

/// The items of a JSON list, or none when `value` isn't one.
fn entries(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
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
        let name = module.path.last()?;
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
        let Some(folders) = inline_folders(file, vec![folder.clone()], &module, join) else {
            return Some(Err(unfollowed().into()));
        };
        // Why the check can't settle which file production compiles here, if it can't.
        let unsettled = match &module.build {
            Build::Unsettled(condition) => Some(format!(
                "{relative}:{}: mod {name}; is behind {condition}, so the check can't settle \
                 whether a production build compiles it. Use cfg(test), cfg(not(test)) \
                 or no condition on the way to the listed source.",
                module.line
            )),
            _ if folders.len() > 1 => Some(unfollowed()),
            _ => None,
        };
        let mut candidates: Vec<PathBuf> = folders
            .into_iter()
            .map(|folder| folder.join(name))
            .collect();
        let holding = candidates
            .iter()
            .find(|inner| target.starts_with(inner) || target == inner.with_extension("rs"))
            .cloned();
        let on_the_way = holding.is_some();
        if let Some(inner) = holding {
            if let Some(reason) = unsettled {
                return Some(Err(reason.into()));
            }
            candidates = vec![inner];
        }
        // A file in another folder can still reach the target through an inline module's `path`.
        for inner in candidates {
            let flat = inner.with_extension("rs");
            let child = if flat.is_file() {
                flat
            } else {
                inner.join("mod.rs")
            };
            if !on_the_way && !child.is_file() {
                continue;
            }
            match follow(root, &child, false, target, searched) {
                Some(Ok((mut path, mut links))) => {
                    if let Some(reason) = unsettled {
                        return Some(Err(reason.into()));
                    }
                    path.splice(0..0, module.path);
                    links.insert(relative, text);
                    return Some(Ok((path, links)));
                }
                Some(Err(error)) => return Some(Err(error)),
                None => {}
            }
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
