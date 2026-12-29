//! Matches a request's method and path to one of the path templates declared for it, with
//! Microsoft's `routerama` router.
//!
//! The providers' routes and the management operations each declare a list of templates, which
//! Azure Double reads while it starts. Routerama generates a resolver from an enum and takes the
//! names of a template's captures from the enum's fields, so it can't know the names that a
//! declared template gives its own captures. A [`Router`] therefore registers a template without
//! those names. After Routerama picks a template, the router reads the captured values from the
//! path by their position in the declared template.
//!
//! When several templates match a request, the first declared one answers. Routerama would pick
//! the one with literal text, whatever the order, so a [`Router`] keeps templates that can match
//! the same request in separate resolvers and asks those in declaration order.

use std::borrow::Cow;
use std::collections::BTreeMap;

use azure_double_provider::http::Method;
use routerama::{HttpMethod, RouteTable as _, resolver};

/// The method of the template that each [`Shape`] registers for itself. No declared template has
/// it, so a request with this method matches none.
const NO_METHOD: &str = "NONE";

/// The names under which a [`Router`] registers the captures that have literal text next to them
/// in their segment, as in `items(key={key})`, in template order.
const NAMES: [&str; 2] = ["first", "second"];

/// The ways a declared template is registered. A capture that is a whole segment is registered as
/// `*`, which has no name. Routerama needs a name for any other capture, one variant for each set
/// of names, and at least one template for each variant.
#[resolver(name = Resolver)]
enum Shape {
    Unnamed,
    One { first: String },
    Two { first: String, second: String },
}

/// The templates that one host, or the management API, declares.
pub(crate) struct Router {
    /// The declared templates, in declaration order.
    templates: Vec<&'static str>,
    /// Each method that a template has.
    methods: Vec<Method>,
    /// Whether literal text matches in any ASCII case.
    any_case: bool,
    /// Match a path that doesn't end in `/`, and `/` itself.
    tables: Vec<Table>,
    /// Match a path that ends in `/`, without that `/`, because Routerama refuses a template that
    /// ends in one.
    slash_tables: Vec<Table>,
}

/// What a request's method and path select.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Match<'p> {
    /// The template at `index` in the declared list matches. `captured` holds its values in
    /// template order, in their own case and still percent-encoded.
    Template {
        index: usize,
        captured: Vec<(&'static str, &'p str)>,
    },
    /// Templates match the path, but only for other methods. The indexes are in declaration order.
    OtherMethods(Vec<usize>),
    /// No template matches the path.
    Nothing,
}

impl Router {
    /// Registers `templates`, the method and path template of each declared entry. With
    /// `any_case`, literal text matches in any ASCII case. When several entries match a request,
    /// the first one answers.
    ///
    /// # Errors
    ///
    /// Returns a message that names the template that Routerama can't match.
    pub(crate) fn new(
        templates: impl IntoIterator<Item = (Method, &'static str)>,
        any_case: bool,
    ) -> Result<Self, String> {
        let (methods, templates): (Vec<_>, Vec<_>) = templates.into_iter().unzip();
        let mut plain = Vec::new();
        let mut slash = Vec::new();
        for (index, (method, template)) in methods.iter().zip(&templates).enumerate() {
            let (registered, ends_in_slash) = register(template, any_case)?;
            let lists = if ends_in_slash {
                &mut slash
            } else {
                &mut plain
            };
            place(lists, (method, registered, index));
        }
        let mut distinct: Vec<Method> = Vec::new();
        for method in &methods {
            if !distinct.contains(method) {
                distinct.push(method.clone());
            }
        }
        let build = |lists: Vec<Vec<Entry<'_>>>| {
            let tables: Result<Vec<_>, _> = lists.into_iter().map(Table::new).collect();
            tables.map_err(|problem| refusal(&templates, any_case, problem))
        };
        Ok(Self {
            tables: build(plain)?,
            slash_tables: build(slash)?,
            methods: distinct,
            templates,
            any_case,
        })
    }

