//! Finds the operations that routes name and the operations that tests mark as covered.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::str::FromStr;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

use crate::flags::literal_name;

/// The comment that marks a test as covering one operation of one service.
pub(crate) const MARKER: &str = "// covers:";

/// A `Route { ... }` literal, or a `#[route]` in a `routes!` declaration. `Operation` is
/// `Option<String>` for any route and `String` for one that names its operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceRoute<Operation = Option<String>> {
    pub(crate) operation: Operation,
    /// The method's name, such as `GET`, when the source writes it out.
    pub(crate) method: Option<String>,
    /// The path template, when the source writes it as a string or as a known constant.
    pub(crate) path: Option<String>,
    /// Whether the route is on a host whose paths ignore ASCII case.
    pub(crate) any_case: bool,
    /// Whether the route is on the Resource Manager host.
    pub(crate) resource_manager: bool,
    /// The file, relative to the workspace, with `/` between folders.
    pub(crate) file: String,
    pub(crate) line: usize,
}

/// A route that names its operation.
pub(crate) type NamedRoute = SourceRoute<String>;

impl SourceRoute {
    /// The route with its operation, when it names one.
    fn named(self) -> Option<NamedRoute> {
        Some(SourceRoute {
            operation: self.operation.filter(|operation| !operation.is_empty())?,
            method: self.method,
            path: self.path,
            any_case: self.any_case,
            resource_manager: self.resource_manager,
            file: self.file,
            line: self.line,
        })
    }
}

/// A `#[route]` in a `routes!` declaration, with or without an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeclaredRoute {
    /// The method's name, such as `GET`.
    pub(crate) method: String,
    /// The path template, when the source writes it as a string.
    pub(crate) path: Option<String>,
    /// Whether the route is on a host whose paths ignore ASCII case.
    pub(crate) any_case: bool,
    /// The file, relative to the workspace, with `/` between folders.
    pub(crate) file: String,
    pub(crate) line: usize,
    /// Whether the route is on the Resource Manager host.
    resource_manager: bool,
    /// The operation the route names.
    operation: Option<String>,
}

impl DeclaredRoute {
    /// The declared route as one of all the routes.
    fn route(&self) -> SourceRoute {
        SourceRoute {
            operation: self.operation.clone(),
            method: Some(self.method.clone()),
            path: self.path.clone(),
            any_case: self.any_case,
            resource_manager: self.resource_manager,
            file: self.file.clone(),
            line: self.line,
        }
    }
}

/// A `// covers: <service> <OperationId>` marker before a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Marker {
    /// The service's short name in the registry.
    pub(crate) service: String,
    pub(crate) operation: String,
    pub(crate) file: String,
    pub(crate) line: usize,
    /// The test function the marker comes before.
    pub(crate) test: String,
}

/// The routes of one or more sources.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Routes {
    /// The routes that name an operation.
    pub(crate) named: Vec<NamedRoute>,
    /// Each `#[route]` in a `routes!` declaration, whether or not it names an operation.
    pub(crate) declared: Vec<DeclaredRoute>,
}

/// Returns the routes in `source`, which `file` names. A route that names an operation is a
/// `Route { ... }` struct expression whose `operation` field is `Some("<id>")`, or a
/// `#[route(GET, "<path>", operation = "<id>")]` in a `routes!` declaration. The type of the
/// expression may be a path that ends in `Route`, such as `provider::Route`. The scan reads tokens,
/// so a comment, a string, an `operation` field of another struct, or a `Route { ... }` pattern
/// isn't a route, including one nested in a tuple or another pattern.
pub(crate) fn routes_in(file: &str, source: &str) -> Result<Routes, String> {
    let tokens = TokenStream::from_str(source).map_err(|error| {
        format!(
            "{file}:{} isn't Rust tokens, so the coverage check can't read its routes.",
            error.span().start().line
        )
    })?;
    let mut found = Scan::default();
    add_routes(file, tokens, false, &BTreeMap::new(), &mut found);
    Ok(Routes {
        named: found
            .routes
            .into_iter()
            .filter_map(SourceRoute::named)
            .collect(),
        declared: found.declared,
    })
}

/// What [`add_routes`] finds.
#[derive(Default)]
struct Scan {
    /// Every route, in source order.
    routes: Vec<SourceRoute>,
    /// The routes among them that a `routes!` declaration holds.
    declared: Vec<DeclaredRoute>,
}

