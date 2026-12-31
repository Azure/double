//! Resolves the constant that an expression in a crate's source names, as Rust does: through the
//! blocks around the expression, its module's constants and `use` imports, and the modules that a
//! path goes through.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use proc_macro2::{Delimiter, LineColumn, TokenStream, TokenTree};

use super::cloud_names::{self, Declarations};
use crate::coverage::sources::method_name;
use crate::flags::literal_name;
use crate::rust_modules::{Build, is_punct};

/// A production source file: its path, its tokens and the lines of its test code.
pub(super) type Source = (String, TokenStream, Vec<RangeInclusive<usize>>);

/// A module of a crate: the root file of its target, and its path from there.
type ModuleId = (String, Vec<String>);

/// A type: the scope that declares it and its name.
type TypeId = (usize, String);

/// The names that a lookup has already followed in each scope, which ends `use` cycles.
type Seen = BTreeSet<(usize, Namespace, String)>;

/// What a lookup takes a name to be, since a module or type and a constant may share a name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Namespace {
    Constant,
    Module,
    Type,
}

enum Value {
    /// A string, or the name of the `Method` that the constant is.
    Text(String),
    /// The path of another constant, which is empty for a value that names none.
    Path(Vec<String>),
}

/// The constant that a scope holds or imports under a name, with its value when it can be told.
struct Named(Option<String>);

/// A module's body, or a block or an item's body inside it.
#[derive(Default)]
struct Scope {
    module: ModuleId,
    /// The scope around this one in the same module.
    parent: Option<usize>,
    /// The path, as the item's header writes it, of the type whose associated constants this scope
    /// holds. Only a path names those constants.
    owner: Option<Vec<String>>,
    /// Whether this scope is a trait's `impl` for that type.
    trait_impl: bool,
    /// The types that this scope declares.
    types: BTreeSet<String>,
    constants: BTreeMap<String, Value>,
    imports: BTreeMap<String, Vec<String>>,
    globs: Vec<Vec<String>>,
}

/// The constants of one crate.
#[derive(Default)]
pub(super) struct Constants {
    scopes: Vec<Scope>,
    /// Each module's own scope.
    modules: BTreeMap<ModuleId, usize>,
    /// For each file, the ranges of its module and blocks with their scopes.
    files: BTreeMap<String, Vec<(LineColumn, LineColumn, usize)>>,
}

impl Constants {
    /// Reads the constants of `sources`, each in the modules that the declarations in `declared`
    /// put it in. A file under `src` that no declaration reaches takes the module its path names.
    pub(super) fn read(sources: &[Source], declared: &Declarations<'_>, src: &str) -> Self {
        let by_path: BTreeMap<&str, &Source> = sources
            .iter()
            .map(|source| (source.0.as_str(), source))
            .collect();
        let path_loaded = cloud_names::path_loaded(declared);
        let mut queue: Vec<(&str, ModuleId)> = declared
            .roots
            .iter()
            .filter(|root| by_path.contains_key(root.as_str()))
            .map(|root| (root.as_str(), (root.clone(), Vec::new())))
            .collect();
        let mut placed = BTreeSet::new();
        let mut constants = Self::default();
        while let Some((file, module)) = queue.pop() {
            if !placed.insert((file, module.0.clone())) {
                continue;
            }
            for (_, declaration) in declared
                .modules
                .iter()
                .filter(|(from, declaration)| *from == file && declaration.build != Build::Test)
            {
                let loads = cloud_names::loads(
                    file,
                    declaration,
                    declared.roots.contains(file),
                    path_loaded.contains(file),
                );
                for child in loads.iter().flat_map(|loads| &loads.files) {
                    if let Some((&child, _)) = by_path.get_key_value(child.as_str()) {
                        let path = [module.1.as_slice(), &declaration.path].concat();
                        queue.push((child, (module.0.clone(), path)));
                    }
                }
            }
            constants.add_file(by_path[file], module);
        }
        for source in sources {
            if let Some(rest) = source.0.strip_prefix(src)
                && !placed.iter().any(|(file, _)| *file == source.0)
            {
                let mut path: Vec<String> = rest
                    .trim_end_matches(".rs")
                    .split('/')
                    .map(str::to_owned)
                    .collect();
                if path
                    .last()
                    .is_some_and(|name| matches!(name.as_str(), "lib" | "main" | "mod"))
                {
                    path.pop();
                }
                constants.add_file(source, (format!("{src}lib.rs"), path));
            }
        }
        constants
    }

