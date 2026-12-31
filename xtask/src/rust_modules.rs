//! Reads a Rust source's items as the compiler's tokens: the literals that code outside tests
//! holds, and the `mod name;` declarations, each with whether a production build compiles it.
//!
//! The tokens leave out comments, read a doc comment as a `doc` attribute and keep an attribute
//! whole across lines, so the reading doesn't depend on how the source is laid out. A `cfg`
//! condition is evaluated as a production build sets it: `test` is false, and `all`, `any` and
//! `not` combine their conditions. Code behind a condition that is false there, such as `test` or
//! `all(test)`, is test code: the item after an outer attribute, and the rest of the module after
//! an inner one. A module declared inside test code is test code too. Any other condition, such as
//! a feature or a target, depends on how the crate is built, so its code is unsettled. A
//! `cfg_attr` is read the same way: its attributes apply when its condition holds, and when the
//! condition is unsettled, a `cfg`, `cfg_attr` or `path` among them leaves the item unsettled.
//!
//! A declaration's [`File`] says which file it loads: the one its name gives, the one a `path`
//! attribute names, or, when a `path` applies only in some builds or its value isn't a plain
//! string, any of several.

use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Literal, Span, TokenStream, TokenTree};

/// Whether a production build compiles an item, as the `cfg` attributes over it say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Build {
    /// Every condition over the item holds in a production build, or there is none.
    Production,
    /// A condition over the item is false in a production build, so only tests compile it.
    Test,
    /// A condition over the item, written here, depends on more than whether the build is a test.
    Unsettled(String),
}

impl Build {
    /// The build of an item under both `self` and `other`: test code wins, then an unsettled
    /// condition.
    fn and(&self, other: &Build) -> Build {
        match (self, other) {
            (Build::Test, _) | (_, Build::Test) => Build::Test,
            (Build::Unsettled(condition), _) | (_, Build::Unsettled(condition)) => {
                Build::Unsettled(condition.clone())
            }
            (Build::Production, Build::Production) => Build::Production,
        }
    }
}

/// Which file a `mod name;` declaration loads, as its `path` attributes say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum File {
    /// The file its name gives, `name.rs` or `name/mod.rs` in the folder for declared modules.
    Named,
    /// The file that a `path` attribute names, which a production build applies.
    Path(String),
    /// The named file or one of these paths, since a `path` applies only in some builds. `None`
    /// when a `path` value isn't a plain string, so the file can't be told.
    Unsettled(Option<Vec<String>>),
}

impl File {
    /// The file of an item that both `self` and `other` say something about.
    fn and(self, other: File) -> File {
        match (self, other) {
            (File::Named, file) | (file, File::Named) => file,
            (first, second) => match (first.paths(), second.paths()) {
                (Some(mut paths), Some(more)) => {
                    paths.extend(more);
                    File::Unsettled(Some(paths))
                }
                _ => File::Unsettled(None),
            },
        }
    }

    /// The file when a build may or may not apply the attribute that says `self`.
    fn unsettled(self) -> File {
        match self {
            File::Named => File::Named,
            file => File::Unsettled(file.paths()),
        }
    }

    /// The `path` values that may name the file, or `None` when one can't be read.
    fn paths(self) -> Option<Vec<String>> {
        match self {
            File::Named => Some(Vec::new()),
            File::Path(path) => Some(vec![path]),
            File::Unsettled(paths) => paths,
        }
    }
}

/// A `mod name;` declaration.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Module {
    /// The names of the inline modules around the declaration, then its own name.
    pub(crate) path: Vec<String>,
    /// The line of the module's name.
    pub(crate) line: usize,
    /// Whether a production build compiles the module.
    pub(crate) build: Build,
    /// Whether a `#[path]` attribute, outside any `cfg_attr`, names the module's file.
    pub(crate) path_attribute: bool,
    /// Which file the declaration loads.
    pub(crate) file: File,
    /// What each inline module around the declaration, outermost first, says about the folder of
    /// the modules inside it: [`File::Named`] for the folder named for it, and a `path` attribute's
    /// value for the folder that attribute names.
    pub(crate) inline: Vec<File>,
}