/// Every route in `tokens`, in source order, whether or not it names an operation. A path written
/// as a constant's name is read from `constants`, which [`add_constants`] fills.
pub(crate) fn all_routes(
    file: &str,
    tokens: TokenStream,
    constants: &BTreeMap<String, String>,
) -> Vec<SourceRoute> {
    let mut found = Scan::default();
    add_routes(file, tokens, false, constants, &mut found);
    found.routes
}

/// Adds each `const NAME: ... = "..."` string in `tokens` to `constants`, at any depth, unless the
/// string is on one of the lines in `skip`.
pub(crate) fn add_constants(
    tokens: TokenStream,
    skip: &[RangeInclusive<usize>],
    constants: &mut BTreeMap<String, String>,
) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        if let TokenTree::Group(group) = token {
            add_constants(group.stream(), skip, constants);
        }
        if !is_ident(Some(token), &["const"]) {
            continue;
        }
        let item = tokens[index + 1..]
            .split(|token| matches!(token, TokenTree::Punct(punct) if punct.as_char() == ';'))
            .next()
            .unwrap_or_default();
        if let [
            TokenTree::Ident(name),
            ..,
            TokenTree::Punct(equals),
            value @ TokenTree::Literal(_),
        ] = item
            && equals.as_char() == '='
            && !skip
                .iter()
                .any(|lines| lines.contains(&value.span().start().line))
            && let Some(value) = literal_name(value.clone().into())
        {
            constants.insert(name.to_string(), value);
        }
    }
}

/// The path that `value` writes as a string, or as the name of a constant in `constants`.
fn path_of(value: &[TokenTree], constants: &BTreeMap<String, String>) -> Option<String> {
    literal_name(value.iter().cloned().collect()).or_else(|| match value.last()? {
        TokenTree::Ident(name) => constants.get(&name.to_string()).cloned(),
        _ => None,
    })
}

/// Whether the group at `index` holds a `routes!` declaration.
fn is_declaration(tokens: &[TokenTree], index: usize) -> bool {
    index >= 2
        && is_punct(tokens.get(index - 1), '!')
        && is_ident(tokens.get(index - 2), &["routes"])
}

/// Adds the routes in `tokens` and in every group nested in them, in source order.
/// Nothing inside a pattern is an expression, so a group in pattern position passes `in_pattern`
/// down to the groups it holds.
fn add_routes(
    file: &str,
    tokens: TokenStream,
    in_pattern: bool,
    constants: &BTreeMap<String, String>,
    found: &mut Scan,
) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        let TokenTree::Group(group) = token else {
            continue;
        };
        if is_declaration(&tokens, index) {
            let declared = declared_routes(file, group.stream(), constants);
            found
                .routes
                .extend(declared.iter().map(DeclaredRoute::route));
            found.declared.extend(declared);
            continue;
        }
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
        add_routes(file, group.stream(), pattern, constants, found);
        if named_route && !pattern {
            let line = tokens[index - 1].span().start().line;
            found
                .routes
                .push(route_literal(file, line, group.stream(), constants));
        }
    }
}

/// Each `#[route]` in `declaration`, the tokens between the braces of `routes! { ... }`. They end in
/// the host, its name in parentheses when it is `Named("...")`, and the group with the enum's
/// variants. A path is any expression, which can hold a
/// comma, so the scan reads the operation from the attribute's end.
fn declared_routes(
    file: &str,
    declaration: TokenStream,
    constants: &BTreeMap<String, String>,
) -> Vec<DeclaredRoute> {
    let declaration: Vec<TokenTree> = declaration.into_iter().collect();
    let ([.., TokenTree::Ident(host), TokenTree::Group(variants)]
    | [
        ..,
        TokenTree::Ident(host),
        TokenTree::Group(_),
        TokenTree::Group(variants),
    ]) = declaration.as_slice()
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for token in variants.stream() {
        let TokenTree::Group(attribute) = token else {
            continue;
        };
        let attribute: Vec<TokenTree> = attribute.stream().into_iter().collect();
        let [TokenTree::Ident(name), TokenTree::Group(arguments)] = attribute.as_slice() else {
            continue;
        };
        let arguments: Vec<TokenTree> = arguments.stream().into_iter().collect();
        let [TokenTree::Ident(method), TokenTree::Punct(_), rest @ ..] = arguments.as_slice()
        else {
            continue;
        };
        if name != "route" {
            continue;
        }
        let (path, operation) = match rest {
            [
                path @ ..,
                TokenTree::Punct(_),
                TokenTree::Ident(_),
                TokenTree::Punct(_),
                operation @ TokenTree::Literal(_),
            ] => (path, literal_name(operation.clone().into())),
            _ => (rest, None),
        };
        found.push(DeclaredRoute {
            method: method.to_string(),
            path: path_of(path, constants),
            any_case: ignores_case(&host.to_string()),
            resource_manager: *host == "ResourceManager",
            file: file.to_owned(),
            line: name.span().start().line,
            operation,
        });
    }
    found
}

