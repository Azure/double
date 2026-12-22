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
//! can see a management operation finish while a call is held.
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
//! adds the `example` command group, and five management operations that list, show, set, import,
//! and delete items in its own store. In the portal it adds one header action, whose module
//! announces that the provider is installed, so a test can see a provider's addition reach the
//! portal through the extension host.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use azure_double_ambient::ServiceClock;
use azure_double_provider::http::header::{CONTENT_TYPE, HOST, HeaderValue};
use azure_double_provider::http::{Method, StatusCode};
use azure_double_provider::portal_extension::{File, HeaderAction, PortalExtension};
use azure_double_provider::registry::{Built, CLOCK, Declaration};
use azure_double_provider::{
    APP_SERVICE_TOKEN_PATH, BODY_LIMIT, Bytes, Call, CommandGroup, Host, IMDS_TOKEN_PATH, Manage,
    ManagementError, Operation, Provider, Reply, Response, Route, usage_error,
};
use azure_double_state::Store;
use serde_json::{Map, Value, json};

mod items;
mod manage;
mod own_client;
mod stored;
mod token;

const ECHO_WORD: &str = "echo-word";
const ECHO_BODY: &str = "echo-body";
const ECHO_LARGE_BODY: &str = "echo-large-body";
/// The body limit of the route and the management operation that declare a larger one.
const LARGE_BODY_LIMIT: usize = 2 * BODY_LIMIT;
const ITEM_GET: &str = "item-get";
const ITEM_PUT: &str = "item-put";
const ORIGINS: &str = "origins";
/// A Resource Manager route with the path of a resource group, registered as Resource Manager
/// writes it (`resourceGroups`), which answers with the `resourceGroupName` it captured, so a test
/// can see a client's other casing (`resourcegroups`) reach it and the captured name keep its case.
const RESOURCE_GROUP: &str = "resource-group";
/// The same path as a write, which answers as [`RESOURCE_GROUP`] does, so a test can see a write
/// that a provider serves in the Activity Log.
const RESOURCE_GROUP_PUT: &str = "resource-group-put";
const IMDS_TOKEN: &str = "imds-token";
const MANAGED_IDENTITY_IMDS_TOKEN: &str = "managed-identity-imds-token";
const APP_SERVICE_TOKEN: &str = "app-service-token";
const HOST_NAME: &str = "host-name";
const AUTHORITY_HOST_NAME: &str = "authority-host-name";
const GRAPH_HOST_NAME: &str = "graph-host-name";
const AUTHORITY_DISCOVERY: &str = "authority-discovery";
const GRAPH_DISCOVERY: &str = "graph-discovery";
const DISCOVERY: &str = "/{tenant}/discovery/instance";
/// A Resource Manager route that fetches the URL in its `url` query parameter with
/// [`Origins::fetch`] and answers with what it got, as a provider fetches the sign-in authority's
/// signing keys.
const FETCH: &str = "fetch";

const HELP: &str = "\
Usage: azure-double example greet

Prints a greeting. The command exists to test the provider contract.
";