/// An item that [`walk`] reports.
pub(crate) enum Item<'t> {
    /// A literal outside test code and outside doc comments.
    Literal(&'t Literal),
    /// A `mod name;` declaration.
    Module(Module),
    /// A group of test code, such as the body of a `#[cfg(test)]` module, or the `;` that ends a
    /// test item.
    Test(Span),
}

/// The folder that holds the files of the modules that `file` declares: a crate root's or
/// `mod.rs`'s own folder, and for any other file, the folder named for it.
pub(crate) fn module_folder(file: &Path, crate_root: bool) -> PathBuf {
    if crate_root || file.file_name().is_some_and(|name| name == "mod.rs") {
        file.parent().map(Path::to_path_buf).unwrap_or_default()
    } else {
        file.with_extension("")
    }
}

/// The folders that may hold the file of `module`, declared in `file`, as the inline modules
/// around the declaration and their `path` attributes say. `folders` hold the files of the modules
/// that `file` declares outside inline modules, and `join` resolves a `path` value against a
/// folder. `None` when a `path` value can't be read or `join` can't follow it.
pub(crate) fn inline_folders(
    file: &Path,
    mut folders: Vec<PathBuf>,
    module: &Module,
    join: impl Fn(&Path, &str) -> Option<PathBuf>,
) -> Option<Vec<PathBuf>> {
    let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();
    for (depth, (name, named)) in module.path.iter().zip(&module.inline).enumerate() {
        // The outermost `path` starts at the declaring file's folder, even when the file isn't a
        // crate root or `mod.rs`, and any other at the folder of the inline module around it.
        let starts = if depth == 0 {
            vec![parent.clone()]
        } else {
            folders.clone()
        };
        let by_name = folders.iter().map(|folder| folder.join(name));
        let by_path = |paths: &[String]| -> Option<Vec<PathBuf>> {
            starts
                .iter()
                .flat_map(|start| paths.iter().map(|path| join(start, path)))
                .collect()
        };
        folders = match named {
            File::Named => by_name.collect(),
            File::Path(path) => by_path(std::slice::from_ref(path))?,
            File::Unsettled(paths) => by_name.chain(by_path(paths.as_deref()?)?).collect(),
        };
        folders.sort();
        folders.dedup();
    }
    Some(folders)
}

/// The `mod name;` declarations in `text`.
pub(crate) fn modules(text: &str) -> Result<Vec<Module>, proc_macro2::LexError> {
    let tokens: TokenStream = text.parse()?;
    let mut modules = Vec::new();
    walk(tokens, &mut |item| {
        if let Item::Module(module) = item {
            modules.push(module);
        }
    });
    Ok(modules)
}