/// Whether the server compares the literal text of a path on `host`, a variant of the provider
/// crate's `Host`, without regard to ASCII case, as
/// [Routes](https://github.com/Azure/double/blob/main/docs/providers.md#routes) describes. The task
/// reads routes as source text, so this list repeats the one in the server's
/// `crates/azure-double/src/server/routes.rs`. Change both together.
fn ignores_case(host: &str) -> bool {
    matches!(host, "ResourceManager" | "DevOps")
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

/// The route that the fields of a `Route` literal describe.
fn route_literal(
    file: &str,
    line: usize,
    fields: TokenStream,
    constants: &BTreeMap<String, String>,
) -> SourceRoute {
    let mut route = SourceRoute {
        operation: None,
        method: None,
        path: None,
        any_case: false,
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
                route.operation = match value {
                    [TokenTree::Ident(some), TokenTree::Group(arguments)]
                        if *some == "Some" && arguments.delimiter() == Delimiter::Parenthesis =>
                    {
                        literal_name(arguments.stream())
                    }
                    _ => None,
                };
            }
            "method" => route.method = method_name(value),
            "host" => {
                let host = last_ident();
                route.any_case = host.as_deref().is_some_and(ignores_case);
                route.resource_manager = host.as_deref() == Some("ResourceManager");
            }
            "path" => route.path = path_of(value, constants),
            _ => {}
        }
    }
    route
}

/// Returns each `// covers: <service> <OperationId>` marker in the test source `source`, which
/// `file` names, with the test function it comes before. The operation ID is the rest of the line
/// after the service, because an ID can hold spaces, such as `Pull Requests_Get Pull Request`. A
/// marker that names no service and operation, or that comes before anything but a function with a
/// `#[test]` attribute, is an error.
pub(crate) fn markers_in(file: &str, source: &str) -> Result<Vec<Marker>, String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let Some(rest) = line.trim_start().strip_prefix(MARKER) else {
            continue;
        };
        let at = format!("{file}:{}", index + 1);
        let Some((service, operation)) = rest.trim().split_once(char::is_whitespace) else {
            return Err(format!(
                "{at} has a `{MARKER}` marker without one service and one operation. Write one marker per operation, such as `{MARKER} key-vault GetSecret`."
            ));
        };
        found.push(Marker {
            service: service.to_owned(),
            operation: operation.trim_start().to_owned(),
            file: file.to_owned(),
            line: index + 1,
            test: match test_after(&lines[index + 1..]) {
                Some((name, false)) => name.to_owned(),
                Some((_, true)) => {
                    return Err(format!(
                        "{at} has a `{MARKER}` marker before an ignored test, which a test run skips. Mark a test that runs."
                    ));
                }
                None => {
                    return Err(format!(
                        "{at} has a `{MARKER}` marker that no `#[test]` function follows. Put the marker right before a test."
                    ));
                }
            },
        });
    }
    Ok(found)
}

/// A finding for each `// covers:` marker in `source`, a file outside every `tests` folder, which
/// `file` names. A marker belongs on an HTTP test, so the task doesn't read one there.
pub(crate) fn stray_markers(file: &str, source: &str) -> Vec<String> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim_start().starts_with(MARKER))
        .map(|(index, _)| {
            format!(
                "{file}:{} has a `{MARKER}` marker outside a `tests` folder. Put it on the HTTP test that sends the operation.",
                index + 1
            )
        })
        .collect()
}