const HELP_COMMAND: &str = "azure-double example --help";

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
        .hosts(&[
            Host::Portal,
            Host::ResourceManager,
            Host::ManagedIdentity,
            Host::KeyVault,
            Host::Authority,
            Host::Graph,
        ])
        .management(&["example"])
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
    fn routes(&self) -> Vec<Route> {
        [
            (
                ECHO_WORD,
                Host::Portal,
                Method::GET,
                "/example/v1.0/echo/{word}",
            ),
            (ECHO_BODY, Host::Portal, Method::POST, "/example/v1.0/echo"),
            (
                ECHO_LARGE_BODY,
                Host::Portal,
                Method::POST,
                "/example/v1.0/large-echo",
            ),
            (ITEM_GET, Host::Portal, Method::GET, "/example/items/{name}"),
            (ITEM_PUT, Host::Portal, Method::PUT, "/example/items/{name}"),
            (
                ORIGINS,
                Host::ResourceManager,
                Method::GET,
                "/example/v1.0/origins",
            ),
            (
                RESOURCE_GROUP,
                Host::ResourceManager,
                Method::GET,
                "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}",
            ),
            (
                IMDS_TOKEN,
                Host::ResourceManager,
                Method::GET,
                IMDS_TOKEN_PATH,
            ),
            (
                MANAGED_IDENTITY_IMDS_TOKEN,
                Host::ManagedIdentity,
                Method::GET,
                IMDS_TOKEN_PATH,
            ),
            (
                APP_SERVICE_TOKEN,
                Host::ManagedIdentity,
                Method::GET,
                APP_SERVICE_TOKEN_PATH,
            ),
            (HOST_NAME, Host::KeyVault, Method::GET, "/example/v1.0/host"),
            (
                AUTHORITY_HOST_NAME,
                Host::Authority,
                Method::GET,
                "/example/v1.0/authority/host",
            ),
            (
                GRAPH_HOST_NAME,
                Host::Graph,
                Method::GET,
                "/example/v1.0/graph/host",
            ),
            (AUTHORITY_DISCOVERY, Host::Authority, Method::GET, DISCOVERY),
            (GRAPH_DISCOVERY, Host::Graph, Method::GET, DISCOVERY),
            (
                FETCH,
                Host::ResourceManager,
                Method::GET,
                "/example/v1.0/fetch",
            ),
        ]
        .into_iter()
        .map(|(id, host, method, path)| Route {
            id,
            host,
            method,
            path,
            operation: None,
        })
        .chain([token::route()])
        .chain([resource_group_put()])
        .chain(stored::routes())
        .chain([own_client::route()])
        .collect()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let body = match call.route {
            ECHO_WORD => {
                let word = call.param("word").expect("the route captures {word}");
                Bytes::copy_from_slice(word.as_bytes())
            }
            ECHO_BODY | ECHO_LARGE_BODY => call.request.body().clone(),
            RESOURCE_GROUP | RESOURCE_GROUP_PUT => {
                let name = call
                    .param("resourceGroupName")
                    .expect("the route captures {resourceGroupName}");
                Bytes::copy_from_slice(name.as_bytes())
            }
            IMDS_TOKEN => Bytes::from_static(b"example token"),
            MANAGED_IDENTITY_IMDS_TOKEN => return imds_token(call, token::now(&self.clock)),
            APP_SERVICE_TOKEN => return app_service_token(call, token::now(&self.clock)),
            token::PROTECTED => return token::protected(call, &self.clock),
            ITEM_GET => return items::get(call),
            ITEM_PUT => return items::put(call),
            HOST_NAME | AUTHORITY_HOST_NAME | GRAPH_HOST_NAME => call
                .request
                .headers()
                .get(HOST)
                .map(|host| Bytes::copy_from_slice(host.as_bytes()))
                .unwrap_or_default(),
            AUTHORITY_DISCOVERY => return discovery("authority", call),
            GRAPH_DISCOVERY => return discovery("graph", call),
            FETCH => return fetch(call),
            own_client::READ => return own_client::read(call),
            stored::CREATE => return stored::create(&self.items, call),
            stored::READ => return stored::read(&self.items, call),
            stored::WAIT => return stored::wait(&self.items, call),
            // ORIGINS, the only other route.
            _ => return origins(call),
        };
        let mut response = Response::new(body);
        response.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        response
    }

    fn body_limit(&self, id: &str) -> usize {
        match id {
            ECHO_LARGE_BODY | manage::IMPORT => LARGE_BODY_LIMIT,
            _ => BODY_LIMIT,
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

/// The write that shares [`RESOURCE_GROUP`]'s path.
fn resource_group_put() -> Route {
    Route {
        id: RESOURCE_GROUP_PUT,
        host: Host::ResourceManager,
        method: Method::PUT,
        path: "/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}",
        operation: None,
    }
}

/// Answers with the origin of each running host, keyed by the host's name.
fn origins(call: &Call<'_>) -> Response {
    let origins: Map<String, Value> = Host::ALL
        .iter()
        .filter_map(|host| {
            Some((
                host.name().to_owned(),
                Value::from(call.origins.get(*host)?),
            ))
        })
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
fn discovery(service: &str, call: &Call<'_>) -> Response {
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
            "tenant": call.param("tenant"),
            "query": call.request.uri().query(),
        }),
    )
}

/// Fetches the URL in the `url` query parameter and answers with the status, `Content-Type`, and
/// body it got, or with `502` and the error's message when it got no response.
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
