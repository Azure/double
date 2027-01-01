//! A provider that exists to test the provider contract. It is never part of a release.
//!
//! On the portal listener it serves two routes under `/example/v1.0`, whose version is a path
//! segment, and two routes under `/example/items`, whose version is the `api-version` query
//! parameter. On the Resource Manager listener it serves `/example/v1.0/origins`, which answers
//! with the origin of every running host, keyed by its name, so a test can see that a route
//! reaches only its own host and that a provider learns where every host is. There too it serves
//! `/example/v1.0/fetch?url=<url>`, which answers with what `Origins::fetch` returns for `url`,
//! so a test can see a provider call another host with no setting of its own, and
//! `/example/v1.0/own-client?url=<url>`, which reads `url` with the provider's own client built
//! on `Origins::tls_client_config`, so a test can see whom that client trusts. Its
//! `/example/v1.0/stored/{name}` routes there create and read items in the store its management
//! operations keep, so a test can change and read its data with calls that run at the same time,
//! and its `/example/v1.0/stored/{name}/wait` route holds a call until the item exists, so a test
//! can see a management operation finish while a call is held. It declares a Resource Manager
//! manifest for the `Contoso.Example/widgets` resource type, with `example-widget` as its default
//! resource, and answers a `PUT` or `GET` of a widget in a resource group with the widget's name.
//! Also on the Resource
//! Manager listener, it serves `/metadata/identity/oauth2/token`, the path of the managed-identity
//! token endpoint of the Azure Instance Metadata Service (IMDS), and answers `example token`, so a
//! test can check that a fault rule answers that path before the route does and that the route
//! answers once the rule's count runs out. On the managed identity listener it serves that IMDS
//! path and App Service's `/MSI/token`, and answers each with a JSON token in the shape its own
//! page's sample response shows, whose `access_token` is `example token`. It stands in for the
//! issuer behind that listener, so a test can see a request reach it and see the listener refuse
//! a request without the IMDS `Metadata` header or the App Service secret before the route runs.
//! On the Key Vault listener it serves `/example/v1.0/host`, on the sign-in authority listener
//! `/example/v1.0/authority/host`, and on the Microsoft Graph listener `/example/v1.0/graph/host`.
//! Each answers with the request's `Host` header, so a test can see that a provider receives the
//! host name a client used. The sign-in authority and Microsoft Graph listeners both serve
//! `/{tenant}/discovery/instance`, the path of MSAL's instance discovery request, and each answers
//! with its own service's name, so a test can see which of the two receives the request. It also
//! has a stream listener that speaks a protocol of its own: it greets each connection with a line
//! that names the host, the TLS server name, and the portal's origin, and then writes back what it
//! reads, so a test can see that a provider gets the connection itself. It also
//! adds the `example` command group, and five management operations that list, show, set, import,
//! and delete items in its own store. In the portal it adds one header action, whose module
//! announces that the provider is installed, so a test can see a provider's addition reach the
//! portal through the extension host.
//!
//! The crate's tests start the `azure-double-example` executable and check each route over HTTP.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::StatusCode;
use azure_double_provider::http::header::{CONTENT_TYPE, HOST, HeaderValue};
use azure_double_provider::portal_extension::{File, HeaderAction, PortalExtension};
use azure_double_provider::registry::{
    Built, CLOCK, Declaration, DefaultResource, Endpoint, Manifest, ManifestType, Protocol,
};
use azure_double_provider::routes::RouteId;
use azure_double_provider::stream::StreamHandler;
use azure_double_provider::{
    BODY_LIMIT, Bytes, Call, CommandGroup, Host, Manage, ManagementError, Operation, Provider,
    Reply, Response, Route, usage_error,
};
use azure_double_state::Store;
use routes::{
    AuthorityRoute, GraphRoute, IdentityRoute, ListenerRoute, ManagerRoute, PortalRoute, VaultRoute,
};
use serde_json::{Map, Value, json};

mod items;
mod manage;
mod own_client;
mod routes;
mod stored;
mod stream;
mod token;