    /// The value of the constant that `value`, an expression in `file`, names.
    pub(super) fn named(&self, file: &str, value: &[TokenTree]) -> Option<String> {
        let path = segments(value)?;
        let at = value.first()?.span().start();
        let (.., scope) = self
            .files
            .get(file)?
            .iter()
            .filter(|(start, end, _)| *start <= at && at < *end)
            .max_by_key(|(start, ..)| *start)?;
        self.resolve(*scope, &path, &mut Seen::new())
    }

    fn add_file(&mut self, (file, tokens, test_lines): &Source, module: ModuleId) {
        let scope = self.module_scope(module);
        let start = LineColumn { line: 0, column: 0 };
        let end = LineColumn {
            line: usize::MAX,
            column: 0,
        };
        let mut blocks = vec![(start, end, scope)];
        self.add(tokens.clone(), scope, test_lines, &mut blocks);
        self.files.entry(file.clone()).or_insert(blocks);
    }

    /// The scope of `module`, which this adds with the modules around it when they're new.
    fn module_scope(&mut self, (root, path): ModuleId) -> usize {
        for depth in 0..=path.len() {
            let module = (root.clone(), path[..depth].to_vec());
            let next = self.scopes.len();
            if *self.modules.entry(module.clone()).or_insert(next) == next {
                self.scopes.push(Scope {
                    module,
                    ..Scope::default()
                });
            }
        }
        self.modules[&(root, path)]
    }

    fn open(&mut self, scope: Scope) -> usize {
        self.scopes.push(scope);
        self.scopes.len() - 1
    }

