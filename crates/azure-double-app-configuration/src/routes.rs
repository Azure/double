//! The provider's routes, each behind the store's path segment, which the service registry's
//! `spec` pin gives as each operation's endpoint path.

use azure_double_provider::routes;

routes! {
    /// A request to a store.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum SettingsRoute<'r> on AppConfiguration {
        #[route(GET, "/{store}/kv", operation = "GetKeyValues")]
        List { store } = "app-configuration-key-values",
        #[route(GET, "/{store}/kv/{key}", operation = "GetKeyValue")]
        Get { store, key } = "app-configuration-key-value-get",
        #[route(PUT, "/{store}/kv/{key}", operation = "PutKeyValue")]
        Put { store, key } = "app-configuration-key-value-put",
        #[route(DELETE, "/{store}/kv/{key}", operation = "DeleteKeyValue")]
        Delete { store, key } = "app-configuration-key-value-delete",
        #[route(PUT, "/{store}/locks/{key}", operation = "PutLock")]
        Lock { store, key } = "app-configuration-lock",
        #[route(DELETE, "/{store}/locks/{key}", operation = "DeleteLock")]
        Unlock { store, key } = "app-configuration-unlock",
        #[route(GET, "/{store}/revisions", operation = "GetRevisions")]
        Revisions { store } = "app-configuration-revisions",
    }
}

impl<'r> SettingsRoute<'r> {
    /// The store that the request's path names, as the client sent it.
    pub(crate) const fn store(self) -> &'r str {
        match self {
            Self::List { store }
            | Self::Get { store, .. }
            | Self::Put { store, .. }
            | Self::Delete { store, .. }
            | Self::Lock { store, .. }
            | Self::Unlock { store, .. }
            | Self::Revisions { store } => store,
        }
    }
}