/// The listener that the example declares itself.
const EXAMPLE_LISTENER: Host = Host::Named("example");
/// A listener that speaks no HTTP: [`stream::Echo`] serves it.
const STREAM_LISTENER: Host = Host::Named("exampleStream");
/// The body limit of the route and the management operation that declare a larger one.
const LARGE_BODY_LIMIT: usize = 2 * BODY_LIMIT;

const HELP: &str = "\
Usage: azure-double example greet

Prints a greeting. The command exists to test the provider contract.
";

const HELP_COMMAND: &str = "azure-double example --help";

/// The example's Resource Manager manifest, for the one resource type its routes serve.
const MANIFEST: Manifest = Manifest {
    namespace: "Contoso.Example",
    resource_types: &[ManifestType {
        name: "widgets",
        locations: &["East US", "West US"],
        capabilities: "SupportsTags, SupportsLocation",
    }],
    default_resource: Some(DefaultResource {
        resource_type: "widgets",
        name: "example-widget",
    }),
};

/// The example provider. Its management operations keep their items in its own store, which
/// starts empty.
///
/// Its managed identity tokens and the route that checks them read a service clock. The default
/// has its own clock, which follows the host; [`Example::with_clock`] shares the instance's.
#[derive(Debug, Default)]
pub struct Example {
    items: Store<String>,
    clock: ServiceClock,
}

impl Example {
    /// Registers the example's routes and management operations with the shared service clock.
    #[must_use]
    pub fn declaration() -> Declaration {
        Declaration::new(
            "example",
            "The provider that tests the provider contract.",
            |handles| {
                let clock = handles.require(&CLOCK)?;
                Ok(Built::new().provider(Box::new(Self::with_clock(clock))))
            },
        )
        .needs(&CLOCK)
        .endpoints(&[
            Endpoint {
                host: EXAMPLE_LISTENER,
                label: "Example",
                listener: "example",
                protocol: Protocol::Http,
                port_option: "--example-port",
                origin_option: "--example-origin",
            },
            Endpoint {
                host: STREAM_LISTENER,
                label: "Example stream",
                listener: "example stream",
                protocol: Protocol::Stream { scheme: "example" },
                port_option: "--example-stream-port",
                origin_option: "--example-stream-origin",
            },
        ])
        .hosts(&[
            Host::Portal,
            Host::ResourceManager,
            Host::ManagedIdentity,
            Host::KeyVault,
            Host::Authority,
            Host::Graph,
        ])
        .management(&["example"])
        .manifest(MANIFEST)
    }

    /// Creates the provider with the instance's service clock, so the tokens it issues and the
    /// lifetimes it checks follow `azure-double time`.
    #[must_use]
    pub fn with_clock(clock: ServiceClock) -> Self {
        Self {
            items: Store::new(),
            clock,
        }
    }
}

impl Provider for Example {
    fn stream_handler(&self, host: Host) -> Option<Arc<dyn StreamHandler>> {
        (host == STREAM_LISTENER).then(|| Arc::new(stream::Echo) as Arc<dyn StreamHandler>)
    }

