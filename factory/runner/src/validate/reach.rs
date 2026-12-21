//! Reads the schema files that a hold reaches and evaluates values against them. Every file
//! read is inside the folder that holds the workflow's folder, the scope, so a workflow in
//! `factory/workflows` reads schemas anywhere under `factory`. A JSON Schema evaluator, boon,
//! sees each file at a URL under a fixed base that names no real location, and loads only
//! through the same confinement.
use boon::{Compiler, Draft, SchemaIndex, Schemas, UrlLoader};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde_json::{Value, value::RawValue};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    error::Error,
    fs,
    path::{Component, Path, PathBuf},
    rc::Rc,
};

/// The URL under which the evaluator sees the scope. It names no real location.
const BASE: &str = "file:///scope/";

/// The characters a URL path segment keeps as they are.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_');

/// The characters a URL fragment keeps as they are: a JSON pointer's `/` and the segment ones.
const FRAGMENT: &AsciiSet = &SEGMENT.remove(b'/');

/// A schema node: the path of its file relative to the scope, with `/` between names, and the
/// JSON pointer to it in that file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Spot {
    pub(super) doc: String,
    pub(super) pointer: String,
}

impl Spot {
    /// The node at `tokens` below this one, each a property name or an index.
    pub(super) fn child(&self, tokens: &[&str]) -> Self {
        let mut pointer = self.pointer.clone();
        for name in tokens {
            pointer.push('/');
            pointer.push_str(&super::token(name));
        }
        Self {
            doc: self.doc.clone(),
            pointer,
        }
    }
}

/// Why a schema reference isn't followed: its file part isn't a plain relative path, it leads
/// outside the scope, or the file or the node it names isn't there.
pub(super) enum Refused {
    NotPlain,
    Outside,
    Missing,
}

/// The schema files a validation reads, with the evaluator that tests values against them.
pub(super) struct Reach {
    root: Option<PathBuf>,
    folder: String,
    docs: RefCell<BTreeMap<String, Option<Rc<Value>>>>,
    literals: RefCell<BTreeMap<String, Rc<BTreeMap<String, String>>>>,
    shown: RefCell<BTreeMap<String, String>>,
    plain: RefCell<BTreeMap<String, bool>>,
    evaluator: RefCell<Evaluator>,
}

/// boon, with each schema node it has compiled, or `None` for one it can't compile.
struct Evaluator {
    compiler: Compiler,
    schemas: Schemas,
    compiled: BTreeMap<Spot, Option<SchemaIndex>>,
}

/// Loads a file for the evaluator, by the same confinement as the schema files a hold reads.
struct Confined(Option<PathBuf>);

impl UrlLoader for Confined {
    fn load(&self, url: &str) -> Result<Value, Box<dyn Error>> {
        let path = url.strip_prefix(BASE).ok_or("a schema outside the scope")?;
        let path = percent_decode_str(path).decode_utf8()?;
        read(self.0.as_deref(), &path).ok_or_else(|| "a schema the scope doesn't hold".into())
    }
}

/// The JSON in the file at `path`, relative to the scope `root`, when the file, its links
/// resolved, is inside the scope.
fn read(root: Option<&Path>, path: &str) -> Option<Value> {
    serde_json::from_str(&contents(root, path)?).ok()
}

/// The text of the file at `path`, relative to the scope `root`, when the file, its links
/// resolved, is inside the scope.
fn contents(root: Option<&Path>, path: &str) -> Option<String> {
    let root = root?;
    let file = joined(root, path).canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    fs::read_to_string(file).ok()
}

/// Each number in the JSON `text`, as the text writes it, by its JSON pointer. A name that an
/// object repeats keeps its last value, as when the text is read as a value.
fn literals(text: &str) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    if let Ok(raw) = serde_json::from_str::<&RawValue>(text) {
        collect(raw, String::new(), &mut found);
    }
    found
}

