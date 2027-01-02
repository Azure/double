//! The `communication-services` provider for Azure Double: the email data plane of Azure
//! Communication Services.
//!
//! A test creates a Communication Services resource through the management API, which generates
//! its two access keys and returns them with its connection strings. The Communication Services
//! email listener then serves `Email_Send` and `Email_GetSendResult` of the
//! [2025-09-01 REST specification](https://github.com/Azure/azure-rest-api-specs/blob/83327afe471d7a2eb923de58b163658d45e0e5a7/specification/communication/data-plane/Email/stable/2025-09-01/CommunicationServicesEmail.json)
//! under each resource's path, `/<resource>`, signed with one of the resource's keys or carrying a
//! Microsoft Entra access token from the instance's authority whose caller a management operation
//! granted permission to send on the resource. A send delivers one copy to each
//! recipient's inbox in the instance's mailbox.

use azure_double_directory::DIRECTORY;
use azure_double_mail::MAILBOX;
use azure_double_provider::registry::{Built, CLOCK, Declaration, Endpoint, Protocol};
use azure_double_provider::resources::decode;
use azure_double_provider::{
    Call, Host, Manage, ManagementError, Operation, Provider, Reply, Response, Route,
};

use routes::EmailRoute;

mod authentication;
mod email;
mod resources;
mod routes;
mod wire;

/// The listener that serves the email operations of every resource.
pub(crate) const HOST: Host = Host::Named("communicationEmail");

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "communication-services";

/// The service's one-line summary.
const SUMMARY: &str = "Sends Azure Communication Services email to the mailbox.";

/// The service `communication-services`. It needs the service clock and the mailbox, and reads
/// the tenant store when it runs, to check Microsoft Entra access tokens.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |handles| {
        let clock = handles.require(&CLOCK)?;
        let mailbox = handles.require(&MAILBOX)?;
        let directory = handles.get(&DIRECTORY);
        let resources = resources::Resources::new(mailbox.clone());
        Ok(Built::new().provider(Box::new(Communication {
            email: email::Email::new(mailbox),
            authentication: authentication::Authentication::new(clock, directory),
            resources,
        })))
    })
    .endpoints(&[Endpoint {
        host: HOST,
        label: "Azure Communication Services email",
        listener: "Communication Services email",
        protocol: Protocol::Http,
        port_option: "--communication-email-port",
        origin_option: "--communication-email-origin",
    }])
    .management(&[resources::ROOT])
    .needs(&CLOCK)
    .needs(&MAILBOX)
    .integrates(&DIRECTORY)
}

struct Communication {
    resources: resources::Resources,
    authentication: authentication::Authentication,
    email: email::Email,
}

impl Provider for Communication {
    fn routes(&self) -> Vec<Route> {
        EmailRoute::routes()
    }

    fn handle(&self, call: &Call<'_>) -> Response {
        let Some(route) = EmailRoute::of(call) else {
            return wire::not_implemented("Azure Double doesn't serve this email operation.");
        };
        let name = decode(route.resource());
        let Some(resource) = self.resources.get(&name) else {
            return wire::not_implemented(&format!(
                "No Communication Services resource is named '{name}', and no Microsoft source gives the error code that Azure's email service answers then. Create it with 'azure-double communication resource create' and use the endpoint it returns."
            ));
        };
        if let Some(refused) = self.authentication.authorize(call, route, &resource) {
            return refused;
        }
        if let Some(refused) = wire::api_version(call.request) {
            return refused;
        }
        self.email.handle(call, route, &resource)
    }

    fn management(&self) -> Vec<Operation> {
        resources::operations()
    }

    fn unversioned_operations(&self) -> &'static [&'static str] {
        resources::UNVERSIONED
    }

    fn manage(&self, call: &Manage<'_>) -> Result<Reply, ManagementError> {
        self.resources.manage(call)
    }
}
