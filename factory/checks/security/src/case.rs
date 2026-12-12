//! The case file format. Each case is a sequence of requests to a freshly started package and the
//! response each request must get, with the source that establishes those responses.

use factory_schemas::Source;
use serde::{Deserialize, Serialize};

/// The property a case checks.
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Requests without a valid credential are rejected.
    Authentication,
    /// A caller can do only what its role allows.
    Authorization,
    /// One tenant can't read or change another tenant's state.
    TenantIsolation,
}

/// One case file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// What the case shows, in one sentence.
    pub description: String,
    /// The property the case checks.
    pub kind: Kind,
    /// The documentation, API contract, or client source that establishes the expected responses.
    pub source: Source,
    /// The requests, sent in order to one running package.
    pub steps: Vec<Step>,
}

/// One request and the response it must get.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The request to send.
    pub request: Request,
    /// The response the package must return.
    pub response: Expected,
}

/// An HTTP request. The path is joined to the path of the package's URL.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The HTTP method, such as `GET` or `PUT`.
    pub method: String,
    /// The request path, starting with `/`.
    pub path: String,
    /// The bearer token to send, or none for an anonymous request.
    #[serde(default)]
    pub token: Option<String>,
    /// The request body, or none for an empty body.
    #[serde(default)]
    pub body: Option<String>,
}

/// The response a request must get. A missing body isn't compared.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// The HTTP status code.
    pub status: u16,
    /// The exact response body.
    #[serde(default)]
    pub body: Option<String>,
}