    /// Finds the template for `method` and `path`.
    pub(crate) fn find<'p>(&self, method: &Method, path: &'p str) -> Match<'p> {
        // Routerama reads a path without its first `/` as if it had one.
        if !path.starts_with('/') {
            return Match::Nothing;
        }
        let (tables, matched) = match path.strip_suffix('/') {
            Some(rest) if !rest.is_empty() => (&self.slash_tables, rest),
            _ => (&self.tables, path),
        };
        let matched = comparable(matched, self.any_case);
        if let Some(index) = matches(tables, method, &matched).next() {
            return Match::Template {
                index,
                captured: captured(self.templates[index], path),
            };
        }
        let mut others: Vec<usize> = self
            .methods
            .iter()
            .filter(|other| *other != method)
            .flat_map(|other| matches(tables, other, &matched))
            .collect();
        if others.is_empty() {
            return Match::Nothing;
        }
        others.sort_unstable();
        Match::OtherMethods(others)
    }
}

/// The index of every declared template that matches `method` and `path`, in declaration order.
fn matches(tables: &[Table], method: &Method, path: &str) -> impl Iterator<Item = usize> {
    tables
        .iter()
        .filter_map(move |table| table.find(method, path))
}

/// A method, a registered template, and the index of its declared template.
type Entry<'t> = (&'t Method, String, usize);

/// Adds `entry` to the list after the last one that holds a template it overlaps. A request then
/// matches at most one template in each list, and the lists have its templates in declaration
/// order. Two operations that differ only by query overlap too: the first one answers for both,
/// and its handler reads the query.
fn place<'t>(lists: &mut Vec<Vec<Entry<'t>>>, entry: Entry<'t>) {
    let (method, template, _) = &entry;
    let overlaps = |(other_method, other, _): &Entry<'t>| {
        other_method == method && templates_overlap(other, template)
    };
    let last = lists.iter().rposition(|list| list.iter().any(overlaps));
    let next = last.map_or(0, |last| last + 1);
    if next == lists.len() {
        lists.push(Vec::new());
    }
    lists[next].push(entry);
}

/// Whether one path can match both templates, each as it was declared or as it is registered. A
/// segment that holds a capture counts as matching any other, even when the literal text next to
/// the capture rules that out. In a [`Router`], that only adds lists.
pub(crate) fn templates_overlap(first: &str, second: &str) -> bool {
    let captures = |segment: &str| segment == "*" || segment.contains('{');
    first.split('/').count() == second.split('/').count()
        && first
            .split('/')
            .zip(second.split('/'))
            .all(|(one, other)| one == other || captures(one) || captures(other))
}

/// Routerama's resolver for templates that don't overlap.
struct Table {
    resolver: Resolver,
    /// The index of the declared template for each registered template and method.
    declared: BTreeMap<String, Vec<(Method, usize)>>,
}

impl Table {
    fn new(entries: Vec<Entry<'_>>) -> Result<Self, String> {
        let refused = |error: routerama::ConfigurationError| error.to_string();
        let no_method = HttpMethod::custom(NO_METHOD).map_err(refused)?;
        let mut builder = Shape::builder()
            .add_unnamed(no_method.clone(), "/")
            .add_one(no_method.clone(), "/({first})")
            .add_two(no_method, "/({first})/({second})");
        let mut declared: BTreeMap<String, Vec<(Method, usize)>> = BTreeMap::new();
        for (method, template, index) in entries {
            let name = HttpMethod::custom(method.as_str()).map_err(refused)?;
            builder = match template.matches('{').count() {
                0 => builder.add_unnamed(name, &template),
                1 => builder.add_one(name, &template),
                _ => builder.add_two(name, &template),
            };
            declared
                .entry(template)
                .or_default()
                .push((method.clone(), index));
        }
        Ok(Self {
            resolver: builder.build().map_err(refused)?,
            declared,
        })
    }

    /// The index of the declared template that matches `method` and `path`.
    fn find(&self, method: &Method, path: &str) -> Option<usize> {
        let hit = self.resolver.match_route(method.as_str(), path)?;
        self.declared
            .get(hit.template().as_str())?
            .iter()
            .find(|(declared, _)| declared == method)
            .map(|(_, index)| *index)
    }
}

/// Rewrites a declared template the way Routerama takes it, without its final `/`, and reports
/// whether it had one.
fn register(template: &'static str, any_case: bool) -> Result<(String, bool), String> {
    // Without its final `/`, the path `//` is `/`, which Routerama accepts.
    if template.contains("//") {
        return Err(unmatchable(template));
    }
    let (path, ends_in_slash) = match template.strip_suffix('/') {
        Some(path) if !path.is_empty() => (path, true),
        _ => (template, false),
    };
    let mut names = NAMES.iter();
    let mut segments = Vec::new();
    for segment in path.split('/') {
        segments.push(match split_capture(segment) {
            None => comparable(segment, any_case).into_owned(),
            Some(("", _, "")) => "*".to_owned(),
            Some((before, _, after)) => {
                let name = names.next().ok_or_else(|| {
                    format!(
                        "The path '{template}' has more than two captures with literal text next to them, which the router can't match. Write the others as whole segments."
                    )
                })?;
                let before = comparable(before, any_case);
                let after = comparable(after, any_case);
                format!("{before}{{{name}}}{after}")
            }
        });
    }
    Ok((segments.join("/"), ends_in_slash))
}