    fn routes(&self) -> Vec<Route> {
        [
            PortalRoute::routes(),
            ManagerRoute::routes(),
            IdentityRoute::routes(),
            VaultRoute::routes(),
            AuthorityRoute::routes(),
            GraphRoute::routes(),
            ListenerRoute::routes(),
        ]
        .concat()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        if let Some(route) = PortalRoute::of(call) {
            return match route {
                PortalRoute::EchoWord { word } => text(word.to_owned()),
                PortalRoute::EchoBody | PortalRoute::EchoLargeBody => {
                    text(call.request.body().clone())
                }
                PortalRoute::ItemGet { name } => items::get(name, call),
                PortalRoute::ItemPut { name } => items::put(name, call),
            };
        }
        if let Some(route) = ManagerRoute::of(call) {
            return match route {
                ManagerRoute::Origins => origins(call),
                ManagerRoute::ResourceGroup {
                    resourceGroupName, ..
                }
                | ManagerRoute::ResourceGroupPut {
                    resourceGroupName, ..
                } => text(resourceGroupName.to_owned()),
                ManagerRoute::ImdsToken => text("example token"),
                ManagerRoute::Fetch => fetch(call),
                ManagerRoute::OwnClient => own_client::read(call),
                ManagerRoute::StoredCreate { name } => stored::create(&self.items, name, call),
                ManagerRoute::StoredRead { name } => stored::read(&self.items, name),
                ManagerRoute::StoredWait { name } => stored::wait(&self.items, name),
                ManagerRoute::WidgetPut { widgetName, .. }
                | ManagerRoute::WidgetGet { widgetName, .. } => text(widgetName.to_owned()),
            };
        }
        if let Some(route) = IdentityRoute::of(call) {
            let now = token::now(&self.clock);
            return match route {
                IdentityRoute::ImdsToken => imds_token(call, now),
                IdentityRoute::AppServiceToken => app_service_token(call, now),
            };
        }
        if let Some(route) = VaultRoute::of(call) {
            return match route {
                VaultRoute::HostName => host_name(call),
            };
        }
        if let Some(route) = AuthorityRoute::of(call) {
            return match route {
                AuthorityRoute::HostName => host_name(call),
                AuthorityRoute::Discovery { tenant } => discovery("authority", tenant, call),
            };
        }
        if let Some(route) = ListenerRoute::of(call) {
            return match route {
                ListenerRoute::Listener => text("example"),
            };
        }
        match GraphRoute::of(call).expect("one of the example's routes") {
            GraphRoute::HostName => host_name(call),
            GraphRoute::Discovery { tenant } => discovery("graph", tenant, call),
            GraphRoute::Protected => token::protected(call, &self.clock),
        }
    }

    fn body_limit(&self, route: RouteId) -> usize {
        if route == PortalRoute::EchoLargeBody.id() {
            LARGE_BODY_LIMIT
        } else {
            BODY_LIMIT
        }
    }

    fn operation_body_limit(&self, operation: &str) -> usize {
        if operation == manage::IMPORT {
            LARGE_BODY_LIMIT
        } else {
            BODY_LIMIT
        }
    }

    fn command_group(&self) -> Option<CommandGroup> {
        Some(CommandGroup {
            name: "example",
            summary: "Exercise the provider contract.",
            run,
        })
    }

    fn management(&self) -> Vec<Operation> {
        manage::operations()
    }

    fn portal(&self) -> Option<(&'static str, PortalExtension)> {
        const FILES: &[File] = &[File::new(
            "header.js",
            include_bytes!("../portal/header.js"),
        )];
        Some((
            "example",
            PortalExtension {
                title: "Example",
                summary: "The provider that tests the provider contract.",
                resource_views: &[],
                header: Some(HeaderAction {
                    id: "about",
                    label: "Example provider",
                    module: "header.js",
                }),
                pages: &[],
                search: &[],
                files: FILES,
            },
        ))
    }

    /// Importing only creates items, so it keeps no version worth sending back in `If-Match`.
    fn unversioned_operations(&self) -> &'static [&'static str] {
        &[manage::IMPORT]
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        manage::run(&self.items, call)
    }
}

