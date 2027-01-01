//! The wire format of the data plane: its empty answers, its errors, and the query parameters and
//! headers that an operation takes.

use azure_double_provider::http::StatusCode;
use azure_double_provider::{Bytes, Call, Response, form, response};
use serde_json::json;

use crate::routes::SearchRoute;

/// The one API version the provider serves: the version of the pinned `search.json`, which
/// `Azure.Search.Documents` 12.1.0 sends by default (`SearchClientOptions.LatestVersion`).
pub(crate) const API_VERSION: &str = "2026-10-01";

/// The headers of the pinned `search.json` that change an answer in a way the provider doesn't
/// emulate.
const UNMODELED_HEADERS: [&str; 4] = [
    "if-match",
    "if-none-match",
    "x-ms-query-source-authorization",
    "x-ms-enable-elevated-read",
];

/// Why a request gets an error.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The index or document doesn't exist. The answer is `404` with no body, as
    /// `GetDocumentTests/ThrowsWhenNotFound.json` in Azure/azure-sdk-assets at
    /// `8d072f6f7c0b92076a4aa14add7f0be23b48ff15` records for a document.
    NotFound,
    /// The request is wrong in the way this text says.
    Invalid(String),
    /// The request is larger than Azure accepts, in the way this text says.
    TooLarge(String),
    /// An indexing action has no value for the key field of this name.
    MissingKey(String),
    /// The request uses this feature, which Azure has and Azure Double doesn't emulate.
    Unmodeled(String),
}

impl Problem {
    /// A filter, an order, or a field list that can't be read. The recorded
    /// `SearchTests/ThrowsWhenRequestIsMalformed.json` gives the prefix.
    pub(crate) fn expression(problem: &str) -> Self {
        Self::Invalid(format!("Invalid expression: {problem}"))
    }

    /// The error's answer.
    pub(crate) fn response(self) -> Response {
        match self {
            Self::NotFound => empty(StatusCode::NOT_FOUND),
            Self::Invalid(message) => response::error(StatusCode::BAD_REQUEST, "", &message),
            Self::TooLarge(message) => response::error(StatusCode::PAYLOAD_TOO_LARGE, "", &message),
            // As `IndexingTests/ThrowsOnInvalidDocument.json` in Azure/azure-sdk-assets records.
            Self::MissingKey(field) => response::json(
                StatusCode::BAD_REQUEST,
                &json!({"error": {
                    "code": "OperationNotAllowed",
                    "message": format!("The request is invalid. Details: Every indexing action must give the key field '{field}'."),
                    "details": [{
                        "code": "MissingKeyField",
                        "message": format!("The document has no value for the key field '{field}'."),
                    }],
                }}),
            ),
            Self::Unmodeled(feature) => response::error(
                StatusCode::NOT_IMPLEMENTED,
                "NotImplemented",
                &format!("Azure Double doesn't emulate {feature} in Azure AI Search."),
            ),
        }
    }
}

/// A response with `status` and no body.
pub(crate) fn empty(status: StatusCode) -> Response {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}

/// Checks the API version, the query parameters, and the headers of `call`, and returns its
/// `$select`, which only reading a document and listing the indexes take.
pub(crate) fn select(call: &Call<'_>, route: SearchRoute<'_>) -> Result<Option<String>, Problem> {
    let mut query = form::fields(call.request.uri().query().unwrap_or_default());
    if query.remove("api-version").as_deref() != Some(API_VERSION) {
        return Err(Problem::Invalid(format!(
            "The api-version query parameter must be {API_VERSION}, the version Azure Double serves."
        )));
    }
    let select = match route {
        SearchRoute::ListIndexes | SearchRoute::GetDocument { .. } => query.remove("$select"),
        _ => None,
    };
    if let Some(name) = query.keys().min() {
        return Err(Problem::Unmodeled(format!("the query parameter {name}")));
    }
    let headers = call.request.headers();
    match UNMODELED_HEADERS
        .into_iter()
        .find(|name| headers.contains_key(*name))
    {
        Some(name) => Err(Problem::Unmodeled(format!("the header {name}"))),
        None => Ok(select),
    }
}
