# Azure App Configuration

[Azure App Configuration](https://learn.microsoft.com/en-us/azure/azure-app-configuration/overview) stores application settings and feature flags. Azure Double reserves a listener for its data plane, but the [provider](../../../crates/azure-double-app-configuration/src/lib.rs) serves no routes, so the listener answers `501` to every request.

The listener runs only when `--app-configuration-port` or `--app-configuration-origin` selects it, as [Default ports](../../start-azure-double.md#default-ports) lists. The [listener tests](../../../crates/azure-double/tests/app_configuration.rs) check that `--app-configuration-port` starts it and that it answers `501` when a request lists key-values.

## Differences from Azure

Azure Double doesn't implement:

- Key-values, snapshots and feature flags.
- Microsoft Entra bearer sign-in and HMAC access-key authentication.
- Replicas.
- The Resource Manager resource type `Microsoft.AppConfiguration/configurationStores`, so no request creates a store.