/// Answers `200` with `body` as plain text.
fn text(body: impl Into<Bytes>) -> Response {
    let mut response = Response::new(body.into());
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

/// Answers with the request's `Host` header, the host name that the client used.
fn host_name(call: &Call<'_>) -> Response {
    let host = call.request.headers().get(HOST);
    text(host.map_or_else(Bytes::new, |host| Bytes::copy_from_slice(host.as_bytes())))
}

/// Answers with the origin of each running host, keyed by the host's name.
fn origins(call: &Call<'_>) -> Response {
    let origins: Map<String, Value> = call
        .origins
        .iter()
        .map(|(host, origin)| (host.name().to_owned(), Value::from(origin)))
        .collect();
    items::json_response(StatusCode::OK, &Value::Object(origins))
}

/// The client ID that the example App Service token names: the placeholder in App Service's
/// sample response.
const EXAMPLE_CLIENT_ID: &str = "00001111-aaaa-2222-bbbb-3333cccc4444";

/// Answers an IMDS token request issued at service time `now` with the fields of the virtual
/// machine page's sample response, the times as strings of seconds and `resource` as the
/// request's `resource` parameter:
/// <https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http>.
fn imds_token(call: &Call<'_>, now: u64) -> Response {
    let resource = query_param(call, "resource");
    items::json_response(
        StatusCode::OK,
        &json!({
            "access_token": token::issue(&resource, now),
            "refresh_token": "",
            "expires_in": token::LIFETIME.to_string(),
            "expires_on": (now + token::LIFETIME).to_string(),
            "not_before": now.to_string(),
            "resource": resource,
            "token_type": "Bearer",
        }),
    )
}

/// Answers an App Service token request issued at service time `now` with the fields of App
/// Service's sample response, `expires_on` as a string of seconds and `resource` as the request's
/// `resource` parameter:
/// <https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#connect-to-azure-services-in-app-code>.
fn app_service_token(call: &Call<'_>, now: u64) -> Response {
    let resource = query_param(call, "resource");
    items::json_response(
        StatusCode::OK,
        &json!({
            "access_token": token::issue(&resource, now),
            "expires_on": (now + token::LIFETIME).to_string(),
            "resource": resource,
            "token_type": "Bearer",
            "client_id": EXAMPLE_CLIENT_ID,
        }),
    )
}

/// The first value of the query parameter `name`, percent-decoded with `+` as a space, or an
/// empty string when the request has none.
fn query_param(call: &Call<'_>, name: &str) -> String {
    call.request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| percent_decode(value))
        .unwrap_or_default()
}

/// Decodes `%XX` escapes and `+`, keeping any malformed escape as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let escaped = bytes
            .get(index + 1..index + 3)
            .filter(|_| byte == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, escaped) {
            (_, Some(value)) => {
                decoded.push(value);
                index += 3;
            }
            (b'+', None) => {
                decoded.push(b' ');
                index += 1;
            }
            (_, None) => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Answers an instance discovery request with the name of the service that received it, and the
/// host, tenant, and query string it received.
fn discovery(service: &str, tenant: &str, call: &Call<'_>) -> Response {
    let host = call
        .request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok());
    items::json_response(
        StatusCode::OK,
        &json!({
            "service": service,
            "host": host,
            "tenant": tenant,
            "query": call.request.uri().query(),
        }),
    )
}

/// Fetches the URL in the `url` query parameter with [`Origins::fetch`], as a provider fetches the
/// sign-in authority's signing keys. Answers with the status, `Content-Type`, and body it got, or
/// with `502` and the error's message when it got no response.
///
/// [`Origins::fetch`]: azure_double_provider::Origins::fetch
fn fetch(call: &Call<'_>) -> Response {
    let (status, content_type, body) = match call.origins.fetch(&query_param(call, "url")) {
        Ok(fetched) => {
            let content_type = fetched.headers().get(CONTENT_TYPE).cloned();
            (fetched.status(), content_type, fetched.into_body())
        }
        Err(error) => (
            StatusCode::BAD_GATEWAY,
            Some(HeaderValue::from_static("text/plain; charset=utf-8")),
            Bytes::from(error.to_string()),
        ),
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    if let Some(content_type) = content_type {
        response.headers_mut().insert(CONTENT_TYPE, content_type);
    }
    response
}

fn run(args: &[OsString]) -> io::Result<ExitCode> {
    let text = match args {
        [] => HELP,
        [flag] if flag == "--help" => HELP,
        [command] if command == "greet" => "Hello from the example provider.\n",
        [first, ..] => {
            return usage_error("Unknown example command or option", first, HELP_COMMAND);
        }
    };
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}