/// The message for `templates` that Routerama refuses with the message `problem`. That message
/// shows the registered form of a template, so this one names the first declared template that
/// Routerama also refuses alone. It stays `problem` when Routerama refuses none of them alone.
fn refusal(templates: &[&'static str], any_case: bool, problem: String) -> String {
    let refused = templates.iter().find(|template| {
        register(template, any_case)
            .and_then(|(registered, _)| Table::new(vec![(&Method::GET, registered, 0)]))
            .is_err()
    });
    refused.map_or(problem, |template| unmatchable(template))
}

/// The message for a declared template that the router can't match.
fn unmatchable(template: &str) -> String {
    format!(
        "The router can't match the path '{template}'. A path starts with '/', has no '//', holds only characters that a URL path allows, and has at most one capture in a segment."
    )
}

/// Rewrites a request path, or a template's literal text, as the text that Routerama compares.
/// With `any_case`, it's lowercase. Routerama gives `:` and `*` a meaning of their own, so each of
/// them becomes a letter between two `~`, and so does `~` itself. One text starts or ends with
/// another exactly when their rewritten forms do.
fn comparable(text: &str, any_case: bool) -> Cow<'_, str> {
    let text = if any_case {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    };
    if !text.contains(['~', ':', '*']) {
        return text;
    }
    let rewritten = text.replace('~', "~t~");
    Cow::Owned(rewritten.replace(':', "~c~").replace('*', "~s~"))
}

/// Reads the values of the captures in `template` from `path`, which matches it.
fn captured<'p>(template: &'static str, path: &'p str) -> Vec<(&'static str, &'p str)> {
    template
        .split('/')
        .zip(path.split('/'))
        .filter_map(|(pattern, segment)| {
            let (before, name, after) = split_capture(pattern)?;
            let value = segment.get(before.len()..segment.len() - after.len())?;
            Some((name, value))
        })
        .collect()
}

