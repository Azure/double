//! A test provider that declares `Microsoft.Support`, a namespace no product service declares, so
//! a test can see what Resource Manager does for a provider namespace itself. It never ships.
//!
//! It serves one write, `SupportTickets_Create` at api-version 2024-04-01 in
//! [azure-rest-api-specs@d3bcbfaa](https://github.com/Azure/azure-rest-api-specs/blob/d3bcbfaa6d922b52f8e7a49268b234e3930c628b/specification/support/resource-manager/Microsoft.Support/Support/stable/2024-04-01/support.json),
//! behind Resource Manager's checks. The answer only shows that the checks admitted the write: it
//! isn't the ticket the specification describes, and nothing is stored.

use azure_double_provider::registry::{Built, Declaration, Manifest, ManifestType};
use azure_double_provider::{
    ADMISSION, Access, Call, Host, Provider, Response, Route, http::StatusCode, response, routes,
};
use serde_json::json;

const API_VERSION: &str = "2024-04-01";

// A ticket is a ProxyResource with no location or tags. The empty locations and the `None`
// capabilities are placeholders, not Azure's recorded answer.
const MANIFEST: Manifest = Manifest {
    namespace: "Microsoft.Support",
    resource_types: &[ManifestType {
        name: "supportTickets",
        locations: &[],
        capabilities: "None",
    }],
    default_resource: None,
};

routes! {
    /// A request for a support ticket on the Resource Manager.
    #[derive(Clone, Copy, Debug)]
    enum TicketRoute<'a> on ResourceManager {
        #[route(PUT, "/subscriptions/{subscriptionId}/providers/Microsoft.Support/supportTickets/{supportTicketName}")]
        Create { subscriptionId, supportTicketName } = "support-ticket-create",
    }
}

struct Support;

impl Provider for Support {
    fn routes(&self) -> Vec<Route> {
        TicketRoute::routes()
    }

    fn access(&self, call: &Call<'_>) -> Option<Access> {
        TicketRoute::of(call).map(|_| Access {
            action: "Microsoft.Support/supportTickets/write",
            api_versions: &[API_VERSION],
            unsupported_version,
        })
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(TicketRoute::Create {
            subscriptionId: subscription,
            supportTicketName: name,
        }) = TicketRoute::of(call)
        else {
            unreachable!("the server dispatches only the routes this provider declares");
        };
        response::json(
            StatusCode::OK,
            &json!({
                "id": format!(
                    "/subscriptions/{subscription}/providers/Microsoft.Support/supportTickets/{name}"
                ),
                "name": name,
                "type": "Microsoft.Support/supportTickets",
            }),
        )
    }
}

fn unsupported_version(_sent: &[&str]) -> Response {
    response::json(
        StatusCode::BAD_REQUEST,
        &json!({"error": {
            "code": "UnsupportedApiVersion",
            "message": format!(
                "The test provider requires api-version={API_VERSION} exactly once."
            ),
        }}),
    )
}

/// The declaration of the service `support`.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(
        "support",
        "A test provider that declares Microsoft.Support.",
        |_| Ok(Built::new().provider(Box::new(Support))),
    )
    .needs(&ADMISSION)
    .hosts(&[Host::ResourceManager])
    .manifest(MANIFEST)
}