    /// Adds the constants, types, `use` imports and scopes in `tokens`, the body of `scope`.
    fn add(
        &mut self,
        tokens: TokenStream,
        scope: usize,
        test_lines: &[RangeInclusive<usize>],
        blocks: &mut Vec<(LineColumn, LineColumn, usize)>,
    ) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut start = 0;
        for (index, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Ident(word) if word == "const" || word == "use" => {
                    let item: Vec<TokenTree> = tokens[index + 1..]
                        .iter()
                        .take_while(|token| !is_punct(token, ';'))
                        .cloned()
                        .collect();
                    let Some(end) = tokens.get(index + 1 + item.len()) else {
                        continue;
                    };
                    let line = end.span().start().line;
                    if test_lines.iter().any(|lines| lines.contains(&line)) {
                        continue;
                    }
                    if word == "use" {
                        self.import(scope, Vec::new(), &item);
                    } else {
                        self.constant(scope, &item);
                    }
                }
                TokenTree::Ident(word)
                    if ["struct", "enum", "union", "trait", "type"]
                        .iter()
                        .any(|keyword| word == keyword) =>
                {
                    let line = word.span().start().line;
                    if let Some(TokenTree::Ident(name)) = tokens.get(index + 1)
                        && !test_lines.iter().any(|lines| lines.contains(&line))
                    {
                        self.scopes[scope].types.insert(name.to_string());
                    }
                }
                TokenTree::Punct(semicolon) if semicolon.as_char() == ';' => start = index + 1,
                TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                    let child = self.body(&tokens[start..index], scope);
                    blocks.push((group.span().start(), group.span().end(), child));
                    self.add(group.stream(), child, test_lines, blocks);
                    start = index + 1;
                }
                TokenTree::Group(group) => self.add(group.stream(), scope, test_lines, blocks),
                _ => {}
            }
        }
    }

    /// Adds the constant whose tokens after `const` are `item`.
    fn constant(&mut self, scope: usize, item: &[TokenTree]) {
        if let [TokenTree::Ident(name), colon, ..] = item
            && is_punct(colon, ':')
            && let Some(equals) = item.iter().rposition(|token| is_punct(token, '='))
        {
            let value = &item[equals + 1..];
            let value = literal_name(value.iter().cloned().collect())
                .or_else(|| method_name(value))
                .map_or_else(
                    || Value::Path(segments(value).unwrap_or_default()),
                    Value::Text,
                );
            self.scopes[scope].constants.insert(name.to_string(), value);
        }
    }

    /// Adds the names that `tree`, the rest of a `use` tree after `path`, imports into `scope`.
    fn import(&mut self, scope: usize, mut path: Vec<String>, tree: &[TokenTree]) {
        let mut tokens = tree.iter();
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Ident(word) if word == "as" => {
                    if let Some(TokenTree::Ident(name)) = tokens.next() {
                        self.scopes[scope].imports.insert(name.to_string(), path);
                    }
                    return;
                }
                // `a::{self}` imports `a`.
                TokenTree::Ident(word) if word == "self" && !path.is_empty() => {}
                TokenTree::Ident(segment) => path.push(segment.to_string()),
                TokenTree::Punct(star) if star.as_char() == '*' => {
                    self.scopes[scope].globs.push(path);
                    return;
                }
                TokenTree::Group(group) => {
                    let branches: Vec<TokenTree> = group.stream().into_iter().collect();
                    for branch in branches.split(|token| is_punct(token, ',')) {
                        if !branch.is_empty() {
                            self.import(scope, path.clone(), branch);
                        }
                    }
                    return;
                }
                _ => {}
            }
        }
        if let Some(name) = path.last() {
            self.scopes[scope].imports.insert(name.clone(), path);
        }
    }

    /// The new scope of the brace group after `header`, the start of its item, in `scope`.
    fn body(&mut self, header: &[TokenTree], scope: usize) -> usize {
        let module = self.scopes[scope].module.clone();
        let keyword = |name: &str| {
            header
                .iter()
                .position(|token| matches!(token, TokenTree::Ident(word) if word == name))
        };
        let mut owner = None;
        let mut trait_impl = false;
        if keyword("fn").is_none() {
            if let Some(at) = keyword("mod")
                && let Some(TokenTree::Ident(name)) = header.get(at + 1)
            {
                let (root, mut path) = module;
                path.push(name.to_string());
                return self.module_scope((root, path));
            }
            if let Some(at) = keyword("impl") {
                (owner, trait_impl) = implemented(&header[at + 1..]);
            } else if let Some(at) = keyword("trait").or_else(|| keyword("enum"))
                && let Some(TokenTree::Ident(name)) = header.get(at + 1)
            {
                owner = Some(vec![name.to_string()]);
            }
        }
        self.open(Scope {
            module,
            parent: Some(scope),
            owner,
            trait_impl,
            ..Scope::default()
        })
    }

    /// `scope` and the scopes around it in its module, innermost first.
    fn chain(&self, scope: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(scope), |&scope| self.scopes[scope].parent)
    }

    /// The value of the constant that `path` names from `scope`.
    fn resolve(&self, scope: usize, path: &[String], seen: &mut Seen) -> Option<String> {
        let (name, prefix) = path.split_last()?;
        if prefix.is_empty() {
            return self
                .chain(scope)
                .filter(|&scope| self.scopes[scope].owner.is_none())
                .find_map(|scope| self.item(scope, name, seen))?
                .0;
        }
        match self.module(scope, prefix, seen) {
            Some(module) => self.item(module, name, seen)?.0,
            None => self.associated(scope, prefix, name, seen),
        }
    }

    /// The constant `name` in `scope`, or `None` when `scope` doesn't have that name.
    fn item(&self, scope: usize, name: &str, seen: &mut Seen) -> Option<Named> {
        if !seen.insert((scope, Namespace::Constant, name.to_owned())) {
            return None;
        }
        let items = &self.scopes[scope];
        if let Some(value) = items.constants.get(name) {
            return Some(Named(self.value(scope, value, seen)));
        }
        if let Some(path) = items.imports.get(name) {
            return Some(Named(self.resolve(scope, path, seen)));
        }
        items.globs.iter().find_map(|glob| {
            let module = self.module(scope, glob, seen)?;
            self.item(module, name, seen)
        })
    }

    fn value(&self, scope: usize, value: &Value, seen: &mut Seen) -> Option<String> {
        match value {
            Value::Text(text) => Some(text.clone()),
            Value::Path(path) => self.resolve(scope, path, seen),
        }
    }

    /// The scope of the module that `path` names from `scope`.
    fn module(&self, scope: usize, path: &[String], seen: &mut Seen) -> Option<usize> {
        path.iter().try_fold(scope, |scope, segment| {
            let (root, mut module) = self.scopes[scope].module.clone();
            match segment.as_str() {
                "crate" => module.clear(),
                "self" => {}
                "super" => {
                    module.pop()?;
                }
                name => return self.child(scope, name, seen),
            }
            self.modules.get(&(root, module)).copied()
        })
    }

    /// The scope of the module that `name` names in `scope`: a child module, or one that `use`
    /// brings into it.
    fn child(&self, scope: usize, name: &str, seen: &mut Seen) -> Option<usize> {
        let (root, mut path) = self.scopes[scope].module.clone();
        path.push(name.to_owned());
        if let Some(&module) = self.modules.get(&(root, path)) {
            return Some(module);
        }
        self.chain(scope).find_map(|scope| {
            if !seen.insert((scope, Namespace::Module, name.to_owned())) {
                return None;
            }
            let items = &self.scopes[scope];
            match items.imports.get(name) {
                Some(import) => self.module(scope, import, seen),
                None => items.globs.iter().find_map(|glob| {
                    let module = self.module(scope, glob, seen)?;
                    self.child(module, name, seen)
                }),
            }
        })
    }

    /// The associated constant `name` of the type that `path` names from `scope`, from whichever
    /// module holds the `impl` that declares it.
    fn associated(
        &self,
        scope: usize,
        path: &[String],
        name: &str,
        seen: &mut Seen,
    ) -> Option<String> {
        let owner = self.named_type(scope, path, &mut Seen::new())?;
        // As in Rust, an inherent constant wins over a trait's, whichever comes first.
        let found = (0..self.scopes.len())
            .filter(|&index| {
                let block = &self.scopes[index];
                block.constants.contains_key(name)
                    && block
                        .owner
                        .as_ref()
                        .zip(block.parent)
                        .is_some_and(|(header, parent)| {
                            self.named_type(parent, header, &mut Seen::new()).as_ref()
                                == Some(&owner)
                        })
            })
            .min_by_key(|&index| self.scopes[index].trait_impl)?;
        self.value(found, &self.scopes[found].constants[name], seen)
    }

    /// The type that `path` names from `scope`: `Self`, a type in a module, or one that `use`
    /// imports. A name whose declaration isn't found is taken to be a type of the module it's
    /// looked up in.
    fn named_type(&self, scope: usize, path: &[String], seen: &mut Seen) -> Option<TypeId> {
        if path == ["Self"] {
            let (header, parent) = self.chain(scope).find_map(|scope| {
                let block = &self.scopes[scope];
                block.owner.as_ref().zip(block.parent)
            })?;
            return self.named_type(parent, header, seen);
        }
        let (name, prefix) = path.split_last()?;
        let (found, module) = if prefix.is_empty() {
            let found = self
                .chain(scope)
                .filter(|&scope| self.scopes[scope].owner.is_none())
                .find_map(|scope| self.declared_type(scope, name, seen));
            (found, self.modules[&self.scopes[scope].module])
        } else {
            let module = self.module(scope, prefix, seen)?;
            (self.declared_type(module, name, seen), module)
        };
        Some(found.unwrap_or_else(|| (module, name.clone())))
    }

    /// The type that `scope` declares or imports as `name`.
    fn declared_type(&self, scope: usize, name: &str, seen: &mut Seen) -> Option<TypeId> {
        if !seen.insert((scope, Namespace::Type, name.to_owned())) {
            return None;
        }
        let items = &self.scopes[scope];
        if items.types.contains(name) {
            return Some((scope, name.to_owned()));
        }
        if let Some(path) = items.imports.get(name) {
            return self.named_type(scope, path, seen);
        }
        items.globs.iter().find_map(|glob| {
            let module = self.module(scope, glob, seen)?;
            self.declared_type(module, name, seen)
        })
    }
}

