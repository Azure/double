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

use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};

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

/// A `mod name;` declaration.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Module {
    /// The names of the inline modules around the declaration, then its own name.
    pub(crate) path: Vec<String>,
    /// The line of the module's name.
    pub(crate) line: usize,
    /// Whether a production build compiles the module.
    pub(crate) build: Build,
    /// Whether a `#[path]` attribute names the module's file.
    pub(crate) path_attribute: bool,
}

/// An item that [`walk`] reports.
pub(crate) enum Item<'t> {
    /// A literal outside test code and outside doc comments.
    Literal(&'t Literal),
    /// A `mod name;` declaration.
    Module(Module),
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

/// Reports each literal outside test code and each `mod name;` declaration in `tokens`, in order.
pub(crate) fn walk(tokens: TokenStream, visit: &mut impl FnMut(Item<'_>)) {
    items(tokens, &[], &Build::Production, visit);
}

fn items(tokens: TokenStream, inline: &[String], outer: &Build, visit: &mut impl FnMut(Item<'_>)) {
    let mut tokens = tokens.into_iter().peekable();
    let mut outer = outer.clone();
    let mut after_mod = false;
    let mut module = None;
    // What the outer attributes before the current item say about it.
    let (mut item, mut path_item) = (Build::Production, false);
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
                let (build, path) = effect(&attribute.stream());
                if inner {
                    outer = outer.and(&build);
                } else {
                    item = item.and(&build);
                    path_item |= path;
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
                // An inline module's own modules are in the folder named for it.
                let mut path = inline.to_vec();
                if let Some((name, _)) = module.take().filter(|_| brace) {
                    path.push(name);
                }
                after_mod = false;
                items(group.stream(), &path, &outer.and(&item), visit);
                if brace {
                    (item, path_item) = (Build::Production, false);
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
                    if let Some((name, line)) = module.take() {
                        let mut path = inline.to_vec();
                        path.push(name);
                        visit(Item::Module(Module {
                            path,
                            line,
                            build: outer.and(&item),
                            path_attribute: path_item,
                        }));
                    }
                    (item, path_item) = (Build::Production, false);
                }
                (after_mod, module) = (false, None);
            }
        }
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

/// What the attribute whose tokens inside the brackets are `tokens` says about its item: whether a
/// production build compiles the item, and whether a `path` attribute names the item's file.
///
/// A `cfg_attr` applies its attributes when its condition holds in a production build, and none
/// when it is false. When the condition isn't settled, an attribute in the list that can change
/// whether or where the module is compiled, `cfg`, `cfg_attr` or `path`, leaves the item
/// unsettled. So does an applied `path`, since the scanner doesn't follow a `path` attribute that
/// only some configurations set.
fn effect(tokens: &TokenStream) -> (Build, bool) {
    match attribute_name(tokens).as_deref() {
        Some("cfg") => (condition(tokens), false),
        Some("path") => (Build::Production, true),
        Some("cfg_attr") => {
            let list = parenthesized(tokens);
            let mut arguments = arguments(list.clone()).into_iter();
            let condition = arguments.next().map(production);
            let unsettled = || Build::Unsettled(format!("cfg_attr({})", text(list.clone())));
            match condition {
                Some(Some(false)) => (Build::Production, false),
                Some(Some(true)) => arguments.fold(
                    (Build::Production, false),
                    |build, attribute| match effect(&attribute) {
                        (_, true) => (unsettled(), false),
                        (applied, false) => (build.0.and(&applied), build.1),
                    },
                ),
                _ if arguments.any(|attribute| {
                    matches!(
                        attribute_name(&attribute).as_deref(),
                        Some("cfg" | "cfg_attr" | "path")
                    )
                }) =>
                {
                    (unsettled(), false)
                }
                _ => (Build::Production, false),
            }
        }
        _ => (Build::Production, false),
    }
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
    use super::{Build, module_folder, modules};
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