/// Reports each literal outside test code, each `mod name;` declaration, each group of test code,
/// and each `;` that ends a test item in `tokens`, in order.
pub(crate) fn walk(tokens: TokenStream, visit: &mut impl FnMut(Item<'_>)) {
    items(tokens, &[], &Build::Production, visit);
}

fn items(
    tokens: TokenStream,
    inline: &[(String, File)],
    outer: &Build,
    visit: &mut impl FnMut(Item<'_>),
) {
    let mut tokens = tokens.into_iter().peekable();
    let mut outer = outer.clone();
    let mut after_mod = false;
    let mut module = None;
    // What the outer attributes before the current item say about it.
    let (mut item, mut path_item, mut file) = (Build::Production, false, File::Named);
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(punct) if punct.as_char() == '#' => {
                let inner = tokens.next_if(|token| is_punct(token, '!')).is_some();
                let Some(TokenTree::Group(attribute)) = tokens.next() else {
                    continue;
                };
                if attribute_name(&attribute.stream()).as_deref() == Some("doc") {
                    continue;
                }
                let (build, path, named) = effect(&attribute.stream());
                if inner {
                    outer = outer.and(&build);
                } else {
                    item = item.and(&build);
                    path_item |= path;
                    file = file.and(named);
                }
                // The cloud name rule reads the literals in an attribute that production code
                // may hold.
                if build != Build::Test {
                    items(attribute.stream(), inline, &outer.and(&item), visit);
                }
            }
            TokenTree::Ident(ident) => {
                module = after_mod.then(|| (ident.to_string(), ident.span().start().line));
                after_mod = ident == "mod";
            }
            TokenTree::Group(group) => {
                let brace = group.delimiter() == Delimiter::Brace;
                // An inline module's own modules are in the folder named for it, or the folder
                // that its `path` attribute names.
                let mut path = inline.to_vec();
                if let Some((name, _)) = module.take().filter(|_| brace) {
                    path.push((name, file.clone().and(inner_file(group.stream()))));
                }
                after_mod = false;
                let build = outer.and(&item);
                if build == Build::Test {
                    visit(Item::Test(group.span()));
                }
                items(group.stream(), &path, &build, visit);
                if brace {
                    (item, path_item, file) = (Build::Production, false, File::Named);
                }
            }
            TokenTree::Literal(literal) => {
                (after_mod, module) = (false, None);
                if outer.and(&item) != Build::Test {
                    visit(Item::Literal(&literal));
                }
            }
            TokenTree::Punct(punct) => {
                if punct.as_char() == ';' {
                    if outer.and(&item) == Build::Test {
                        visit(Item::Test(punct.span()));
                    }
                    if let Some((name, line)) = module.take() {
                        let mut path: Vec<String> =
                            inline.iter().map(|(name, _)| name.clone()).collect();
                        path.push(name);
                        visit(Item::Module(Module {
                            path,
                            line,
                            build: outer.and(&item),
                            path_attribute: path_item,
                            file: file.clone(),
                            inline: inline.iter().map(|(_, file)| file.clone()).collect(),
                        }));
                    }
                    (item, path_item, file) = (Build::Production, false, File::Named);
                }
                (after_mod, module) = (false, None);
            }
        }
    }
}

/// What the inner attributes at the start of an inline module's `body` say about its folder, as
/// in `mod name { #![path = "folder"] }`.
fn inner_file(body: TokenStream) -> File {
    let mut tokens = body.into_iter();
    let mut file = File::Named;
    while let (Some(hash), Some(bang), Some(TokenTree::Group(attribute))) =
        (tokens.next(), tokens.next(), tokens.next())
    {
        if !is_punct(&hash, '#') || !is_punct(&bang, '!') {
            break;
        }
        file = file.and(effect(&attribute.stream()).2);
    }
    file
}

/// Whether `token` is the punctuation `character`.
pub(crate) fn is_punct(token: &TokenTree, character: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == character)
}