/// Splits a template segment that holds a capture, such as `items(key={key})`, into the literal
/// text before it, the capture's name, and the literal text after it.
fn split_capture(pattern: &'static str) -> Option<(&'static str, &'static str, &'static str)> {
    let (before, rest) = pattern.split_once('{')?;
    let (name, after) = rest.split_once('}')?;
    Some((before, name, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A router whose literal text matches only its own case.
    fn router<const N: usize>(templates: [(Method, &'static str); N]) -> Router {
        Router::new(templates, false).expect("the router takes every template")
    }

    fn found<'p>(index: usize, captured: &[(&'static str, &'p str)]) -> Match<'p> {
        Match::Template {
            index,
            captured: captured.to_vec(),
        }
    }

    #[test]
    fn a_capture_takes_one_segment_that_isnt_empty_as_it_was_sent() {
        let router = router([(Method::PUT, "/example/things/{name}")]);
        let find = |path| router.find(&Method::PUT, path);

        assert_eq!(
            find("/example/things/a%20b"),
            found(0, &[("name", "a%20b")])
        );
        assert_eq!(find("/example/things/"), Match::Nothing);
        assert_eq!(find("/example/things"), Match::Nothing);
        assert_eq!(find("/example/things/a/b"), Match::Nothing);
        assert_eq!(find("example/things/a"), Match::Nothing);
    }

    #[test]
    fn a_capture_inside_a_segment_takes_the_text_between_its_literals() {
        let router = router([(Method::GET, "/v1.0/items(key={key})")]);
        let find = |path| router.find(&Method::GET, path);

        assert_eq!(find("/v1.0/items(key='a')"), found(0, &[("key", "'a'")]));
        assert_eq!(find("/v1.0/items(key=)"), Match::Nothing);
        assert_eq!(find("/v1.0/items(KEY='a')"), Match::Nothing);
        assert_eq!(find("/v1.0/items(key='a'"), Match::Nothing);
        assert_eq!(find("/v1.0/items"), Match::Nothing);
    }

    #[test]
    fn each_capture_gets_the_name_that_its_template_gives_it() {
        let router = router([(Method::GET, "/apps(id={app})/{kind}/keys(name={key})")]);

        assert_eq!(
            router.find(&Method::GET, "/apps(id='a')/secret/keys(name='b')"),
            found(0, &[("app", "'a'"), ("kind", "secret"), ("key", "'b'")])
        );
    }

    /// The order alone decides, even when a later template has more literal text.
    #[test]
    fn the_first_declared_template_that_matches_answers() {
        let [group, exact, start, name] = [
            "/{group}/ab",
            "/things/ab",
            "/things/a{rest}",
            "/things/{name}",
        ];
        for (declared, path, expected) in [
            ([group, exact, start, name], "/things/ab", group),
            ([exact, start, name, group], "/things/ab", exact),
            ([start, name, group, exact], "/things/ab", start),
            ([name, group, exact, start], "/things/ab", name),
            ([exact, start, name, group], "/things/abc", start),
            ([name, group, exact, start], "/things/abc", name),
            ([name, group, exact, start], "/others/ab", group),
        ] {
            let router = router(declared.map(|template| (Method::GET, template)));
            let Match::Template { index, .. } = router.find(&Method::GET, path) else {
                panic!("no template matches {path}");
            };
            assert_eq!(declared[index], expected, "{declared:?} {path}");
        }
    }

    /// A secret can have the name `restore`, although `POST /secrets/restore` restores a backup.
    #[test]
    fn a_literal_for_another_method_leaves_the_segment_to_a_capture() {
        let router = router([
            (Method::POST, "/secrets/restore"),
            (Method::GET, "/secrets/{name}"),
        ]);
        let find = |method| router.find(&method, "/secrets/restore");

        assert_eq!(find(Method::POST), found(0, &[]));
        assert_eq!(find(Method::GET), found(1, &[("name", "restore")]));
        assert_eq!(find(Method::HEAD), Match::OtherMethods(vec![0, 1]));
    }

    #[test]
    fn the_first_of_two_templates_for_the_same_requests_answers() {
        let router = router([
            (Method::PUT, "/{account}/{queue}"),
            (Method::PUT, "/{account}/{name}"),
            (Method::GET, "/{account}/{queue}"),
        ]);
        let find = |method| router.find(&method, "/a/b");

        assert_eq!(
            find(Method::PUT),
            found(0, &[("account", "a"), ("queue", "b")])
        );
        assert_eq!(find(Method::DELETE), Match::OtherMethods(vec![0, 1, 2]));
    }

    #[test]
    fn a_final_slash_is_part_of_the_match() {
        let router = router([
            (Method::GET, "/"),
            (Method::GET, "/{name}"),
            (Method::GET, "/{name}/"),
        ]);
        let find = |path| router.find(&Method::GET, path);

        assert_eq!(find("/"), found(0, &[]));
        assert_eq!(find("/a"), found(1, &[("name", "a")]));
        assert_eq!(find("/a/"), found(2, &[("name", "a")]));
        assert_eq!(find("//"), Match::Nothing);
        assert_eq!(find("/a//"), Match::Nothing);
    }

    #[test]
    fn an_error_names_the_template_that_cannot_match_as_it_was_declared() {
        let templates = ["/things/{name}", "/things/{name}/A b/"];
        let refused = Router::new(templates.map(|path| (Method::GET, path)), true).map(drop);

        let problem = refused.expect_err("a request path can't hold a space");
        assert!(problem.contains("'/things/{name}/A b/'"), "{problem}");
    }

    #[test]
    fn a_colon_a_star_and_a_tilde_match_only_themselves() {
        let router = router([
            (Method::POST, "/jobs/{name}:cancel"),
            (Method::POST, "/jobs/*"),
            (Method::POST, "/jobs/{name}"),
            (Method::POST, "/{name}~"),
        ]);
        let find = |path| router.find(&Method::POST, path);

        assert_eq!(find("/jobs/a:cancel"), found(0, &[("name", "a")]));
        assert_eq!(find("/jobs/*"), found(1, &[]));
        assert_eq!(find("/jobs/a:b"), found(2, &[("name", "a:b")]));
        assert_eq!(
            find("/jobs/a%3Acancel"),
            found(2, &[("name", "a%3Acancel")])
        );
        assert_eq!(find("/a~"), found(3, &[("name", "a")]));
        assert_eq!(find("/a:"), Match::Nothing);
    }
}
