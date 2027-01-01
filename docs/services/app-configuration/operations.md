# Operations

[Azure App Configuration](README.md) / Operations

Each section lists the requests of one Azure App Configuration interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Management API

| Request | What it does |
|---|---|
| `POST /api/management/app-configuration/stores`<br>`azure-double app-configuration store create` | Creates a store and its read-write access key.<br>Returns `name`, `endpoint`, and `connectionString`. |
| `azure-double app-configuration store show` | Returns the same fields again. |

The [management reference](../../management-reference.md#azure-double-app-configuration-store-create) lists the fields. A store created with `tenant` and `grants` accepts that tenant's Microsoft Entra tokens, as [Seed test data](seed.md) shows. A store's tenant and grants don't change after it's created.

## Data plane

The listener serves each store at its endpoint, the listener's origin followed by the store's name.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Key-value | `PUT /kv/{key}`: `200` with the key-value. | `GET /kv/{key}`: `200`, or `404` with no body.<br>`DELETE /kv/{key}`: `200` with the key-value, or `204` when none. |
| Lock | `PUT /locks/{key}`: makes the key-value read-only, `200`. | `DELETE /locks/{key}`: clears it, `200`.<br>A missing key-value: `404` with no body. |
| Key-value list | | `GET /kv`: by key and label filters, ordered by key, then label. |
| Revision list | Each write and lock change adds a revision.<br>A delete adds none. | `GET /revisions`: newest first, with the same filters. |

A key-value is identified by its key and label. A request names no label when it leaves `label` out, sends it empty, or sends `%00`.

The store keeps `value`, `content_type`, `description`, and `tags` as the client sent them, so the client reads a feature flag or a Key Vault reference as its typed setting. The store never fetches the referenced secret.

### Conditions

`If-Match` and `If-None-Match` make a write, delete, lock, or unlock conditional, and make `GET /kv/{key}` conditional.

| Header | On a write, delete, lock, or unlock | On `GET /kv/{key}` |
|---|---|---|
| `If-Match: <etag>` | Proceeds only when the ETag matches, else `412` with no body. | `412` with no body when the ETag doesn't match. |
| `If-None-Match: *` | Proceeds only when the key-value doesn't exist, else `412`. | |
| `If-None-Match: <etag>` | Proceeds only when the ETag differs, else `412`. | `304` with no body when the ETag matches. |

A weak ETag, such as `W/"1"`, never satisfies `If-Match`, as [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-13.1.1) says. `"*"` alone means the same as `*`. A write or delete of a locked key-value answers `409`, even when its condition also fails.

### Filters and pages

| Filter | Matches |
|---|---|
| `*`, or no filter | Everything |
| `text*` | Names that start with `text` |
| `*text` or `*text*` | Names that end with or contain `text`, on `GET /revisions` only |
| `a,b` | Either alternative, up to five |
| Empty label, or `%00` | Key-values without a label |

A backslash escapes the next character. `$select` returns only the fields it names, on lists and on `GET /kv/{key}`. A page that has a next page names it in `@nextLink` and in a `Link` header with `rel="next"`, relative to the store's endpoint, with an `after` token. The last page has neither.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Request | `api-version` | | `2026-04-01` only |
| Store | Name | | 5 to 50 letters, digits, and hyphens |
| List | Page size | 100 items | |
| Filter | Alternatives | | Up to five |
| Revision | Retention | Life of the instance | |

### Read-only fields

| Field | Value |
|---|---|
| `etag` | New on each write and lock change; also in the `ETag` header |
| `last_modified` | The [service time](../../management.md#service-time) of the latest change; also in `Last-Modified` |
| `locked` | `true` while the key-value is read-only |

### Authentication

| Scheme | Accepted | Refused |
|---|---|---|
| Connection string | A request signed with the store's secret.<br>[HMAC authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-hmac) describes the signature. | `401` with an `HMAC-SHA256 error="invalid_token"` challenge |
| Microsoft Entra token | A token from the local authority for the store's tenant, over HTTPS.<br>Audience `https://appconfig.azure.com` or the listener's origin. | `401` with a `Bearer error="invalid_token"` challenge |
| Neither | | `401` with `WWW-Authenticate: HMAC-SHA256, Bearer` |

- A token fails when its signature, issuer, audience, or lifetime on the service clock doesn't check out, or when its user or service principal has been deleted from the tenant.
- A token from a tenant other than the store's, or any token when the store has no tenant, gets the `401` that [Microsoft Entra authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad) documents for the wrong issuer.
- A request to a store that doesn't exist answers `401` with an access key, because no store has that key, and `404` with a valid token.

### Data roles

A token's caller needs a data role that the store's grants give to the caller itself or to a group that holds it, directly or [through other groups](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview). [Microsoft Entra authorization](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad) gives the actions of each [built-in role](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/integration):

| Role | ID | Reads key-values and revisions | Writes, deletes, locks, and unlocks |
|---|---|---|---|
| App Configuration Data Owner | `5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b` | Yes | Yes |
| App Configuration Data Reader | `516239f1-63e1-4d78-a4de-a74fb236a071` | Yes | No |

A request that no role allows answers `403` with no body and changes nothing. A request signed with the store's access key needs no role.

### Refused requests

| Request | Answer |
|---|---|
| A write or delete of a locked key-value | `409`, `application/problem+json`, type `https://azconfig.io/errors/key-locked` |
| A key that contains `%`, or is `.` or `..` | `400` |
| An `If-Match` or `If-None-Match` that isn't `*` or a list of quoted ETags | `400` |
| A `*` elsewhere in a filter<br>A trailing backslash<br>A sixth alternative<br>An `after` token that can't be read, or from another store or list | `400`, type `https://azconfig.io/errors/invalid-argument` |
| A repeated `key`, `label`, `$select`, or `after`<br>A `$select` that names an unknown field | `400` |
| No `api-version`, another version, or two different versions | `400`, as [Versioning](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-versioning) documents |
| The `tags` filter or `snapshot` parameter<br>`Accept-Datetime`<br>`If-Match` or `If-None-Match` on `GET /kv`<br>`Range` on `GET /revisions` | `501` with an error that names it |
| Snapshots, the labels list, and the specification's other operations | `501` |

The store ignores `Sync-Token`, because every read already sees every earlier write.

## Microsoft Entra sign-in

The instance's [Microsoft Entra ID](../entra/README.md) authority serves these requests, outside the App Configuration listener.

| Operation | Request | What the client does with it |
|---|---|---|
| [`Token`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) | `POST /{tenant}/oauth2/v2.0/token` | Gets a token for the store |
| [`OpenIdConfiguration`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) | `GET /{tenant}/v2.0/.well-known/openid-configuration` | Finds the authority's endpoints |
| [`InstanceDiscovery`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) | `GET /common/discovery/instance` | Validates the authority |