/// The name of the attribute whose tokens inside the brackets are `tokens`.
fn attribute_name(tokens: &TokenStream) -> Option<String> {
    match tokens.clone().into_iter().next() {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

/// What the attribute whose tokens inside the brackets are `tokens` says about its item: whether a
/// production build compiles the item, whether a `path` attribute names the item's file, and which
/// file the item loads.
///
/// A `cfg_attr` applies its attributes when its condition holds in a production build, and none
/// when it is false. When the condition isn't settled, an attribute in the list that can change
/// whether or where the module is compiled, `cfg`, `cfg_attr` or `path`, leaves the item
/// unsettled, and a `path` among them leaves the file unsettled. An applied `path` names the file,
/// and still leaves the item unsettled for the proof check, which doesn't follow a `path` that only
/// some configurations set.
fn effect(tokens: &TokenStream) -> (Build, bool, File) {
    match attribute_name(tokens).as_deref() {
        Some("cfg") => (condition(tokens), false, File::Named),
        Some("path") => (
            Build::Production,
            true,
            path_value(tokens).map_or(File::Unsettled(None), File::Path),
        ),
        Some("cfg_attr") => {
            let list = parenthesized(tokens);
            let mut arguments = arguments(list.clone()).into_iter();
            let condition = arguments.next().map(production);
            let unsettled = || Build::Unsettled(format!("cfg_attr({})", text(list.clone())));
            let applied =
                arguments.map(|attribute| (attribute_name(&attribute), effect(&attribute)));
            match condition {
                Some(Some(false)) => (Build::Production, false, File::Named),
                Some(Some(true)) => applied.fold(
                    (Build::Production, false, File::Named),
                    |(build, _, file), (_, (effect, path, named))| {
                        let effect = if path { unsettled() } else { effect };
                        (build.and(&effect), false, file.and(named))
                    },
                ),
                _ => applied.fold(
                    (Build::Production, false, File::Named),
                    |(build, _, file), (name, (_, _, named))| {
                        let changes = matches!(name.as_deref(), Some("cfg" | "cfg_attr" | "path"));
                        let build = if changes {
                            build.and(&unsettled())
                        } else {
                            build
                        };
                        (build, false, file.and(named.unsettled()))
                    },
                ),
            }
        }
        _ => (Build::Production, false, File::Named),
    }
}

/// The value of the `path = "..."` attribute whose tokens inside the brackets are `tokens`, when it
/// is a string without escapes.
fn path_value(tokens: &TokenStream) -> Option<String> {
    let tokens: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let [_, TokenTree::Punct(equals), TokenTree::Literal(value)] = tokens.as_slice() else {
        return None;
    };
    if equals.as_char() != '=' {
        return None;
    }
    let value = value.to_string();
    let raw = value.strip_prefix('r').map(|rest| rest.trim_matches('#'));
    match raw {
        Some(quoted) => quoted.strip_prefix('"')?.strip_suffix('"'),
        None => value
            .strip_prefix('"')?
            .strip_suffix('"')
            .filter(|inner| !inner.contains('\\')),
    }
    .map(str::to_owned)
}

/// The tokens inside the parentheses after the attribute name in `tokens`.
fn parenthesized(tokens: &TokenStream) -> TokenStream {
    match tokens.clone().into_iter().nth(1) {
        Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Parenthesis => {
            group.stream()
        }
        _ => TokenStream::new(),
    }
}

/// What the `cfg` attribute whose tokens inside the brackets are `tokens` says about its item.
fn condition(tokens: &TokenStream) -> Build {
    let condition = parenthesized(tokens);
    match production(condition.clone()) {
        Some(true) => Build::Production,
        Some(false) => Build::Test,
        None => Build::Unsettled(format!("cfg({})", text(condition))),
    }
}

/// `tokens` written as a `cfg` condition usually is: `all(unix, feature = "x")`.
fn text(tokens: TokenStream) -> String {
    let mut written = String::new();
    for token in tokens {
        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::None => ("", ""),
                };
                written.push_str(open);
                written.push_str(&text(group.stream()));
                written.push_str(close);
            }
            TokenTree::Punct(punct) if punct.as_char() == ',' => written.push_str(", "),
            TokenTree::Punct(punct) if punct.as_char() == '=' => written.push_str(" = "),
            token => written.push_str(&token.to_string()),
        }
    }
    written
}

/// The value of a `cfg` condition in a production build, or `None` when it depends on more than
/// whether the build is a test.
fn production(condition: TokenStream) -> Option<bool> {
    let tokens: Vec<TokenTree> = condition.into_iter().collect();
    let (name, group) = match tokens.as_slice() {
        [TokenTree::Ident(name)] if name == "test" => return Some(false),
        [TokenTree::Ident(name), TokenTree::Group(group)]
            if group.delimiter() == Delimiter::Parenthesis =>
        {
            (name.to_string(), group.stream())
        }
        _ => return None,
    };
    let values: Vec<Option<bool>> = arguments(group).into_iter().map(production).collect();
    match (name.as_str(), values.as_slice()) {
        ("all", _) if values.contains(&Some(false)) => Some(false),
        ("all", _) => values.iter().all(Option::is_some).then_some(true),
        ("any", _) if values.contains(&Some(true)) => Some(true),
        ("any", _) => values.iter().all(Option::is_some).then_some(false),
        ("not", [value]) => value.map(|value| !value),
        _ => None,
    }
}

