//! Finds the operations that route literals name.

use std::str::FromStr;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use crate::flags::literal_name;

/// A `Route { ... }` literal that names an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedRoute {
    pub(crate) operation: String,
    /// The method's name, such as `GET`, when the literal writes it as a path.
    pub(crate) method: Option<String>,
    /// The path template, when the literal writes it as a string.
    pub(crate) path: Option<String>,
    /// Whether the route is on the Resource Manager host, whose paths ignore ASCII case.
    pub(crate) resource_manager: bool,
    /// The file, relative to the workspace, with `/` between folders.
    pub(crate) file: String,
    pub(crate) line: usize,
}

/// Returns each `Route { ... }` struct expression in `source`, which `file` names, whose
/// `operation` field is `Some("<id>")`. The type may be a path that ends in `Route`, such as
/// `provider::Route`. The scan reads tokens, so a comment, a string, an `operation` field of
/// another struct, or a `Route { ... }` pattern isn't a route, including one nested in a tuple
/// or another pattern.
pub(crate) fn routes_in(file: &str, source: &str) -> Result<Vec<NamedRoute>, String> {
    let tokens = TokenStream::from_str(source).map_err(|error| {
        format!(
            "{file}:{} isn't Rust tokens, so the coverage check can't read its routes.",
            error.span().start().line
        )
    })?;
    let mut found = Vec::new();
    add_routes(file, tokens, false, &mut found);
    Ok(found)
}

/// Adds the route expressions in `tokens` and in every group nested in them, in source order.
/// Nothing inside a pattern is an expression, so a group in pattern position passes `in_pattern`
/// down to the groups it holds.
fn add_routes(file: &str, tokens: TokenStream, in_pattern: bool, found: &mut Vec<NamedRoute>) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else {
            continue;
        };
        let start = match index.checked_sub(1).map(|before| &tokens[before]) {
            Some(TokenTree::Ident(name)) if !KEYWORDS.iter().any(|keyword| name == keyword) => {
                path_start(&tokens, index - 1)
            }
            _ => index,
        };
        let named_route = group.delimiter() == Delimiter::Brace
            && matches!(index.checked_sub(1).map(|before| &tokens[before]), Some(TokenTree::Ident(name)) if name == "Route");
        let rest = named_route && ends_in_rest(group.stream());
        let pattern = in_pattern || rest || pattern_position(&tokens, start, index);
        add_routes(file, group.stream(), pattern, found);
        if named_route
            && !pattern
            && let Some(route) =
                route_literal(file, tokens[index - 1].span().start().line, group.stream())
        {
            found.push(route);
        }
    }
}

/// The keywords that can come right before a group without naming it, as in `match (a, b)`.
const KEYWORDS: [&str; 12] = [
    "if", "match", "while", "in", "return", "break", "else", "move", "unsafe", "async", "loop",
    "let",
];

/// The index of the first token of the path that ends at `index`, such as `crate::Route` or
/// `Some`, past `::` and the names between them.
fn path_start(tokens: &[TokenTree], index: usize) -> usize {
    let mut start = index;
    while start >= 2 && is_punct(tokens.get(start - 1), ':') && is_punct(tokens.get(start - 2), ':')
    {
        start -= 2;
        if start >= 1 && matches!(tokens.get(start - 1), Some(TokenTree::Ident(_))) {
            start -= 1;
        }
    }
    start
}

/// Whether the fields of a struct group end in a `..` rest, which only a pattern has.
fn ends_in_rest(fields: TokenStream) -> bool {
    let fields: Vec<TokenTree> = fields.into_iter().collect();
    fields.len() >= 2 && is_punct(fields.get(fields.len() - 2), '.') && is_punct(fields.last(), '.')
}

/// Whether the item from `start` to the group at `end` sits where a pattern goes: it follows
/// `let`, or `=>`, `=`, `:`, `|`, `if`, or `in` follows it, as in a `match` arm, a `let`, an
/// `if let`, a `for` loop, or a function parameter.
fn pattern_position(tokens: &[TokenTree], start: usize, end: usize) -> bool {
    let after = tokens.get(end + 1);
    let follows = match after {
        Some(TokenTree::Punct(punct)) if punct.as_char() == '=' => {
            punct.spacing() == Spacing::Alone || is_punct(tokens.get(end + 2), '>')
        }
        _ => is_punct(after, ':') || is_punct(after, '|') || is_ident(after, &["if", "in"]),
    };
    follows || (start >= 1 && is_ident(tokens.get(start - 1), &["let"]))
}

fn is_punct(token: Option<&TokenTree>, char: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == char)
}

fn is_ident(token: Option<&TokenTree>, names: &[&str]) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if names.iter().any(|name| ident == name))
}

/// The method name in a `method` field written as a path that ends in `Method::<NAME>`, such as
/// `Method::GET` or `http::Method::GET`, or `None` for any other expression.
fn method_name(value: &[TokenTree]) -> Option<String> {
    let mut names = Vec::new();
    let mut tokens = value.iter().peekable();
    if is_punct(tokens.peek().copied(), ':') {
        tokens.next();
        is_punct(tokens.next(), ':').then_some(())?;
    }
    loop {
        let TokenTree::Ident(name) = tokens.next()? else {
            return None;
        };
        names.push(name.to_string());
        match tokens.next() {
            None => break,
            Some(TokenTree::Punct(colon)) if colon.as_char() == ':' => {
                is_punct(tokens.next(), ':').then_some(())?;
            }
            Some(_) => return None,
        }
    }
    let [.., method, name] = names.as_slice() else {
        return None;
    };
    (method == "Method").then(|| name.clone())
}

