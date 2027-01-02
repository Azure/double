# Connect a client

[Azure App Configuration](README.md) / Connect a client

Start Azure Double with the App Configuration listener, create a store, then connect each released client.

## Shared setup

The App Configuration listener is opt-in. Start it on a plain-HTTP port with `--app-configuration-port`, or over HTTPS with `--app-configuration-origin`, as [Default ports](../../start-azure-double.md#default-ports) lists:

```sh
azure-double start --app-configuration-port 7406
```

A client sends a Microsoft Entra token only to an `https` endpoint, so a test that signs in with [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) starts the listener with `--app-configuration-origin`, such as `https://localhost:7406`, as [Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes. Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process when the listener uses HTTPS.

A store exists only after the management API creates it. Nothing configures a store or a key at startup, and no key is built in.

```sh
azure-double app-configuration store create --name contoso-settings
```

The command, or `POST /api/management/app-configuration/stores` with `{"name": "<name>"}`, creates the store and its read-write access key, and returns the store's `name`, `endpoint`, and `connectionString`. `azure-double app-configuration store show --name <name>` returns them again. The [management reference](../../management-reference.md#azure-double-app-configuration-store-create) lists both operations.

- The connection string has the form `Endpoint=<endpoint>;Id=<id>;Secret=<base64 secret>`.
- The endpoint is the listener's origin followed by the store's name, such as `http://localhost:7406/contoso-settings`. Azure instead gives each store its own host, as [Differences from Azure](differences.md#store-address) says.
- A store accepts Microsoft Entra tokens only when it's created with a tenant and grants, as [Seed test data](seed.md) shows.

## Connect a released client

### .NET

**Sample:** [`test_set_and_get_setting_metadata`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L134) writes and reads a setting with `Azure.Data.AppConfiguration` 1.11.2 and a connection string. [`test_entra_token_flow`](../../../tests/acceptance/app-configuration/dotnet/Program.cs#L452) calls every served operation with a Microsoft Entra token and `Azure.Identity` 1.21.0. [`cargo xtask acceptance-suite app-configuration`](../../xtask.md#cargo-xtask-acceptance-suite) runs them on x86_64 Linux with rootless Podman.

**Configure the client.** Create the client with `new ConfigurationClient(connectionString)`, or with `new ConfigurationClient(new Uri(endpoint), credential)` and the store's `endpoint`. The [client library README](https://github.com/Azure/azure-sdk-for-net/blob/92c506049feaca60c6700b5f6cab6d46f79974f2/sdk/appconfiguration/Azure.Data.AppConfiguration/README.md) documents both constructors. Leave `ConfigurationClientOptions.Audience` unset: for a `localhost` endpoint the client asks for `https://appconfig.azure.com/.default`, which the store accepts.

For a Microsoft Entra token, create `new ClientSecretCredential(tenantId, clientId, clientSecret, options)`, where the options set `AuthorityHost` to the address that `azure-double start` reports as `endpoints.authority`. The [Azure.Identity changelog](https://github.com/Azure/azure-sdk-for-net/blob/f7400e4471111bf7f2154834022786119acbdd77/sdk/identity/Azure.Identity/CHANGELOG.md) records the option. The tenant, the client application, and its secret come from a tenant you import, as [Seed test data](seed.md) shows. A connection string needs no sign-in.

The credential can't validate the local authority, a client gap that [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` only in a test build, and production code must not keep that setting.

**What the sample does:**

1. Creates a store with `POST /api/management/app-configuration/stores` and reads its connection string from the response. A new store keeps other settings from affecting the result.
2. Creates a `ConfigurationClient` from the connection string.
3. Calls `SetConfigurationSetting` with a `ConfigurationSetting` that has a value, a content type, a description, and two tags. The answer is `200`.
4. Calls `GetConfigurationSetting` with the same key. The setting has no label, isn't read-only, and has the value, content type, description, and tags that were sent.
5. Checks that the `ETag` header equals the setting's ETag, and that the read returns the write's ETag and last-modified time.

### Java

**Sample:** [`testDotKeys`](../../../tests/acceptance/app-configuration/java/AppConfigurationAcceptance.java#L59) writes settings with `azure-data-appconfiguration` 1.12.2 and a connection string. The same [`cargo xtask acceptance-suite app-configuration`](../../xtask.md#cargo-xtask-acceptance-suite) command runs it.

**Configure the client.** Build the client with `new ConfigurationClientBuilder().connectionString(connectionString)`. The 1.12.2 release has no option for api-version `2026-04-01`, the only version the store serves. Add an `HttpPipelinePolicy` at `HttpPipelinePosition.PER_CALL` that sets the `api-version` query parameter to `2026-04-01`, as the sample's `ServedVersion` policy does. The policy runs before the client signs the request.

**What the sample does:**

1. Creates a store named `contoso-dot-keys` with `POST /api/management/app-configuration/stores` and reads its connection string.
2. Builds a `ConfigurationClient` from the connection string with the `ServedVersion` policy.
3. Calls `setConfigurationSetting` for the key `a.b`, which succeeds.
4. Calls `setConfigurationSetting` for the keys `.` and `..`. Each fails with `400`, and the error names the `key`.
5. Lists the settings, which hold only `a.b`.
