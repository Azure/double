//! Reads a Rust source's items as the compiler's tokens: the literals that code outside tests
//! holds, and the `mod name;` declarations, each with whether only a test build compiles it.
//!
//! The tokens leave out comments, read a doc comment as a `doc` attribute and keep an attribute
//! whole across lines, so the reading doesn't depend on how the source is laid out. Code behind
//! `#[cfg(test)]` is test code: the item after an outer attribute, and the rest of the module after
//! an inner one. A module declared inside a test item is test code too.

use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Literal, TokenStream, TokenTree};

/// A `mod name;` declaration.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Module {
    /// The names of the inline modules around the declaration, then its own name.
    pub(crate) path: Vec<String>,
    /// Whether only a test build compiles the module.
    pub(crate) test_only: bool,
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
    items(tokens, &[], false, visit);
}

fn items(tokens: TokenStream, inline: &[String], mut test: bool, visit: &mut impl FnMut(Item<'_>)) {
    let mut tokens = tokens.into_iter().peekable();
    let mut after_mod = false;
    let mut module = None;
    // What the outer attributes before the current item say about it.
    let (mut test_item, mut path_item) = (false, false);
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(punct) if punct.as_char() == '#' => {
                let inner = tokens.next_if(|token| is_punct(token, '!')).is_some();
                let Some(TokenTree::Group(attribute)) = tokens.next() else {
                    continue;
                };
                match attribute_name(&attribute.stream()).as_deref() {
                    Some("doc") => {}
                    Some("cfg") if test_only(&attribute.stream()) => {
                        if inner {
                            test = true;
                        } else {
                            test_item = true;
                        }
                    }
                    name => {
                        path_item |= !inner && name == Some("path");
                        items(attribute.stream(), inline, test || test_item, visit);
                    }
                }
            }
            TokenTree::Ident(ident) => {
                module = after_mod.then(|| ident.to_string());
                after_mod = ident == "mod";
            }
            TokenTree::Group(group) => {
                let brace = group.delimiter() == Delimiter::Brace;
                // An inline module's own modules are in the folder named for it.
                let mut path = inline.to_vec();
                if let Some(name) = module.take().filter(|_| brace) {
                    path.push(name);
                }
                after_mod = false;
                items(group.stream(), &path, test || test_item, visit);
                if brace {
                    (test_item, path_item) = (false, false);
                }
            }
            TokenTree::Literal(literal) => {
                (after_mod, module) = (false, None);
                if !(test || test_item) {
                    visit(Item::Literal(&literal));
                }
            }
            TokenTree::Punct(punct) => {
                if punct.as_char() == ';' {
                    if let Some(name) = module.take() {
                        let mut path = inline.to_vec();
                        path.push(name);
                        visit(Item::Module(Module {
                            path,
                            test_only: test || test_item,
                            path_attribute: path_item,
                        }));
                    }
                    (test_item, path_item) = (false, false);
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

/// Whether the attribute is `cfg(test)`, which leaves its item out of every build but a test's.
fn test_only(tokens: &TokenStream) -> bool {
    let Some(TokenTree::Group(condition)) = tokens.clone().into_iter().nth(1) else {
        return false;
    };
    let condition: Vec<String> = condition
        .stream()
        .into_iter()
        .map(|token| token.to_string())
        .collect();
    condition == ["test"]
}

#[cfg(test)]
mod tests {
    use super::{Module, module_folder, modules};
    use std::path::Path;

    fn module(path: &[&str], test_only: bool, path_attribute: bool) -> Module {
        Module {
            path: path.iter().map(|name| (*name).to_owned()).collect(),
            test_only,
            path_attribute,
        }
    }

    #[test]
    fn reads_each_declaration_with_its_attributes() {
        let text = "mod a;\npub mod b;\npub(crate) mod c;\n#[cfg(test)]\n/// Doc.\nmod d;\n\
                    #[cfg(\n    test\n)]\nmod e;\n#[path = \"x.rs\"]\nmod f;\n\
                    #[doc(alias = \"xpath\")]\nmod g;\nmod h {\n    mod i;\n}\n\
                    #[cfg(test)]\nmod j {\n    mod k;\n}\n// mod l;\n/* mod m; */\n\
                    #[cfg(not(test))]\nmod n;\n";
        assert_eq!(
            modules(text).unwrap(),
            [
                module(&["a"], false, false),
                module(&["b"], false, false),
                module(&["c"], false, false),
                module(&["d"], true, false),
                module(&["e"], true, false),
                module(&["f"], false, true),
                module(&["g"], false, false),
                module(&["h", "i"], false, false),
                module(&["j", "k"], true, false),
                module(&["n"], false, false),
            ]
        );
    }

    #[test]
    fn an_inner_cfg_test_makes_the_rest_of_the_module_test_code() {
        let text = "mod a;\nmod b {\n    #![cfg(test)]\n    mod c;\n}\nmod d;\n";
        assert_eq!(
            modules(text).unwrap(),
            [
                module(&["a"], false, false),
                module(&["b", "c"], true, false),
                module(&["d"], false, false),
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