/// The name of the test function that `lines` start with, past comments and attributes, if one
/// of those attributes is `#[test]` or ends in `::test]`, and whether an `#[ignore]` attribute
/// skips it.
fn test_after<'s>(lines: &[&'s str]) -> Option<(&'s str, bool)> {
    let mut test = false;
    let mut ignored = false;
    for line in lines {
        let line = line.trim();
        if line.starts_with("#[") {
            test |= line == "#[test]" || line.ends_with("::test]");
            ignored |= line.starts_with("#[ignore");
        } else if let Some(name) = function_name(line) {
            return test.then_some((name, ignored));
        } else if !line.is_empty() && !line.starts_with("//") {
            return None;
        }
    }
    None
}

/// The function name that `line` declares, if it starts a function.
fn function_name(line: &str) -> Option<&str> {
    let line = line.strip_prefix("pub ").unwrap_or(line);
    let line = line.strip_prefix("async ").unwrap_or(line);
    let rest = line.strip_prefix("fn ")?;
    let end = rest.find(|character: char| !(character.is_alphanumeric() || character == '_'))?;
    Some(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operations(source: &str) -> Vec<String> {
        routes_in("crates/arm/src/lib.rs", source)
            .unwrap()
            .named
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

        let found = routes_in("crates/arm/src/lib.rs", source).unwrap().named;

        assert_eq!(
            found,
            [NamedRoute {
                operation: "Subscriptions_List".to_owned(),
                method: Some("GET".to_owned()),
                path: Some("/subscriptions".to_owned()),
                any_case: true,
                resource_manager: true,
                file: "crates/arm/src/lib.rs".to_owned(),
                line: 7,
            }]
        );
    }

    #[test]
    fn a_declared_route_with_an_operation_counts() {
        let source = r#"
            const NAMED: &str = "/items/{name}";
            routes! {
                /// The items.
                #[derive(Debug)]
                enum Items<'a> on ResourceManager {
                    #[route(GET, "/items", operation = "Items_List")]
                    #[route(GET, "/items/", operation = "Items_List")]
                    List = "item-list",
                    #[route(HEAD, "/items/{name}")]
                    Check { name } = "item-check",
                    #[route(PUT, NAMED, operation = "Items_Create")]
                    Create { name } = "item-create",
                }
            }
            azure_double_provider::routes! {
                enum Keys<'a> on KeyVault {
                    #[route(GET, "/keys/{key}", operation = "GetKey")]
                    Get { key } = "get-key",
                }
            }
        "#;
        let route = |operation: &str, method: &str, path: Option<&str>, line| NamedRoute {
            operation: operation.to_owned(),
            method: Some(method.to_owned()),
            path: path.map(str::to_owned),
            any_case: true,
            resource_manager: true,
            file: "crates/arm/src/lib.rs".to_owned(),
            line,
        };

        let found = routes_in("crates/arm/src/lib.rs", source).unwrap().named;

        assert_eq!(
            found,
            [
                route("Items_List", "GET", Some("/items"), 7),
                route("Items_List", "GET", Some("/items/"), 8),
                route("Items_Create", "PUT", None, 12),
                NamedRoute {
                    any_case: false,
                    resource_manager: false,
                    ..route("GetKey", "GET", Some("/keys/{key}"), 18)
                },
            ]
        );
    }

    #[test]
    fn every_declared_route_is_read_with_or_without_an_operation() {
        let source = r#"
            mod inner {
                routes! {
                    enum SignIn<'p> on Authority {
                        #[route(GET, "/{tenant}/authorize")]
                        #[route(POST, "/{tenant}/authorize", operation = "Authorize")]
                        Authorize { tenant } = "authorize",
                        #[route(GET, KEYS)]
                        Keys = "keys",
                    }
                }
            }
            const LITERAL: Route = Route { method: Method::GET, path: "/other" };
        "#;
        let route =
            |method: &str, path: Option<&str>, line, operation: Option<&str>| DeclaredRoute {
                method: method.to_owned(),
                path: path.map(str::to_owned),
                any_case: false,
                resource_manager: false,
                file: "crates/entra/src/routes.rs".to_owned(),
                line,
                operation: operation.map(str::to_owned),
            };

        assert_eq!(
            routes_in("crates/entra/src/routes.rs", source)
                .unwrap()
                .declared,
            [
                route("GET", Some("/{tenant}/authorize"), 5, None),
                route("POST", Some("/{tenant}/authorize"), 6, Some("Authorize")),
                route("GET", None, 8, None),
            ]
        );
    }

    #[test]
    fn a_declaration_on_a_named_host_is_read() {
        let source = r#"routes! {
            enum Table<'p> on Named("table") {
                #[route(GET, "/{account}/Tables", operation = "Table_Query")]
                Query { account } = "query",
                #[route(POST, "/{account}/Tables")]
                Create { account } = "create",
            }
        }"#;

        let Routes { named, declared } = routes_in("crates/storage/src/table.rs", source).unwrap();

        let lines: Vec<usize> = declared.iter().map(|route| route.line).collect();
        assert_eq!(lines, [3, 5]);
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].operation, "Table_Query");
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
            .named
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

    #[test]
    fn a_path_ignores_case_only_on_the_hosts_that_do() {
        for (host, any_case) in [
            ("ResourceManager", true),
            ("DevOps", true),
            ("KeyVault", false),
        ] {
            let source = format!(
                r#"
                    const ROUTE: Route = Route {{ id: "a", host: Host::{host}, method: Method::GET, path: "/items", operation: Some("Items_List") }};
                    routes! {{
                        enum Items on {host} {{
                            #[route(GET, "/items", operation = "Items_List")]
                            List,
                        }}
                    }}
                "#
            );

            let found: Vec<bool> = routes_in("crates/items/src/lib.rs", &source)
                .unwrap()
                .named
                .iter()
                .map(|route| route.any_case)
                .collect();

            assert_eq!(found, [any_case, any_case], "{host}");
        }
    }

    #[test]
    fn a_marker_can_name_an_operation_with_spaces() {
        let source = "// covers: devops  Pull Requests_Get Pull Request \n#[test]\nfn gets() {}\n";

        let found = markers_in("crates/server/tests/devops.rs", source).unwrap();

        assert_eq!(found[0].service, "devops");
        assert_eq!(found[0].operation, "Pull Requests_Get Pull Request");
    }

    #[test]
    fn a_marker_names_its_service_and_the_test_that_follows_it() {
        let source = "/// Reads a secret.\n// covers: key-vault GetSecret\n    // covers: key-vault SetSecret\n#[test]\nfn sets_and_gets() {}\n";

        let found = markers_in("crates/server/tests/vault.rs", source).unwrap();

        let named: Vec<(&str, &str, usize, &str)> = found
            .iter()
            .map(|marker| {
                (
                    marker.service.as_str(),
                    marker.operation.as_str(),
                    marker.line,
                    marker.test.as_str(),
                )
            })
            .collect();
        assert_eq!(
            named,
            [
                ("key-vault", "GetSecret", 2, "sets_and_gets"),
                ("key-vault", "SetSecret", 3, "sets_and_gets"),
            ]
        );
    }

    #[test]
    fn a_marker_without_a_service_or_before_a_helper_is_refused() {
        assert_eq!(
            markers_in("t.rs", "// covers: GetSecret\n#[test]\nfn t() {}\n").unwrap_err(),
            "t.rs:1 has a `// covers:` marker without one service and one operation. Write one marker per operation, such as `// covers: key-vault GetSecret`."
        );
        for source in [
            "// covers: key-vault GetSecret\nfn helper() {}\n",
            "// covers: key-vault GetSecret\nlet x = 1;\n#[test]\nfn t() {}\n",
            "#[test]\nfn t() {}\n// covers: key-vault GetSecret\n",
        ] {
            assert!(
                markers_in("t.rs", source)
                    .unwrap_err()
                    .contains("marker that no `#[test]` function follows"),
                "{source}"
            );
        }
    }

    #[test]
    fn a_marker_before_an_ignored_test_is_refused() {
        let source = "// covers: key-vault GetSecret\n#[test]\n#[ignore = \"slow\"]\nfn t() {}\n";

        assert_eq!(
            markers_in("t.rs", source).unwrap_err(),
            "t.rs:1 has a `// covers:` marker before an ignored test, which a test run skips. Mark a test that runs."
        );
    }

    #[test]
    fn a_marker_outside_a_tests_folder_is_a_finding() {
        let source = "fn f() {}\n    // covers: key-vault GetSecret\n#[test]\nfn t() {}\n";

        assert_eq!(
            stray_markers("crates/vault/src/lib.rs", source),
            [
                "crates/vault/src/lib.rs:2 has a `// covers:` marker outside a `tests` folder. Put it on the HTTP test that sends the operation."
            ]
        );
    }
}
