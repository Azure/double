//! The [`routes!`](crate::routes!) macro, which declares a provider's routes as an enum.

/// Declares a provider's routes on one host as an enum with a variant for each route.
///
/// The macro writes the enum and three functions on it. `routes()` returns the list for
/// [`Provider::routes`](crate::Provider::routes). `of(call)` returns the variant of the route that
/// the server matched, or `None` for a route outside the enum. `id()` returns a variant's
/// [`Route::id`](crate::Route::id), such as for
/// [`Provider::body_limit`](crate::Provider::body_limit). Write each `match` on the enum without a
/// `_` branch, so the provider doesn't compile while a route has no handler.
///
/// The word after `on` is a variant of [`Host`](crate::Host), such as `Graph`, or
/// `Named("example")` for a listener that the provider declares. Each `#[route]` gives a method and a
/// path that the variant answers, and the text after `=` is their [`Route::id`](crate::Route::id).
/// `operation = "Items_Get"` after the path is the [`Route::operation`](crate::Route::operation).
/// A variant's fields are the captures of its path, in the order of the path, and hold the text
/// that the client sent. A capture's name is therefore a Rust identifier, such as
/// `resourceGroupName`. An enum whose paths capture nothing takes no lifetime, as in
/// `enum Health on Graph`.
///
/// ```
/// use azure_double_provider::http::StatusCode;
/// use azure_double_provider::serde_json::json;
/// use azure_double_provider::{Call, Provider, Response, Route, response, routes};
///
/// routes! {
///     /// A request for items.
///     enum Items<'a> on Graph {
///         #[route(GET, "/items")]
///         List = "item-list",
///         #[route(GET, "/items/{name}")]
///         Get { name } = "item-get",
///     }
/// }
///
/// struct Service;
///
/// impl Provider for Service {
///     fn routes(&self) -> Vec<Route> {
///         Items::routes()
///     }
///
///     fn handle(&self, call: &Call<'_>) -> Response {
///         match Items::of(call).expect("one of the routes") {
///             Items::List => response::json(StatusCode::OK, &json!({"value": []})),
///             Items::Get { name } => response::json(StatusCode::OK, &json!({"name": name})),
///         }
///     }
/// }
/// ```
///
/// The declaration doesn't compile when a variant's fields differ from the captures of its path:
///
/// ```compile_fail
/// azure_double_provider::routes! {
///     enum Items<'a> on Graph {
///         #[route(GET, "/items/{name}")]
///         Get { id } = "item-get",
///     }
/// }
/// ```
///
/// It doesn't compile when two variants have one ID:
///
/// ```compile_fail
/// azure_double_provider::routes! {
///     enum Items<'a> on Graph {
///         #[route(GET, "/items/{name}")]
///         Get { name } = "item",
///         #[route(PUT, "/items/{name}")]
///         Put { name } = "item",
///     }
/// }
/// ```
#[macro_export]
macro_rules! routes {
    (
        @enum [$($generics:tt)*] $life:lifetime on [$host:expr]
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[route($method:ident, $path:expr $(, operation = $operation:literal)?)])+
                $variant:ident $({ $($field:ident),+ $(,)? })? = $id:literal,
            )+
        }
    ) => {
        $(#[$meta])*
        #[allow(non_snake_case, reason = "a field has the name of its capture")]
        $vis enum $name $($generics)* {
            $($variant $({ $($field: &$life str),+ })?,)+
        }

        $(
            const _: () = assert!(
                $crate::routes::captures(&[$($path),+], &[$($(stringify!($field)),+)?]),
                concat!("the fields of `", stringify!($variant), "` differ from the captures of its path")
            );
        )+

        impl $($generics)* $name $($generics)* {
            /// The routes, in the order of their declaration.
            #[must_use]
            $vis fn routes() -> Vec<$crate::Route> {
                vec![$($(
                    $crate::Route {
                        id: $id,
                        host: $host,
                        method: $crate::http::Method::$method,
                        path: $path,
                        operation: None$(.or(Some($operation)))?,
                    },
                )+)+]
            }

            /// The route that `call` matched, or `None` when it isn't one of these.
            #[must_use]
            #[deny(unreachable_patterns, reason = "each variant has its own ID")]
            $vis fn of(call: &$crate::Call<$life>) -> Option<Self> {
                match call.route {
                    $($id => Some(Self::$variant $({ $($field: call.param(stringify!($field))?),+ })?),)+
                    _ => None,
                }
            }

            /// The ID of this route.
            #[must_use]
            $vis const fn id(&self) -> &'static str {
                match self {
                    $(Self::$variant { .. } => $id,)+
                }
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident<$life:lifetime> on $host:ident $(($listener:literal))? { $($routes:tt)+ }
    ) => {
        $crate::routes! {
            @enum [<$life>] $life on [$crate::Host::$host $(($listener))?]
            $(#[$meta])*
            $vis enum $name { $($routes)+ }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident on $host:ident $(($listener:literal))? { $($routes:tt)+ }
    ) => {
        $crate::routes! {
            @enum [] '_ on [$crate::Host::$host $(($listener))?]
            $(#[$meta])*
            $vis enum $name { $($routes)+ }
        }
    };
}

/// Whether each of `paths` captures `names`, in that order.
///
/// [`routes!`](crate::routes!) checks each variant's fields with it when a provider compiles.
#[must_use]
pub const fn captures(mut paths: &[&str], names: &[&str]) -> bool {
    while let [path, others @ ..] = paths {
        if !path_captures(path.as_bytes(), names) {
            return false;
        }
        paths = others;
    }
    true
}

const fn path_captures(mut path: &[u8], mut names: &[&str]) -> bool {
    while let [byte, rest @ ..] = path {
        if *byte == b'{' {
            let [name, others @ ..] = names else {
                return false;
            };
            if !starts_with_name(rest, name.as_bytes()) {
                return false;
            }
            names = others;
        }
        path = rest;
    }
    names.is_empty()
}

/// Whether `capture`, the text after a `{`, starts with `name` and its `}`.
const fn starts_with_name(mut capture: &[u8], mut name: &[u8]) -> bool {
    while let ([byte, rest @ ..], [expected, others @ ..]) = (capture, name)
        && *byte == *expected
    {
        (capture, name) = (rest, others);
    }
    name.is_empty() && matches!(capture, [b'}', ..])
}