/// Adds each number in `raw`, at `pointer`, to `found`.
fn collect(raw: &RawValue, pointer: String, found: &mut BTreeMap<String, String>) {
    let text = raw.get();
    match text.bytes().next() {
        Some(b'{') => {
            let all = serde_json::from_str::<BTreeMap<String, &RawValue>>(text);
            for (name, value) in all.into_iter().flatten() {
                collect(value, format!("{pointer}/{}", super::token(&name)), found);
            }
        }
        Some(b'[') => {
            let all = serde_json::from_str::<Vec<&RawValue>>(text);
            for (index, value) in all.into_iter().flatten().enumerate() {
                collect(value, format!("{pointer}/{index}"), found);
            }
        }
        Some(b'-' | b'0'..=b'9') => {
            found.insert(pointer, text.to_owned());
        }
        _ => {}
    }
}

/// `path`, `/`-separated names, below `root`, one name at a time so that no platform reads a
/// `/` as part of a name.
fn joined(root: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(root.to_path_buf(), |path, name| path.join(name))
}

/// Whether a reference's file part is a plain relative path: `/`-separated names made of
/// letters, digits, `.`, `_`, and `-`.
fn plain_path(file: &str) -> bool {
    file.split('/').all(|name| {
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

impl Reach {
    /// The schema files of a workflow in `dir`, whose scope is the folder that holds `dir`.
    pub(super) fn new(dir: &Path) -> Self {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        let dir = dir.canonicalize().ok();
        let root = dir
            .as_deref()
            .map(|dir| dir.parent().unwrap_or(dir).to_path_buf());
        let folder = dir
            .as_deref()
            .and_then(|dir| dir.parent().and(dir.file_name()))
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut compiler = Compiler::new();
        compiler.enable_format_assertions();
        compiler.set_default_draft(Draft::V2020_12);
        compiler.use_loader(Box::new(Confined(root.clone())));
        Self {
            root,
            folder,
            docs: RefCell::default(),
            literals: RefCell::default(),
            shown: RefCell::default(),
            plain: RefCell::default(),
            evaluator: RefCell::new(Evaluator {
                compiler,
                schemas: Schemas::new(),
                compiled: BTreeMap::new(),
            }),
        }
    }

    /// Takes `schema`, read from the output schema at `location` in the workflow's folder, as
    /// that file's content, and returns its root node. A finding names the file by `location`.
    pub(super) fn adopt(&self, location: &str, schema: &Value) -> Spot {
        let mut names: Vec<String> = Vec::new();
        if !self.folder.is_empty() {
            names.push(self.folder.clone());
        }
        for part in Path::new(location).components() {
            if let Component::Normal(name) = part {
                names.push(name.to_string_lossy().into_owned());
            }
        }
        let doc = names.join("/");
        self.docs
            .borrow_mut()
            .insert(doc.clone(), Some(Rc::new(schema.clone())));
        self.shown
            .borrow_mut()
            .insert(doc.clone(), location.to_owned());
        Spot {
            doc,
            pointer: String::new(),
        }
    }

    /// A file of the scope as a finding names it: relative to the workflow's folder.
    pub(super) fn shown(&self, doc: &str) -> String {
        if let Some(name) = self.shown.borrow().get(doc) {
            return name.clone();
        }
        if self.folder.is_empty() {
            return doc.to_owned();
        }
        match doc.strip_prefix(&format!("{}/", self.folder)) {
            Some(inside) => inside.to_owned(),
            None => format!("../{doc}"),
        }
    }

    /// Where `spot` is, as a finding names it: `FILE#POINTER`.
    pub(super) fn at(&self, spot: &Spot) -> String {
        format!("{}#{}", self.shown(&spot.doc), spot.pointer)
    }

    /// The content of the scope's file `doc`, read once.
    fn doc(&self, doc: &str) -> Option<Rc<Value>> {
        if let Some(found) = self.docs.borrow().get(doc) {
            return found.clone();
        }
        let found = read(self.root.as_deref(), doc).map(Rc::new);
        self.docs.borrow_mut().insert(doc.to_owned(), found.clone());
        found
    }

    /// The schema node at `spot`.
    pub(super) fn value(&self, spot: &Spot) -> Option<Value> {
        self.doc(&spot.doc)?.pointer(&spot.pointer).cloned()
    }

    /// The number at `spot` as its file writes it, every digit kept, where the node's value may
    /// hold it rounded to a double. The file is read again, once, through the same confinement.
    pub(super) fn literal(&self, spot: &Spot) -> Option<String> {
        let known = self.literals.borrow().get(&spot.doc).cloned();
        let all = known.unwrap_or_else(|| {
            let text = contents(self.root.as_deref(), &spot.doc);
            let all = Rc::new(text.as_deref().map_or_else(BTreeMap::new, literals));
            self.literals
                .borrow_mut()
                .insert(spot.doc.clone(), Rc::clone(&all));
            all
        });
        all.get(&spot.pointer).cloned()
    }

    /// Whether the file `doc` follows JSON Schema 2020-12, the draft this check reads, and gives
    /// no node an `$id`, which would change where its references lead.
    pub(super) fn plain(&self, doc: &str) -> bool {
        if let Some(&plain) = self.plain.borrow().get(doc) {
            return plain;
        }
        let plain = self.doc(doc).is_some_and(|root| {
            let draft = root.get("$schema");
            draft.is_none_or(|draft| draft == "https://json-schema.org/draft/2020-12/schema")
                && !identified(&root)
        });
        self.plain.borrow_mut().insert(doc.to_owned(), plain);
        plain
    }

    /// Where the `$ref` `reference` at `from` leads, or `Ok(None)` for one whose fragment isn't
    /// a JSON pointer, such as an anchor, which this check doesn't follow. A file part is a
    /// plain relative path, read from the file's own folder, that stays inside the scope.
    pub(super) fn resolve(&self, from: &Spot, reference: &str) -> Result<Option<Spot>, Refused> {
        let (file, fragment) = reference.split_once('#').unwrap_or((reference, ""));
        let Ok(pointer) = percent_decode_str(fragment).decode_utf8() else {
            return Ok(None);
        };
        if !(pointer.is_empty() || pointer.starts_with('/')) {
            return Ok(None);
        }
        let doc = if file.is_empty() {
            from.doc.clone()
        } else {
            if !plain_path(file) {
                return Err(Refused::NotPlain);
            }
            let mut names: Vec<&str> = from.doc.split('/').collect();
            names.pop();
            for name in file.split('/') {
                match name {
                    "." => {}
                    ".." => {
                        names.pop().ok_or(Refused::Outside)?;
                    }
                    name => names.push(name),
                }
            }
            names.join("/")
        };
        let root = self.root.as_deref().ok_or(Refused::Missing)?;
        let canonical = joined(root, &doc).canonicalize();
        if canonical.as_ref().is_ok_and(|file| !file.starts_with(root)) {
            return Err(Refused::Outside);
        }
        let spot = Spot {
            doc,
            pointer: pointer.into_owned(),
        };
        self.value(&spot).ok_or(Refused::Missing)?;
        Ok(Some(spot))
    }

    /// Whether the schema at `spot` allows `value`, as boon decides, or `None` when boon can't
    /// compile it.
    pub(super) fn verify(&self, spot: &Spot, value: &Value) -> Option<bool> {
        let mut evaluator = self.evaluator.borrow_mut();
        let Evaluator {
            compiler,
            schemas,
            compiled,
        } = &mut *evaluator;
        let index = *compiled.entry(spot.clone()).or_insert_with(|| {
            let doc = spot
                .doc
                .split('/')
                .map(|name| utf8_percent_encode(name, SEGMENT));
            let doc: Vec<String> = doc.map(|name| name.to_string()).collect();
            let fragment = utf8_percent_encode(&spot.pointer, FRAGMENT);
            let location = format!("{BASE}{}#{fragment}", doc.join("/"));
            compiler.compile(&location, schemas).ok()
        });
        Some(schemas.validate(value, index?).is_ok())
    }
}

/// Whether a schema has an `$id` key anywhere, even in a value that isn't a schema, so that no
/// node whose references it changes is missed.
fn identified(node: &Value) -> bool {
    match node {
        Value::Array(list) => list.iter().any(identified),
        Value::Object(object) => object
            .iter()
            .any(|(key, value)| key == "$id" || identified(value)),
        _ => false,
    }
}
