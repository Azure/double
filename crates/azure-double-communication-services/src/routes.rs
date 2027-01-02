//! The provider's routes: the two operations of the pinned specification, under each resource's
//! endpoint path, `/{resource}`, which the specification's `{endpoint}` holds.

use azure_double_provider::routes;

routes! {
    /// A request to one Communication Services resource.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum EmailRoute<'r> on Named("communicationEmail") {
        #[route(POST, "/{resource}/emails:send", operation = "Email_Send")]
        Send { resource } = "email-send",
        #[route(GET, "/{resource}/emails/operations/{operationId}", operation = "Email_GetSendResult")]
        Result { resource, operationId } = "email-get-send-result",
    }
}

impl<'r> EmailRoute<'r> {
    /// The resource's name as the path writes it.
    pub(crate) fn resource(self) -> &'r str {
        match self {
            Self::Send { resource } | Self::Result { resource, .. } => resource,
        }
    }

    /// The operation's ID in the specification.
    pub(crate) fn operation(self) -> &'static str {
        match self {
            Self::Send { .. } => "Email_Send",
            Self::Result { .. } => "Email_GetSendResult",
        }
    }
}