/// The path of the type that `header`, the tokens after `impl`, implements for: the last path
/// outside angle brackets and before `where`. With it, whether the `impl` is a trait's.
fn implemented(header: &[TokenTree]) -> (Option<Vec<String>>, bool) {
    let (mut depth, mut colons, mut path) = (0_usize, 0, Vec::new());
    let mut trait_impl = false;
    for token in header {
        match token {
            _ if is_punct(token, '<') => depth += 1,
            _ if is_punct(token, '>') => depth = depth.saturating_sub(1),
            TokenTree::Ident(word) if depth == 0 && word == "where" => break,
            TokenTree::Ident(word) if depth == 0 => {
                trait_impl |= word == "for";
                // A name that doesn't follow `::` starts another path.
                if colons < 2 {
                    path.clear();
                }
                path.push(word.to_string());
                colons = 0;
            }
            _ if depth == 0 && is_punct(token, ':') => colons += 1,
            _ if depth == 0 => colons = 0,
            _ => {}
        }
    }
    ((!path.is_empty()).then_some(path), trait_impl)
}

/// The names of `value` when it is a path, such as `crate::paths::PATH`.
fn segments(value: &[TokenTree]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for token in value {
        match token {
            TokenTree::Ident(name) => names.push(name.to_string()),
            _ if is_punct(token, ':') => {}
            _ => return None,
        }
    }
    (!names.is_empty()).then_some(names)
}