/// The route that the fields of a `Route` literal describe, if it names an operation.
fn route_literal(file: &str, line: usize, fields: TokenStream) -> Option<NamedRoute> {
    let mut route = NamedRoute {
        operation: String::new(),
        method: None,
        path: None,
        resource_manager: false,
        file: file.to_owned(),
        line,
    };
    let tokens: Vec<TokenTree> = fields.into_iter().collect();
    for field in
        tokens.split(|token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == ','))
    {
        let [TokenTree::Ident(name), TokenTree::Punct(colon), value @ ..] = field else {
            continue;
        };
        if colon.as_char() != ':' {
            continue;
        }
        let last_ident = || {
            value.iter().fold(None, |last, token| match token {
                TokenTree::Ident(ident) => Some(ident.to_string()),
                TokenTree::Punct(_) => last,
                _ => None,
            })
        };
        match name.to_string().as_str() {
            "operation" => {
                let [TokenTree::Ident(some), TokenTree::Group(arguments)] = value else {
                    return None;
                };
                if *some != "Some" || arguments.delimiter() != Delimiter::Parenthesis {
                    return None;
                }
                route.operation = literal_name(arguments.stream())?;
            }
            "method" => route.method = method_name(value),
            "host" => route.resource_manager = last_ident().as_deref() == Some("ResourceManager"),
            "path" => route.path = literal_name(value.iter().cloned().collect()),
            _ => {}
        }
    }
    (!route.operation.is_empty()).then_some(route)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operations(source: &str) -> Vec<String> {
        routes_in("crates/arm/src/lib.rs", source)
            .unwrap()
            .into_iter()
            .map(|route| route.operation)
            .collect()
    }

    #[test]
    fn only_route_literals_name_operations() {
        let source = r#"
            // Route { operation: Some("InComment") }
            fn routes() -> Vec<Route> {
                let text = "Route { operation: Some(\"InString\") }";
                let other = Endpoint { id: "x", operation: Some("NotARoute") };
                vec![
                    Route {
                        id: "a",
                        host: Host::ResourceManager,
                        method: Method::GET,
                        path: "/subscriptions",
                        operation: Some("Subscriptions_List"),
                    },
                    Route { id: "b", host: Host::KeyVault, method: Method::GET, path: "/x", operation: None },
                ]
            }
        "#;

        let found = routes_in("crates/arm/src/lib.rs", source).unwrap();

        assert_eq!(
            found,
            [NamedRoute {
                operation: "Subscriptions_List".to_owned(),
                method: Some("GET".to_owned()),
                path: Some("/subscriptions".to_owned()),
                resource_manager: true,
                file: "crates/arm/src/lib.rs".to_owned(),
                line: 7,
            }]
        );
    }

    #[test]
    fn a_qualified_route_expression_counts() {
        let source = r#"
            fn routes() -> Vec<provider::Route> {
                vec![
                    azure_double_provider::Route { id: "a", operation: Some("Qualified"), ..base() },
                    ::azure_double_provider::Route { id: "b", operation: Some("Rooted") },
                    provider::Route { id: "c", operation: Some("Module") },
                ]
            }
        "#;

        assert_eq!(operations(source), ["Qualified", "Rooted", "Module"]);
    }

    #[test]
    fn a_route_pattern_doesnt_count() {
        let source = r#"
            fn check(route: &Route) {
                match route {
                    Route { operation: Some("Arm"), .. } => {}
                    Route { id, host, method, path, operation: Some("Full") } => {}
                    Route { id: "guarded", operation: Some("Guard"), host, method, path } if true => {}
                    provider::Route { operation: Some("Qualified"), .. } => {}
                    _ => {}
                }
                let Route { operation: Some("Let"), id, host, method, path } = route.clone() else { return };
                if let Route { operation: Some("IfLet"), .. } = route {}
            }
            fn parameter(Route { operation: Some("Parameter"), id, host, method, path }: Route) {}
            fn nested(pair: (Route, u8), route: Option<Route>) {
                match pair {
                    (Route { operation: Some("Tuple"), id, host, method, path }, _) => {}
                }
                if let Some(Route { operation: Some("Option"), id, host, method, path }) = route {}
                for (Route { operation: Some("Loop"), id, host, method, path }, _) in pairs {}
            }
        "#;

        assert_eq!(operations(source), Vec::<String>::new());
    }

    #[test]
    fn only_a_method_path_names_the_method() {
        let source = r#"
            fn routes() -> Vec<Route> {
                vec![
                    Route { method: Method::GET, path: "/a", operation: Some("Plain") },
                    Route { method: http::Method::PUT, path: "/b", operation: Some("Qualified") },
                    Route { method: ::http::Method::POST, path: "/c", operation: Some("Rooted") },
                    Route { method: Methods::GET, path: "/d", operation: Some("Other") },
                    Route { method: Method::from_bytes(b"GET"), path: "/e", operation: Some("Call") },
                    Route { method: verb, path: "/f", operation: Some("Variable") },
                ]
            }
        "#;

        let methods: Vec<Option<String>> = routes_in("crates/arm/src/lib.rs", source)
            .unwrap()
            .into_iter()
            .map(|route| route.method)
            .collect();

        assert_eq!(
            methods,
            [
                Some("GET".to_owned()),
                Some("PUT".to_owned()),
                Some("POST".to_owned()),
                None,
                None,
                None,
            ]
        );
    }
}