/// The comma-separated arguments in `tokens`.
fn arguments(tokens: TokenStream) -> Vec<TokenStream> {
    let mut arguments = vec![Vec::new()];
    for token in tokens {
        if is_punct(&token, ',') {
            arguments.push(Vec::new());
        } else if let Some(argument) = arguments.last_mut() {
            argument.push(token);
        }
    }
    arguments
        .into_iter()
        .filter(|argument| !argument.is_empty())
        .map(|argument| argument.into_iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Build, File, module_folder, modules};
    use std::path::Path;

    /// The path, build and `path` attribute of each declaration in `text`.
    fn read(text: &str) -> Vec<(String, Build, bool)> {
        modules(text)
            .unwrap()
            .into_iter()
            .map(|module| (module.path.join("::"), module.build, module.path_attribute))
            .collect()
    }

    fn module(path: &str, build: &Build, path_attribute: bool) -> (String, Build, bool) {
        (path.to_owned(), build.clone(), path_attribute)
    }

    const PRODUCTION: Build = Build::Production;
    const TEST: Build = Build::Test;

    #[test]
    fn reads_each_declaration_with_its_attributes() {
        let text = "mod a;\npub mod b;\npub(crate) mod c;\n#[cfg(test)]\n/// Doc.\nmod d;\n\
                    #[cfg(\n    test\n)]\nmod e;\n#[path = \"x.rs\"]\nmod f;\n\
                    #[doc(alias = \"xpath\")]\nmod g;\nmod h {\n    mod i;\n}\n\
                    #[cfg(test)]\nmod j {\n    mod k;\n}\n// mod l;\n/* mod m; */\n\
                    #[cfg(not(test))]\nmod n;\n";
        assert_eq!(
            read(text),
            [
                module("a", &PRODUCTION, false),
                module("b", &PRODUCTION, false),
                module("c", &PRODUCTION, false),
                module("d", &TEST, false),
                module("e", &TEST, false),
                module("f", &PRODUCTION, true),
                module("g", &PRODUCTION, false),
                module("h::i", &PRODUCTION, false),
                module("j::k", &TEST, false),
                module("n", &PRODUCTION, false),
            ]
        );
        let lines: Vec<usize> = modules(text).unwrap().iter().map(|m| m.line).collect();
        assert_eq!(lines, [1, 2, 3, 6, 10, 12, 14, 16, 20, 25]);
    }

    #[test]
    fn evaluates_each_condition_as_a_production_build_sets_it() {
        let unsettled = |condition: &str| Build::Unsettled(condition.to_owned());
        for (condition, build) in [
            ("test", TEST),
            ("all(test)", TEST),
            ("all(unix, test)", TEST),
            ("any(test, any())", TEST),
            ("not(not(test))", TEST),
            ("any()", TEST),
            ("not(test)", PRODUCTION),
            ("all()", PRODUCTION),
            ("any(not(test), unix)", PRODUCTION),
            ("all(not(test),)", PRODUCTION),
            ("feature = \"x\"", unsettled("cfg(feature = \"x\")")),
            ("unix", unsettled("cfg(unix)")),
            (
                "all(not(test), unix)",
                unsettled("cfg(all(not(test), unix))"),
            ),
            ("any(test, unix)", unsettled("cfg(any(test, unix))")),
            ("not(test, unix)", unsettled("cfg(not(test, unix))")),
        ] {
            let text = format!("#[cfg({condition})]\nmod a;\n");
            assert_eq!(read(&text), [module("a", &build, false)], "{condition}");
        }
        // Every condition over an item applies, and test code stays test code.
        assert_eq!(
            read("#[cfg(unix)]\n#[cfg(test)]\nmod a;\n#[cfg(unix)]\nmod b {\n    mod c;\n}\n"),
            [
                module("a", &TEST, false),
                module("b::c", &unsettled("cfg(unix)"), false),
            ]
        );
    }

    #[test]
    fn a_cfg_attr_applies_its_attributes_when_its_condition_holds() {
        let unsettled = |condition: &str| Build::Unsettled(condition.to_owned());
        for (attribute, build) in [
            ("cfg_attr(not(test), cfg(test))", TEST),
            ("cfg_attr(not(test), cfg_attr(all(), cfg(test)))", TEST),
            (
                "cfg_attr(not(test), cfg(not(test)), allow(dead_code))",
                PRODUCTION,
            ),
            ("cfg_attr(test, cfg(test))", PRODUCTION),
            ("cfg_attr(feature = \"x\", allow(dead_code))", PRODUCTION),
            (
                "cfg_attr(feature = \"x\", cfg(test))",
                unsettled("cfg_attr(feature = \"x\", cfg(test))"),
            ),
            (
                "cfg_attr(unix, allow(dead_code), path = \"x.rs\")",
                unsettled("cfg_attr(unix, allow(dead_code), path = \"x.rs\")"),
            ),
            (
                "cfg_attr(not(test), path = \"x.rs\")",
                unsettled("cfg_attr(not(test), path = \"x.rs\")"),
            ),
            ("cfg_attr(not(test), cfg(unix))", unsettled("cfg(unix)")),
        ] {
            let text = format!("#[{attribute}]\nmod a;\n");
            assert_eq!(read(&text), [module("a", &build, false)], "{attribute}");
        }
    }

    #[test]
    fn reads_the_file_each_declaration_loads() {
        let path = |path: &str| File::Path(path.to_owned());
        let unsettled = |paths: &[&str]| {
            File::Unsettled(Some(paths.iter().map(|&path| path.to_owned()).collect()))
        };
        for (attributes, file) in [
            ("", File::Named),
            ("#[cfg(test)]", File::Named),
            ("#[path = \"x.rs\"]", path("x.rs")),
            ("#[path = r#\"x.rs\"#]", path("x.rs")),
            ("#[path = \"a\\\\x.rs\"]", File::Unsettled(None)),
            ("#[path = concat!(\"x\", \".rs\")]", File::Unsettled(None)),
            (
                "#[cfg_attr(not(test), cfg(test))]\n#[path = \"x.rs\"]",
                path("x.rs"),
            ),
            ("#[cfg_attr(not(test), path = \"x.rs\")]", path("x.rs")),
            ("#[cfg_attr(test, path = \"x.rs\")]", File::Named),
            (
                "#[cfg_attr(feature = \"x\", path = \"x.rs\")]",
                unsettled(&["x.rs"]),
            ),
            (
                "#[cfg_attr(unix, cfg_attr(not(test), path = \"x.rs\"))]",
                unsettled(&["x.rs"]),
            ),
            ("#[cfg_attr(unix, allow(dead_code))]", File::Named),
            (
                "#[path = \"x.rs\"]\n#[cfg_attr(unix, path = \"y.rs\")]",
                unsettled(&["x.rs", "y.rs"]),
            ),
        ] {
            let text = format!("{attributes}\nmod a;\n");
            let module = modules(&text).unwrap().pop().unwrap();
            assert_eq!(module.file, file, "{attributes}");
        }
    }

    #[test]
    fn an_inner_condition_applies_to_the_rest_of_the_module() {
        let text = "mod a;\nmod b {\n    #![cfg(test)]\n    mod c;\n}\nmod d {\n    \
                    #![cfg(feature = \"x\")]\n    mod e;\n}\nmod f;\n";
        assert_eq!(
            read(text),
            [
                module("a", &PRODUCTION, false),
                module("b::c", &TEST, false),
                module(
                    "d::e",
                    &Build::Unsettled("cfg(feature = \"x\")".to_owned()),
                    false
                ),
                module("f", &PRODUCTION, false),
            ]
        );
    }

    #[test]
    fn finds_the_folder_of_declared_module_files() {
        for (file, root, folder) in [
            ("src/lib.rs", true, "src"),
            ("src/main.rs", true, "src"),
            ("src/graph.rs", false, "src/graph"),
            ("src/graph/mod.rs", false, "src/graph"),
        ] {
            assert_eq!(module_folder(Path::new(file), root), Path::new(folder));
        }
    }
}
