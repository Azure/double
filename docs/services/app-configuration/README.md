# Azure App Configuration

Azure Double emulates the data plane of [Azure App Configuration](https://learn.microsoft.com/en-us/azure/azure-app-configuration/overview) for tests: a store's key-values, their locks, and their revisions.

## What it emulates

The App Configuration listener serves the operations below at the specification's stable api-version `2026-04-01`, which `Azure.Data.AppConfiguration` 1.11.2 sends by default. Microsoft Entra sign-in for the store comes from the instance's own [Microsoft Entra ID](../entra/README.md) emulation. Snapshots, the labels list, configuration stores in Azure Resource Manager, replicas, and private endpoints aren't served.

| Operation | Request | Reference |
|---|---|---|
| PutKeyValue | `PUT /kv/{key}` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L790) |
| GetKeyValue | `GET /kv/{key}` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L601) |
| GetKeyValues | `GET /kv` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L208) |
| DeleteKeyValue | `DELETE /kv/{key}` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L895) |
| PutLock | `PUT /locks/{key}` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1360) |
| DeleteLock | `DELETE /locks/{key}` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1448) |
| GetRevisions | `GET /revisions` | [Specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1579) |
| Token | `POST /{tenant}/oauth2/v2.0/token` | [Client credentials flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) |
| OpenIdConfiguration | `GET /{tenant}/v2.0/.well-known/openid-configuration` | [OpenID Connect](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| InstanceDiscovery | `GET /common/discovery/instance` | [MSAL.NET source](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) |

The last three operations belong to the Microsoft Entra authority, not to the App Configuration listener.

### Start the listener and create a store

The App Configuration listener is opt-in. Start it on a plain-HTTP port with `--app-configuration-port`, or over HTTPS with `--app-configuration-origin`, as [Default ports](../../start-azure-double.md#default-ports) lists:

```sh
azure-double start --app-configuration-port 7406
```

A store exists only after the management API creates it. `azure-double app-configuration store create --name <name>`, or `POST /api/management/app-configuration/stores` with `{"name": "<name>"}`, creates the store and its read-write access key, and returns the store's `name`, `endpoint`, and `connectionString`. `azure-double app-configuration store show --name <name>` returns them again. The [management reference](../../management-reference.md#azure-double-app-configuration-store-create) lists both operations. A name has 5 to 50 letters, digits, and hyphens.

A store accepts Microsoft Entra tokens only when it's created with a tenant. `--tenant <tenant-id>`, or `tenant` in the request, names a tenant the instance has imported, and `--grants <object-id>=<role>`, or an object in `grants`, gives a data role to a user, a group, or a service principal of that tenant. The role is `App Configuration Data Owner` or `App Configuration Data Reader`, or the role's ID. Repeat `--grants` for each caller; a store gives one object ID one role. A store's tenant and grants don't change after it's created.

```sh
azure-double app-configuration store create --name contoso-settings --tenant 8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d --grants "4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e=App Configuration Data Owner"
```

The access key's `Id` and its 32-byte `Secret` are generated from the operating system's random source when the store is created. Nothing configures a store or a key at startup, and no key is built in. The connection string has the form `Endpoint=<endpoint>;Id=<id>;Secret=<base64 secret>` that `ConfigurationClient(string connectionString)` reads.

### Store endpoints

App Configuration's request paths, such as `/kv/{key}`, name no store; Azure gives each store its own host, `<store>.azconfig.io`. Azure Double's one listener serves each store path-style instead, at the listener's origin followed by the store's name, such as `http://localhost:7406/contoso-settings`, the way the Storage listeners serve accounts. `ConfigurationClient` appends each operation's path to that endpoint, and appends a page's next link to it too, so the released client reaches the store unchanged. A request to a store that doesn't exist answers `401` when it's signed with an access key, because no store has that key, and `404` when it carries a valid Microsoft Entra token.

### Authentication

A request authenticates in one of two ways:

- **Connection string (HMAC-SHA256).** The request signs `METHOD`, its path and query, and the values of its signed headers with the store's secret, as [HMAC authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-hmac) describes. The signed headers must include `host`, `x-ms-content-sha256`, and `date` or `x-ms-date`, and `x-ms-content-sha256` must hold the base64 SHA-256 of the body. A request that fails answers `401` with `WWW-Authenticate: HMAC-SHA256 error="invalid_token" error_description="<reason>", Bearer`, where the reason is the one that page gives: a missing parameter, `Invalid Credential` for a key that isn't the store's, a required header that isn't signed, a signed header that isn't sent, `Invalid access token date`, or `Invalid Signature` for a wrong secret or body hash. Azure refuses a request dated more than 15 minutes from its own time; Azure Double checks only the date's form, because clients sign with the host's time while a test can move the [service clock](../../management.md#service-time).
- **Microsoft Entra token.** `ConfigurationClient(Uri, TokenCredential)` sends `Authorization: Bearer` with a token for `https://appconfig.azure.com/.default`, the audience the 1.11.2 client asks for on a host outside `azconfig.io` and `appconfig.io`, such as `localhost`. The store accepts a token that the instance's own [Microsoft Entra authority](../entra/README.md) signed for a tenant it holds, for that audience or for the listener's origin, and checks the signature, issuer, audience, and lifetime on the service clock with the bearer check that Resource Manager, Microsoft Graph, and Azure DevOps share. The client sends a bearer token only to an `https` endpoint, so start the listener with `--app-configuration-origin`. A token that fails answers `401` with `WWW-Authenticate: HMAC-SHA256, Bearer error="invalid_token", error_description="Authorization token failed validation"`. So does a token whose user or service principal has been deleted from the tenant. A token from a tenant other than the store's, or any token when the store has no tenant, answers the `401` that [Microsoft Entra authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad) documents for the wrong issuer.

The caller of a valid token needs a data role on the store, which the store's grants give to the caller itself or to a group that holds it, directly or [through other groups](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview). Both roles are [built-in roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/integration) of Azure, and [Microsoft Entra authorization](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad) gives the actions each one allows:

| Role | ID | Reads key-values and revisions | Writes, deletes, locks, and unlocks key-values |
|---|---|---|---|
| App Configuration Data Owner | `5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b` | Yes | Yes |
| App Configuration Data Reader | `516239f1-63e1-4d78-a4de-a74fb236a071` | Yes | No |

A request that no role allows answers `403` with no body and changes nothing. A request signed with the store's access key needs no role.

A request that sends neither scheme answers `401` with `WWW-Authenticate: HMAC-SHA256, Bearer`.

### Key-values

A key-value is identified by its key and label. A request names no label when it leaves `label` out, sends it empty, or sends `%00`. The store keeps each key-value's `value`, `content_type`, `description`, and `tags` as the client sent them, so `Azure.Data.AppConfiguration` reads a feature flag or a Key Vault reference as its typed setting from the content type and value; the store never fetches the referenced secret. Each write gives the key-value a new `etag` and the service clock's time as `last_modified`. Every key-value response carries the `etag` in its `ETag` header and the time in `Last-Modified`.

- `PUT /kv/{key}` creates or replaces the key-value and answers `200`. `If-None-Match: *` adds it only when it doesn't exist, and `If-Match` replaces it only when the ETag matches; a weak ETag, such as `W/"1"`, never satisfies `If-Match`, as [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-13.1.1) says. A failed condition answers `412` with no body and changes nothing. A key that contains `%`, or is `.` or `..`, answers `400`.
- `GET /kv/{key}` answers `200` with the key-value, `304` with no body when `If-None-Match` names its current ETag, `412` with no body when `If-Match` doesn't, and `404` with no body when it doesn't exist.
- `DELETE /kv/{key}` answers `200` with the deleted key-value, or `204` when there was none. `If-Match` and `If-None-Match` make it conditional the way they do a write.
- `PUT /locks/{key}` makes the key-value read-only and `DELETE /locks/{key}` clears it, each answering `200` with the key-value, or `404` with no body when it doesn't exist. `If-Match` and `If-None-Match` make both conditional. A write or delete of a read-only key-value answers `409` as `application/problem+json` with the type `https://azconfig.io/errors/key-locked`, even when its condition also fails.
- `GET /kv` lists the key-values that pass the `key` and `label` filters, ordered by key and then label. `GET /revisions` lists the key-value as each write and lock change left it, newest first, with the same filters. A filter of `*` matches everything, a filter that ends in `*` matches the names that start with the text before it, `,` separates up to five alternatives, and a backslash escapes the next character. An empty label filter, or `%00`, matches the key-values without a label, and leaving a filter out matches everything. On `GET /revisions` a filter can also start with `*`, to match the names that end with the text after it, or that contain the text between two. A `*` anywhere else, a backslash with nothing after it, or a sixth alternative answers `400` with the type `https://azconfig.io/errors/invalid-argument`. `$select` returns only the fields it names, on lists and on `GET /kv/{key}`.

Lists come in pages of 100 items, Azure Double's own choice, because Azure's page size isn't documented. A page that has a next page names it in `@nextLink` and in a `Link` header with `rel="next"`, relative to the store's endpoint, with an `after` token; the last page has neither. The next page starts after the last item of the page before it, even when that item has since been deleted. An `after` token holds the store and the place in the list where the page before it ended. A token that can't be read, from another store, or from the other of `GET /kv` and `GET /revisions` answers the same `400` as an invalid filter. The store doesn't check that it gave the token out, and a token used with other filters continues from the same place. The store keeps every revision for the life of the instance, and keeps no revision for a delete.

A request must send `api-version=2026-04-01`. A request with no version, another version, or two different versions answers the `400` that [Versioning](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-versioning) documents. The store doesn't model the `tags` filter, the `snapshot` parameter, `Accept-Datetime`, `If-Match` and `If-None-Match` on `GET /kv`, or `Range` on `GET /revisions`, and a request that sends one answers `501` with an error that names it. A repeated `key`, `label`, `$select`, or `after` parameter answers `400`. The store ignores `Sync-Token`, because every read already sees every earlier write.

## Point a client at the emulator

`Azure.Data.AppConfiguration` 1.11.2 reaches the emulator through the store endpoint or connection string you give `ConfigurationClient`: `new ConfigurationClient(connectionString)` with the `connectionString` the management API returns, or `new ConfigurationClient(new Uri(endpoint), credential)` with the store's `endpoint`. The [client library README](https://github.com/Azure/azure-sdk-for-net/blob/92c506049feaca60c6700b5f6cab6d46f79974f2/sdk/appconfiguration/Azure.Data.AppConfiguration/README.md) documents both constructors. Leave `ConfigurationClientOptions.Audience` unset: for a `localhost` endpoint the client asks for `https://appconfig.azure.com/.default`, which the store accepts.

`Azure.Identity` 1.21.0 signs in against the emulator's Microsoft Entra authority with `new ClientSecretCredential(tenantId, clientId, clientSecret, options)`, where the options set `AuthorityHost` to the address `azure-double start` reports as `endpoints.authority`. It can't validate that local authority, which is a [client gap](../entra/README.md#instance-discovery) that Azure Double doesn't ask your code to work around. A connection string needs no sign-in. The [Azure.Identity changelog](https://github.com/Azure/azure-sdk-for-net/blob/f7400e4471111bf7f2154834022786119acbdd77/sdk/identity/Azure.Identity/CHANGELOG.md) records the option, and [Microsoft Entra authentication for App Configuration](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad) describes the token the store expects. The tenant, the client application, and its secret come from a tenant you import through the management API, as the next sections show.

## Coverage

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `appconfig-set-and-get-setting-metadata` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-same-key-different-labels` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-add-if-absent` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-update-if-match` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-read-if-changed` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-list-filters-pages-select` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-delete-then-not-found` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-read-only-lock` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-list-revisions` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-typed-settings` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-hmac-wrong-secret` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-token-flow` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-token-rejected` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-without-role` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-as-reader` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-role-through-group` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-from-another-tenant` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-page-of-another-store` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-weak-etag` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-quoted-wildcard` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-whole-etag` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-lock-before-condition` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-invalid-key` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-dot-keys` | Supported | Required. Acceptance: passed with azure-data-appconfiguration 1.12.2 on runner java-app-configuration. [Details](#coverage-details) |
| opt-in-listener | Unsupported | No scenario asserts that the other services keep working while this listener runs, because the released client reaches only App Configuration operations. The other services' own acceptance suites check them. Every scenario here runs against the opt-in listener. Sources: https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json; https://github.com/Azure/azure-sdk-for-net/blob/92c506049feaca60c6700b5f6cab6d46f79974f2/sdk/appconfiguration/Azure.Data.AppConfiguration/src/Generated/ConfigurationClient.RestClient.cs |
| bearer-token-after-claims-challenge | Unsupported | The client resends with a new token only after a 401 whose Bearer challenge has error="insufficient_claims" and base64 claims. App Configuration's documented 401s carry only error="invalid_token", so the store never sends the challenge that starts this exchange. Sources: https://github.com/Azure/azure-sdk-for-net/blob/8523f10892616eea21961bae699420ddd2366b6a/sdk/core/Azure.Core/src/Pipeline/BearerTokenAuthenticationPolicy.cs#L151-L187; https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad |
| A user works with snapshots, the labels list, configuration stores in Azure Resource Manager, replicas, private endpoints, or the configuration provider's refresh loop. | Unsupported | The listener serves key-values, locks, and revisions. It answers 501 to the specification's other operations, and Resource Manager serves no configuration stores. Sources: https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json; docs/design/principles.md |
| `Token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OpenIdConfiguration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `InstanceDiscovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `appconfig-set-and-get-setting-metadata` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-same-key-different-labels` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-add-if-absent` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-update-if-match` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-read-if-changed` | GetKeyValue, PutKeyValue | Connection string |
| `appconfig-list-filters-pages-select` | GetKeyValues | Connection string |
| `appconfig-delete-then-not-found` | DeleteKeyValue, GetKeyValue | Connection string |
| `appconfig-read-only-lock` | PutLock, DeleteLock, PutKeyValue | Connection string |
| `appconfig-list-revisions` | GetRevisions, PutKeyValue | Connection string |
| `appconfig-typed-settings` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-hmac-wrong-secret` | GetKeyValue | Connection string |
| `appconfig-entra-token-flow` | All seven key-value, lock, and revision operations | Microsoft Entra token |
| `appconfig-entra-token-rejected` | GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-without-role` | PutKeyValue, PutLock, DeleteKeyValue, GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-as-reader` | PutKeyValue, PutLock, DeleteKeyValue, GetKeyValue | Microsoft Entra token |
| `appconfig-entra-role-through-group` | PutKeyValue, PutLock, DeleteKeyValue, GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-from-another-tenant` | PutKeyValue, PutLock, DeleteKeyValue, GetKeyValue | Microsoft Entra token |
| `appconfig-page-of-another-store` | GetKeyValues | Connection string |
| `appconfig-weak-etag` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-quoted-wildcard` | PutKeyValue, GetKeyValue, DeleteKeyValue, PutLock, DeleteLock | Connection string |
| `appconfig-whole-etag` | PutKeyValue, GetKeyValue | Connection string |
| `appconfig-lock-before-condition` | PutLock, PutKeyValue, DeleteKeyValue, GetKeyValue | Connection string |
| `appconfig-invalid-key` | PutKeyValue, GetKeyValues | Connection string |
| `appconfig-dot-keys` | PutKeyValue, GetKeyValues | Connection string |

Every scenario except `appconfig-dot-keys` ran with `Azure.Data.AppConfiguration` 1.11.2, and the Microsoft Entra scenarios also with `Azure.Identity` 1.21.0.

The Microsoft Entra scenarios turn off the credential's authority validation in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. They show how the store treats a token, not that an unchanged application can sign in.

`appconfig-dot-keys` ran with the Java client `azure-data-appconfiguration` 1.12.2. The .NET client removes a `.` or `..` key from the URL before it sends the request, and the Java client sends it as it is. That Java release has no option for `2026-04-01`, so the scenario sets `api-version` with a pipeline policy.

## Seed and inspect data

These commands run against an instance started with the App Configuration listener at `https://localhost:7406` and the Microsoft Entra authority at `https://localhost:7402`. Set these variables first: `ENDPOINT` is the endpoint of the store the second command creates. `ROOT` is a file that holds the installation root's certificate, which `azure-double certificate export` prints.

```text
azure-double certificate export > root.pem
export ENDPOINT=https://localhost:7406/contoso-settings
export AUTHORITY=https://localhost:7402
export PORTAL=http://127.0.0.1:7400
export ROOT=root.pem
```

Import a fictional tenant with a client application, its secret, and a service principal for the App Configuration resource `https://appconfig.azure.com`:

```console
$ curl -s -X POST "$PORTAL/api/management/tenants" -H 'Content-Type: application/json' -d '{"document":{"organization":{"id":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","displayName":"Contoso Test Tenant"},"applications":[{"id":"1b2c3d4e-5f60-4718-8a9b-0c1d2e3f4a5b","appId":"2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c","passwordCredentials":[{"keyId":"3d4e5f60-7182-4930-8c1d-2e3f4a5b6c7d","secretText":"fictional-test-secret","startDateTime":"2020-01-01T00:00:00Z","endDateTime":"2099-01-01T00:00:00Z"}]}],"servicePrincipals":[{"id":"4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e","appId":"2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c"},{"id":"5f607182-93a4-4b52-8e3f-4a5b6c7d8e9f","appId":"60718293-a4b5-4c63-9f4a-5b6c7d8e9fa0","servicePrincipalNames":["https://appconfig.azure.com"]}]}}' -w '\n'
{"appRoleAssignments":0,"applications":1,"changes":{"applications[0].passwordCredentials[0].hint":"added"},"displayName":"Contoso Test Tenant","etag":"\"1\"","groups":0,"oauth2PermissionGrants":0,"servicePrincipals":2,"subscriptions":0,"tenant":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","users":0}
```

Create a store that accepts that tenant's tokens and grants its client application's service principal the App Configuration Data Owner role. The response holds the store's connection string, so this command prints only the status:

```console
$ curl -s -X POST "$PORTAL/api/management/app-configuration/stores" -H 'Content-Type: application/json' -d '{"name":"contoso-settings","tenant":"8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d","grants":{"4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e":"App Configuration Data Owner"}}' -o /dev/null -w '%{http_code}\n'
200
```

Write a key-value with `PUT /kv/{key}`. The command signs in as the imported application with the client credentials grant, and sends the token as `Authorization: Bearer`. The `etag` and `last_modified` values change on every run:

```console
$ curl -s --cacert "$ROOT" -X PUT "$ENDPOINT/kv/checkout:theme?label=staging&api-version=2026-04-01" -H 'Content-Type: application/vnd.microsoft.appconfig.kv+json' -d '{"value":"dark","content_type":"text/plain","tags":{"team":"web"}}' -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c -d client_secret=fictional-test-secret -d scope=https://appconfig.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"content_type":"text/plain","description":null,"etag":"[..]","key":"checkout:theme","label":"staging","last_modified":"[..]","locked":false,"tags":{"team":"web"},"value":"dark"}
```

Read it back with `GET /kv/{key}`, naming the same label:

```console
$ curl -s --cacert "$ROOT" -X GET "$ENDPOINT/kv/checkout:theme?label=staging&api-version=2026-04-01" -w '\n' -H "Authorization: Bearer $(curl -s --cacert "$ROOT" -X POST "$AUTHORITY/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c -d client_secret=fictional-test-secret -d scope=https://appconfig.azure.com/.default | sed -E 's/.*"access_token":"([^"]+)".*/\1/')"
{"content_type":"text/plain","description":null,"etag":"[..]","key":"checkout:theme","label":"staging","last_modified":"[..]","locked":false,"tags":{"team":"web"},"value":"dark"}
```

## Differences from Azure

- `Azure.Identity` for .NET 1.21.0 can't validate Azure Double's authority, as [Differences from Azure](../entra/README.md#differences-from-azure) for Microsoft Entra ID describes.
- No App Configuration scenario asserts that the other services keep working with this listener selected; their own acceptance suites check it.
- The store never answers with an `insufficient_claims` challenge, so a client never fetches a new token in response to one. A failed token answers `401` with `error="invalid_token"`.
- The listener doesn't serve snapshots, the labels list, configuration stores in Azure Resource Manager, replicas, private endpoints, or the configuration provider's refresh loop. The operations table below marks each unserved specification operation as not implemented.
- Azure refuses an HMAC-signed request dated more than 15 minutes from its own time, as [HMAC authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-hmac) describes. The emulator checks only the date's form, because clients sign with the host's time while a test can move the [service clock](../../management.md#service-time).
- Azure grants data access by role assignment, as [authorize access with Microsoft Entra ID](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-enable-rbac) describes. The emulator has no role assignments. The grants a store is created with take their place, for the two built-in data roles only.
- In Azure a store [inherits the roles assigned](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview) at its resource group, subscription, and management groups. An emulated store isn't a Resource Manager resource and has no such parents, so each store needs its own grants. A grant applies at once, where Azure can take up to 15 minutes.
- Azure answers `401` to a token from a tenant other than the one that holds the store, as [Microsoft Entra authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad) describes. The emulator has no subscription for a store, so the store's own `tenant` takes that place, and a store without one accepts no token.
- Azure requires TLS for both ways to authenticate. The emulator also answers over plain HTTP, unless the listener starts with an `https` `--app-configuration-origin`.
- [Key-value operations](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value) don't document a page size. The emulator returns pages of 100 items. They also don't document an answer to a `$select` that names an unknown field, or to a repeated parameter; the emulator answers `400`. It serves only `api-version` `2026-04-01`, answers `501` for the parameters it doesn't emulate, and ignores `Sync-Token`, because every read is current.
- The [specification](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json) takes each store's endpoint as the host, and Azure gives each store its own host, `<store>.azconfig.io`. The emulator serves every store path-style under one listener, as [Store endpoints](#store-endpoints) describes.
- The specification declares an `ETag` header on lists and a `Sync-Token` header on every answer. The emulator sends neither: it doesn't model conditional lists, and every read is current.
- Azure limits a key-value to 10 KB, counting its key, value, and attributes, as [Keys and values](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-key-value#keys) describes. The emulator doesn't check that limit, because no page says how Azure counts it or what it answers.
- [Key-value revisions](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-revisions) says both that leaving `label` out matches any label and that it matches only key-values without one. The emulator matches any label.
- On the same page, revisions expire after 7 days in Free and Developer tier stores and after 30 days in Standard and Premium tier stores, and the answer has an `Accept-Ranges: items` header. The emulator keeps every revision until it stops, and it sends no `Accept-Ranges` header because it answers `501` to `Range`.

### Answers not checked against Azure

No scenario here has run against an Azure store. These answers follow Microsoft's documentation where it says something, and are otherwise Azure Double's own choice. [#1117](https://github.com/Azure/double/issues/1117) tracks checking them:

- **Token audience.** Microsoft documents [`https://appconfig.azure.com`](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-enable-rbac#app-configuration-audience) for the global cloud. The store also accepts the listener's own origin as the audience. That is Azure Double's own choice, and no documentation says that Azure accepts a store's endpoint.
- **Empty `404` and `412` answers.** The [key-value](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value) and [lock](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-locks) pages show only the status line of each. The store sends no body, and Azure might send one.
- **Empty `403` answer.** The [authorization page](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad) shows only the status line. The store sends no body and no `WWW-Authenticate` header.
- **Token of a deleted caller.** No page says what the store answers to an unexpired token whose user or service principal has been deleted. The store answers `401`, as Azure Double's Key Vault does.
- **Paging token of another store.** No page says what Azure answers. The store answers `400`.
- **Weak ETags.** The key-value page refers to HTTP for `If-Match` and `If-None-Match`, so the store compares weak ETags as RFC 9110 says.
- **Quoted wildcard.** Microsoft's page sends the wildcard in quotes, as [`If-Match: "*"` and `If-None-Match: "*"`](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value#set-key-conditionally). [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-13.1.1) has the wildcard bare, and reads `"*"` as an ordinary ETag. The store follows Microsoft's page: `"*"` alone means the same as `*`, for reads, writes, deletes, and locks.
- **Malformed conditions.** No page says what Azure answers to an `If-Match` or `If-None-Match` that is neither the wildcard nor a list of quoted ETags, such as an ETag without quotes or one with a space, a tab, or a control character between them. The store answers `400`. [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110.html#name-etag) allows none of those characters in an ETag.
- **Failed condition on a locked key-value.** The key-value page refers to [RFC 2616](https://www.w3.org/Protocols/rfc2616/rfc2616-sec14.html) for both headers, which says to ignore them when the request would fail anyway. So the store answers a write or delete of a locked key-value with `409`, not `412`.
- **Key names.** [Keys and values](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-key-value#keys) says that a key can't contain `%` and can't be `.` or `..`, but not what Azure answers. The store answers `400`. Some clients, such as the .NET one, turn a `.` or `..` key into another path before they send the request, so the store never sees the key and answers for that other path.
- **Repeated locks.** No page says what a lock of a locked key-value, or an unlock of an unlocked one, changes. The store treats each as a change: the key-value gets a new ETag and last-modified time, and a new revision.
- **Empty key filter.** No page says what `key=` with no text matches. The store lists nothing.
- **Request bodies.** No page says what Azure answers to a tag whose value is `null`, or to a write whose `Content-Type` isn't JSON. The store keeps the `null`, and doesn't check the `Content-Type`.

## Operations

<!-- operations:start -->
Azure Double implements 7 of 21 operations of Azure App Configuration 2026-04-01, from [azure-rest-api-specs at 609f05e](https://github.com/Azure/azure-rest-api-specs/tree/609f05e331fd1b5b71ed2c476f0d356d25053c9a). More APIs have no pinned specification and aren't counted: App Configuration resource provider.

✅ Implemented; the icon links to its test. ❌ Not implemented.

### Data Plane

7 of 21 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/app_configuration.rs "filters_follow_the_documented_wildcards_and_refuse_the_rest") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_listed_by_filters_in_pages_with_selected_fields") [✅](../../../crates/azure-double/tests/app_configuration.rs "paging_continues_when_key_values_change_between_pages") | [GetKeyValues](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L208)<br>`GET /kv` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_quoted_wildcard_is_the_wildcard_as_microsoft_documents") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_set_read_by_label_and_deleted") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_written_and_read_on_conditions") [✅](../../../crates/azure-double/tests/app_configuration.rs "reads_deletes_and_locks_follow_both_conditions") | [GetKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L601)<br>`GET /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_description_is_kept_by_reads_locks_and_revisions") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_key_that_microsoft_rules_out_is_refused") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_quoted_wildcard_is_the_wildcard_as_microsoft_documents") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_set_read_by_label_and_deleted") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_written_and_read_on_conditions") | [PutKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L790)<br>`PUT /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_quoted_wildcard_is_the_wildcard_as_microsoft_documents") [✅](../../../crates/azure-double/tests/app_configuration.rs "key_values_are_set_read_by_label_and_deleted") [✅](../../../crates/azure-double/tests/app_configuration.rs "reads_deletes_and_locks_follow_both_conditions") | [DeleteKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L895)<br>`DELETE /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_description_is_kept_by_reads_locks_and_revisions") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_locked_key_value_refuses_writes_until_it_is_unlocked") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_quoted_wildcard_is_the_wildcard_as_microsoft_documents") [✅](../../../crates/azure-double/tests/app_configuration.rs "reads_deletes_and_locks_follow_both_conditions") | [PutLock](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1360)<br>`PUT /locks/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_locked_key_value_refuses_writes_until_it_is_unlocked") [✅](../../../crates/azure-double/tests/app_configuration.rs "a_quoted_wildcard_is_the_wildcard_as_microsoft_documents") [✅](../../../crates/azure-double/tests/app_configuration.rs "reads_deletes_and_locks_follow_both_conditions") | [DeleteLock](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1448)<br>`DELETE /locks/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_description_is_kept_by_reads_locks_and_revisions") [✅](../../../crates/azure-double/tests/app_configuration.rs "every_write_of_a_key_value_is_a_revision") [✅](../../../crates/azure-double/tests/app_configuration.rs "filters_follow_the_documented_wildcards_and_refuse_the_rest") [✅](../../../crates/azure-double/tests/app_configuration.rs "paging_continues_when_key_values_change_between_pages") | [GetRevisions](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1579)<br>`GET /revisions` |
| ❌ | [GetKeys](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L65)<br>`GET /keys` |
| ❌ | [CheckKeys](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L140)<br>`HEAD /keys` |
| ❌ | [CheckKeyValues](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L408)<br>`HEAD /kv` |
| ❌ | [CheckKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L984)<br>`HEAD /kv/{key}` |
| ❌ | [GetLabels](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1162)<br>`GET /labels` |
| ❌ | [CheckLabels](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1266)<br>`HEAD /labels` |
| ❌ | [GetOperationDetails](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1538)<br>`GET /operations` |
| ❌ | [CheckRevisions](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1753)<br>`HEAD /revisions` |
| ❌ | [GetSnapshots](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1917)<br>`GET /snapshots` |
| ❌ | [CheckSnapshots](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2119)<br>`HEAD /snapshots` |
| ❌ | [GetSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2172)<br>`GET /snapshots/{name}` |
| ❌ | [CreateSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2360)<br>`PUT /snapshots/{name}` |
| ❌ | [UpdateSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2443)<br>`PATCH /snapshots/{name}` |
| ❌ | [CheckSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2542)<br>`HEAD /snapshots/{name}` |
<!-- operations:end -->
