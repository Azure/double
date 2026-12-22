# Microsoft Graph

The Microsoft Graph emulator in Azure Double answers the directory reads that a .NET application makes through the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 API: users, groups, service principals, their direct and nested memberships, and the membership check actions. Each request reads the tenant that its access token's `tid` claim names. A test loads that tenant through the [management API](../../management.md#tenants), so the test controls every user, group, and membership the application sees. [Microsoft Graph in the `azure-double` executable](routes.md) describes the routes, query options, and local token validation in detail.

## What it emulates

The emulator serves Microsoft Graph API version `v1.0` on the listener that `azure-double start` reports as `graph`. The last six operations in the table are sign-in authority requests that the application makes before it calls Microsoft Graph. The emulator doesn't serve them.

For the signed-in user's memberships, see [Routes and queries](routes.md#routes-and-queries) for `GET /v1.0/me/memberOf`, `POST /v1.0/me/checkMemberGroups`, and `POST /v1.0/me/getMemberGroups`. Like `GET /v1.0/me`, all three require a delegated token.

| Operation | Request | In Azure Double | Microsoft documentation |
|---|---|---|---|
| `users.user.ListUser` | `GET /v1.0/users` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0) |
| `users.user.GetUser` | `GET /v1.0/users/{user-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) |
| `groups.group.ListGroup` | `GET /v1.0/groups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-list?view=graph-rest-1.0) |
| `groups.group.GetGroup` | `GET /v1.0/groups/{group-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-get?view=graph-rest-1.0) |
| `me.user.GetUser` | `GET /v1.0/me` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) |
| `directoryObjects.directoryObject.GetDirectoryObject` | `GET /v1.0/directoryObjects/{directoryObject-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-get?view=graph-rest-1.0) |
| `servicePrincipals.servicePrincipal.ListServicePrincipal` | `GET /v1.0/servicePrincipals` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0) |
| `servicePrincipals.servicePrincipal.GetServicePrincipal` | `GET /v1.0/servicePrincipals/{servicePrincipal-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0) |
| `servicePrincipals.servicePrincipal.GetServicePrincipalByAppId` | `GET /v1.0/servicePrincipals(appId='{appId}')` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0) |
| `users.ListMemberOf` | `GET /v1.0/users/{user-id}/memberOf` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) |
| `users.ListTransitiveMemberOf` | `GET /v1.0/users/{user-id}/transitiveMemberOf` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-list-transitivememberof?view=graph-rest-1.0) |
| `groups.ListMemberOf` | `GET /v1.0/groups/{group-id}/memberOf` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-list-memberof?view=graph-rest-1.0) |
| `groups.ListTransitiveMemberOf` | `GET /v1.0/groups/{group-id}/transitiveMemberOf` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-list-transitivememberof?view=graph-rest-1.0) |
| `users.user.checkMemberGroups` | `POST /v1.0/users/{user-id}/checkMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) |
| `directoryObjects.directoryObject.checkMemberGroups` | `POST /v1.0/directoryObjects/{directoryObject-id}/checkMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) |
| `groups.group.checkMemberGroups` | `POST /v1.0/groups/{group-id}/checkMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) |
| `users.user.getMemberGroups` | `POST /v1.0/users/{user-id}/getMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) |
| `directoryObjects.directoryObject.getMemberGroups` | `POST /v1.0/directoryObjects/{directoryObject-id}/getMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) |
| `groups.group.getMemberGroups` | `POST /v1.0/groups/{group-id}/getMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) |
| `OpenID Connect discovery` | `GET /{tenant}/v2.0/.well-known/openid-configuration` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc#fetch-the-openid-configuration-document) |
| `Fetch signing keys from the discovery document's jwks_uri` | `GET /{tenant}/discovery/v2.0/keys` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `OAuth authorization request` | `GET /{tenant}/oauth2/v2.0/authorize` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `OAuth token request: client_credentials and authorization_code` | `POST /{tenant}/oauth2/v2.0/token` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `OpenID Connect sign-out` | `GET /{tenant}/oauth2/v2.0/logout` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `MSAL instance discovery` | `GET /common/discovery/instance` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) |

## Point a client at the emulator

Use Azure Double's [Microsoft Entra ID authority listener](../entra/README.md) for normal local sign-in and token issuance. Send the resulting Graph access token as a bearer token to the separate Graph listener. Graph uses the local authority by default; no separate issuer is required. The [group-membership walkthrough](../../building.md#try-it-check-a-group-membership) in Build from source gets a token from the local authority with `client_credentials` and calls `/v1.0/users/{user-id}/checkMemberGroups` on Graph. That application token isn't for `/me`.

To point the released Microsoft.Graph 5.99.0 client at the local HTTPS listener:

1. Start Azure Double with a Graph HTTPS listener at `localhost`, as [Serve a listener over HTTPS](../../cli.md#serve-a-listener-over-https) describes.
2. Use the HTTPS URL that `start` reports for Graph, including the port, and append `/v1.0` for the SDK base URL.
3. Configure the test client's `HttpClient` to trust the installation root from `azure-double certificate export` without changing system trust or disabling certificate validation.
4. Pass the configured `HttpClient`, authentication provider, and `baseUrl` to the `GraphServiceClient` constructor. Each request carries a bearer token that the emulator validates, as [Local authentication](routes.md#local-authentication) describes.

| Package | Version | Setting that reaches the emulator |
|---|---|---|
| Microsoft.Graph | 5.99.0 | The `GraphServiceClient` constructor takes the configured `HttpClient` and an explicit localhost HTTPS `baseUrl`. |
| Microsoft.Kiota.Abstractions | 1.17.1 | None of its own. It builds the requests that Microsoft.Graph sends. |
| Microsoft.Kiota.Http.HttpClientLibrary | 1.17.1 | None of its own. It sends Microsoft.Graph's requests over the same `HttpClient` and retries throttled requests. |
| Microsoft.Identity.Client | 4.90.0 | None. It requests tokens from a sign-in authority, which the Microsoft Entra authority listener serves rather than the Graph listener. |
| Microsoft.Identity.Client | 4.90.1 | None, for the same reason. |
| Azure.Identity | 1.17.2 | None, for the same reason. |
| Azure.Identity | 1.21.0 | None, for the same reason. |
| Microsoft.Identity.Web | 4.16.1 | None, for the same reason. |
| Microsoft.Identity.Web.TokenCache | 4.16.1 | None. It caches tokens that a sign-in authority issued. |
| msgraph-sdk | 1.68.0 | The `GraphRequestAdapter` takes an `httpx.AsyncClient` with the local `base_url` and root, and an authentication provider that supplies the access token. |
| Microsoft.AspNetCore.Authentication.OpenIdConnect | 10.0.0 | None. It signs users in through a sign-in authority. |

### Use the Python SDK

The Python suite configures the released Microsoft Graph SDK for Python 1.68.0 like this:

1. Create an `httpx.AsyncClient` that verifies certificates against the installation root and has `base_url` set to the Graph URL with `/v1.0`, and add the SDK's middleware with `GraphClientFactory.create_with_default_middleware`.
2. Create a `BaseBearerTokenAuthenticationProvider` whose token provider supplies the access token and allows the host `localhost`.
3. Pass the provider and the client to `GraphRequestAdapter`, and the adapter to `GraphServiceClient`.

The suite's token comes from a test issuer that the product trusts through `AZURE_DOUBLE_GRAPH_AUTHORITY`. It doesn't cover sign-in with Azure Identity. [#389](https://github.com/Azure/double/issues/389) reviews the decision about clients that sign in only with instance discovery off.

### Accept the Azure CLI's Graph token

The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli) 2.94.1 uses a registered cloud's `--endpoint-microsoft-graph-resource-id` as both the Graph address and the token resource: [`GraphClient`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L34-L44) asks for the scope `<endpoint>/.default` and sends requests to the endpoint without its final `/`. With the `az cloud register` command that `azure-double start` prints, that endpoint is the Graph listener's origin, such as `https://localhost:7403/`. Microsoft Graph therefore accepts a token whose `aud` is the Graph listener's origin, with or without its final slash, as [Local authentication](routes.md#local-authentication) describes. Microsoft Graph [national cloud deployments](https://learn.microsoft.com/en-us/graph/deployments) each serve Graph at their own endpoint, which is the endpoint clients request tokens for; Azure Double treats its local Graph origin the same way. Real Microsoft Graph has no local origin, so only Azure Double has this rule. [Sign in with the Azure CLI](../arm/README.md#sign-in-with-the-azure-cli) gives the whole sign-in.

For the authority to issue that token, import the tenant with the Microsoft Graph service principal listing the Graph listener's origin in `servicePrincipalNames`, with and without its final slash, besides `https://graph.microsoft.com` and `00000003-0000-0000-c000-000000000000`. A token request for `https://localhost:7403//.default` then returns `200` with an `access_token` whose `aud` is `https://localhost:7403/`. Without that entry, the request fails with `invalid_scope` and "The resource is not imported."

### Isolate Graph token validation

Use a separate fixture issuer when the test needs to control token claims and signatures rather than exercise Entra sign-in. The [Graph acceptance suite](routes.md#coverage) signs its own tokens, serves discovery and signing keys over HTTPS, and points Graph at that issuer with `AZURE_DOUBLE_GRAPH_AUTHORITY`. The suite gives Azure Double the fixture issuer's root with `--trust-root <issuer-root.pem>`. The client still trusts the Azure Double installation root for Graph HTTPS; in external suite mode, `GRAPH_PRODUCT_ROOT` points to that exported root file.

## Coverage

The matrix describes the supplied Graph test cases. [Differences from Azure](#differences-from-azure) explains how tenant import differs from the Graph API surface.

The [required list](../../../tests/acceptance/graph/suite.toml) and [locked expectations](../../../tests/acceptance/graph/pack.json) define the Microsoft.Graph 5.99.0 scenarios. No acceptance run is recorded for them, so each Supported row says `Acceptance: not run`.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `read-directory-resources` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `lookup-groups` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `lookup-absent-group` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `lookup-member-and-guest-users` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-direct-and-transitive-memberships` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `check-transitive-group-subset` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `check-no-matching-memberships` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `get-transitive-group-ids` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-own-group-memberships` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `follow-collection-continuations` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-own-profile-over-trusted-https` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reject-invalid-authentication` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-missing-user-error` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reproduce-request-ids-from-seed` | Supported | Optional. Acceptance: not run. [Details](#coverage-details) |
| `read-missing-membership-target` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-default-user-properties` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reject-single-user-properties-on-user-list` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reject-app-only-own-profile` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `app-only-own-profile-exact-error` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `injected-throttling-envelope` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `retry-throttling-and-recover` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `exhaust-throttling-retries` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reflect-shared-tenant-edits` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `lookup-service-principal-by-name` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `filter-service-principals-by-app-id` | Supported | Optional. Acceptance: not run. [Details](#coverage-details) |
| `follow-service-principal-continuations` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `project-service-principal-certificates` | Supported | Optional. Acceptance: not run. [Details](#coverage-details) |
| `read-service-principal-by-id` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-service-principal-by-app-id` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `reject-roleless-other-service-principal` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `read-missing-service-principal-app-id` | Supported | Required. Acceptance: not run. [Details](#coverage-details) |
| `check-more-than-twenty-groups` | Not implemented | The checkMemberGroups documentation permits up to 20 group IDs but does not define the response above 20. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Source: [directoryobject-checkmembergroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `get-member-groups-over-result-limit` | Not implemented | The Learn page and pinned OpenAPI description disagree on the result-limit error code. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Source: [directoryobject-getmembergroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0). |
| `continue-membership-post-results` | Not implemented | The pinned OpenAPI description marks these operations pageable, but does not define continuation method, body or token rules. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Source: [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml). |
| `membership-target-missing-exact-error` | Not implemented | The documented error guidance does not establish the exact error code for a missing membership action target; the emulator answers `501 NotImplemented`. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Sources: [errors](https://learn.microsoft.com/en-us/graph/errors), [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `check-duplicate-and-invalid-group-ids` | Not implemented | The checkMemberGroups documentation warns that invalid IDs can fail the request but does not establish duplicate handling or exact malformed-ID responses. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Source: [directoryobject-checkmembergroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `principal-filter-collation-and-malformation` | Not implemented | The user and advanced-query documentation describes filtering forms but does not determine property collation or the exact malformed-filter error. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Sources: [user](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0), [advanced queries](https://learn.microsoft.com/en-us/graph/aad-advanced-queries). |
| `supplied-seed-route-permissions` | Not implemented | The supplied seed lacks permissions required by some routes, and the locked validation does not establish full enforcement or exact wire errors. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Sources: [directoryobject-checkmembergroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0), [user-list-memberof](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0). |
| `conditional-access-challenge-selection` | Not implemented | Microsoft documentation describes both 401 claims challenges and 403 insufficient_claims responses but does not establish the selection conditions for this scenario. Excluded in the [Graph suite](../../../tests/acceptance/graph/suite.toml). Sources: [claims-challenge](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge), [errors](https://learn.microsoft.com/en-us/graph/errors). |
| Service principal `customSecurityAttributes` | Unsupported | Reads omit `customSecurityAttributes`, and selecting it answers `501 NotImplemented` on the list and both single-read routes: the resource contract requires explicit selection and separate authorization, which Azure Double doesn't model. Sources: [Pinned resource contract: selection and authorization](https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/00334ab9285742532d79551798d86e1739121b93/api-reference/v1.0/resources/serviceprincipal.md#properties) [Details](#coverage-details) |
| Scenarios need directory roles, wids, federatedIdentityCredentials or signInSessionsValidFromDateTime. | Unsupported | The supplied shared tenant store does not model these fields or resource types. Scenarios requiring them cannot receive fabricated values or memberships. Sources: [user-list-memberof](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0); [user resource](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0); [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) |
| The application signs in, obtains tokens, reads signing keys and signs out. | Unsupported | [Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need): retain these dependencies in discovery without implementing another identity provider in Graph. Azure Monitor tokens and workload federation also belong to the identity build. Sources: [OIDC protocols](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc), retrieved 2026-12-12; [instance discovery](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs), api-version=1.1 |
<!-- coverage-matrix:end -->

### Coverage details

Each row here gives the contract a matrix row follows, the tests that assert it, and whether a live Azure tenant confirms it. Links to `Program.cs` identify released-client assertions; links marked HTTP identify direct requests to Azure Double, not released-client runs. These citations identify tests, not run results or comparisons against a live Azure tenant.

| Behavior | Contract | Assertion | Azure validation |
|---|---|---|---|
| `read-directory-resources` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L66-L86), [v1 token](../../../tests/acceptance/graph/Program.cs#L325-L335) | Open |
| `lookup-groups` | [GroupsRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Groups/GroupsRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L88-L109) | Open |
| `lookup-absent-group` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L111-L121) | Open |
| `lookup-member-and-guest-users` | [UsersRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Users/UsersRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L123-L153) | Open |
| `read-direct-and-transitive-memberships` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L155-L167) | Open |
| `check-transitive-group-subset` | [CheckMemberGroupsPostResponse.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Users/Item/CheckMemberGroups/CheckMemberGroupsPostResponse.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L169-L185) | Open |
| `check-no-matching-memberships` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L187-L195) | Open |
| `get-transitive-group-ids` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L197-L211) | Open |
| `read-own-group-memberships` | [Pinned getMemberGroups operation](https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/27cf2238ad4c0775d467133fb79bc5f6068a9814/api-reference/v1.0/api/directoryobject-getmembergroups.md#http-request) for the delegated call; [Graph 5.99.0 MeRequestBuilder][me-builder] and [GET /me report](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681) for the application-only error that the emulator extends to membership forms | [Program.cs: delegated](../../../tests/acceptance/graph/Program.cs#L213-L225), [Program.cs: app-only](../../../tests/acceptance/graph/Program.cs#L226-L239), [HTTP: application token without roles](../../../crates/azure-double/tests/graph_service_principals.rs#L540-L605) | Open |
| `follow-collection-continuations` | [BaseCollectionPaginationCountResponse.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Models/BaseCollectionPaginationCountResponse.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L241-L292) | Open |
| `read-own-profile-over-trusted-https` | [MeRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Me/MeRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L294-L309), [v1 token](../../../tests/acceptance/graph/Program.cs#L311-L323) | Open |
| `reject-invalid-authentication` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L353-L365), [v1 token](../../../tests/acceptance/graph/Program.cs#L337-L351) | Open |
| `read-missing-user-error` | [Learn troubleshooting article](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L367-L385) | Open |
| `reproduce-request-ids-from-seed`: header and body `request-id` match, consecutive errors differ, and two fresh starts with the same seed return the same identifiers | [`AZURE_DOUBLE_GRAPH_SEED`](routes.md#local-authentication) and [InnerError.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Models/ODataErrors/InnerError.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L650-L681), [unit: identifiers follow the seed](../../../crates/azure-double/src/graph.rs). Excluded from the acceptance check, which starts one product for the suite; it runs when the suite starts the product itself. | Open |
| `read-missing-membership-target` | [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L403-L408) | Open |
| `read-default-user-properties` | [List users, optional query parameters](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L410-L427) | Open |
| `reject-single-user-properties-on-user-list` | [List users, response](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#response) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L429-L440) | Open |
| `reject-app-only-own-profile` | [MeRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Me/MeRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L442-L448) | Open |
| `app-only-own-profile-exact-error` | [msgraph-sdk-php#1163](https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L450-L461) | Open |
| `injected-throttling-envelope` | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L463-L481) | Open |
| `retry-throttling-and-recover` | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L483-L492) | Open |
| `exhaust-throttling-retries` | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L494-L505) | Open |
| `reflect-shared-tenant-edits` | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L507-L524) | Open |
| `lookup-service-principal-by-name` | [Pinned service principal properties][sp-resource], [Azure CLI 2.94.1 filter][cli-filter] and [Graph 5.99.0 list builder][sp-builder] | [Program.cs](../../../tests/acceptance/graph/Program.cs#L553-L564), [HTTP: `any`, encoding and no match](../../../crates/azure-double/tests/graph_service_principals.rs#L257-L287) | Open |
| `filter-service-principals-by-app-id`: the service principal list's `appId eq` filter joined with `or`, a subset of its documented filters; unsupported filters and options answer `501 NotImplemented` | [Pinned service principal properties][sp-resource] and [list query parameters][sp-list] | [HTTP: alternate-key filter and `or`](../../../crates/azure-double/tests/graph_service_principals.rs#L290-L305), [HTTP: unsupported query options](../../../crates/azure-double/tests/graph_service_principals.rs#L518-L535) | Open |
| `follow-service-principal-continuations`: page size, filtered total and continuation | [Pinned list query parameters][sp-list] and [Graph 5.99.0 list builder][sp-builder] | [Program.cs](../../../tests/acceptance/graph/Program.cs#L574-L612), [HTTP: count header required](../../../crates/azure-double/tests/graph_service_principals.rs#L308-L332) | Open |
| `project-service-principal-certificates`: service principal default and selected certificate projection; the HTTP tests check Azure Double's behavior, not Microsoft's | [Pinned list contract][sp-list], [Get servicePrincipal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0#optional-query-parameters) and [pinned keyCredential properties][key-resource] | [HTTP: default null keys and selected keys on single and list reads](../../../crates/azure-double/tests/graph_service_principals.rs#L407-L474) | Selected list keys unresolved: the list contract documents them, but the keyCredential resource limits them to single-object reads. |
| Service principal `customSecurityAttributes` | [Pinned resource contract: selection and authorization][sp-resource] | [HTTP: default omission and explicit selection rejected](../../../crates/azure-double/tests/graph_service_principals.rs#L335-L360) | Open |
| `read-service-principal-by-id` | [ServicePrincipalItemRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipals/Item/ServicePrincipalItemRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L566-L572) | Open |
| `read-service-principal-by-app-id` | [ServicePrincipalsWithAppIdRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipalsWithAppId/ServicePrincipalsWithAppIdRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L614-L619), [HTTP: both single routes](../../../crates/azure-double/tests/graph_service_principals.rs#L363-L401) | Open |
| `reject-roleless-other-service-principal`: list checks the full filtered result; denying an empty filtered result is an emulator choice | [Pinned list permissions][sp-permissions] and [JSON batching error example](https://learn.microsoft.com/en-us/graph/json-batching#example-json-batch-response) | [Program.cs: allow own single read and deny other](../../../tests/acceptance/graph/Program.cs#L621-L634), [HTTP: own, other, empty and mixed result with `$top=1`](../../../crates/azure-double/tests/graph_service_principals.rs#L540-L605) | Open |
| `read-missing-service-principal-app-id` | [ApplicationService.ts](https://github.com/microsoft/SharePoint-Embedded-VS-Code-Extension/blob/b93365a6f4cf265bae2c7697689f41d33f9b332e/src/services/Graph/ApplicationService.ts#L806-L813) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L636-L648) | Open |

[sp-resource]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/00334ab9285742532d79551798d86e1739121b93/api-reference/v1.0/resources/serviceprincipal.md#properties
[sp-list]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/27cf2238ad4c0775d467133fb79bc5f6068a9814/api-reference/v1.0/api/serviceprincipal-list.md#optional-query-parameters
[sp-permissions]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/27cf2238ad4c0775d467133fb79bc5f6068a9814/api-reference/v1.0/api/serviceprincipal-list.md#permissions-for-specific-scenarios
[key-resource]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/3f81c806141321522239d3961620df39b98efb25/api-reference/v1.0/resources/keycredential.md#properties
[cli-filter]: https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/util.py#L19
[sp-builder]: https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipals/ServicePrincipalsRequestBuilder.cs
[me-builder]: https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Me/MeRequestBuilder.cs

### Python Client

The [Python suite](../../../tests/acceptance/graph/python/suite.toml) runs msgraph-sdk 1.68.0 with an application token from a test issuer, over HTTPS with certificate validation. It covers these three scenarios and no sign-in. The [Python expectations](../../../tests/acceptance/graph/python/pack.json) give each scenario's contract. No acceptance run is recorded here, and none of the scenarios is compared with a live Azure tenant.

| Scenario | Assertion |
|---|---|
| `python-list-groups` | [run.py](../../../tests/acceptance/graph/python/run.py): the 3 seeded groups |
| `python-follow-group-continuation` | [run.py](../../../tests/acceptance/graph/python/run.py): 1 continuation link on the Graph origin |
| `python-read-missing-user-error` | [run.py](../../../tests/acceptance/graph/python/run.py): the 404 `ODataError` with its code, message and inner error |

## Seed and inspect data

A test seeds users, groups, and memberships with one tenant document through the [management API](../../management.md#tenants), then reads them back through the CLI or through Microsoft Graph. The Portal has no Microsoft Graph page; its [Overview and About pages](../../portal.md) show runtime status only.

1. Save this tenant document as `seed.json`. It holds the fictional Contoso organization with one user and one security group that contains the user:

   ```json
   {
     "organization": {
       "id": "975b7a10-c962-476d-89ce-5bbafa8c8941",
       "displayName": "Contoso",
       "verifiedDomains": [
         { "name": "contoso.example", "isDefault": true, "isInitial": true, "type": "Managed" }
       ]
     },
     "users": [
       {
         "id": "6c59d957-25f0-4222-b959-c738fcc2598e",
         "accountEnabled": true,
         "displayName": "Avery Fox",
         "mailNickname": "avery",
         "userPrincipalName": "avery@contoso.example",
         "userType": "Member"
       }
     ],
     "groups": [
       {
         "id": "902b6599-9375-4980-b410-a52ae1d34de9",
         "displayName": "Testers",
         "groupTypes": [],
         "mailEnabled": false,
         "mailNickname": "testers",
         "securityEnabled": true,
         "members@odata.bind": ["directoryObjects/6c59d957-25f0-4222-b959-c738fcc2598e"]
       }
     ]
   }
   ```

2. Import it into the running Azure Double. The command exits with status `0` and prints the counts:

   ```console
   $ azure-double tenant import --document seed.json
   tenant                  975b7a10-c962-476d-89ce-5bbafa8c8941
   displayName             Contoso
   users                   1
   groups                  1
   applications            0
   servicePrincipals       0
   appRoleAssignments      0
   oauth2PermissionGrants  0
   subscriptions           0
   etag                    "1"

   changes:
     {}
   ```

3. Read the stored resources back through the CLI:

   ```console
   $ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection users
   ID                                    DISPLAY-NAME  ETAG
   6c59d957-25f0-4222-b959-c738fcc2598e  Avery Fox     "2"
   $ azure-double tenant resource list --tenant 975b7a10-c962-476d-89ce-5bbafa8c8941 --collection groups
   ID                                    DISPLAY-NAME  ETAG
   902b6599-9375-4980-b410-a52ae1d34de9  Testers       "3"
   ```

4. With a valid Graph bearer token for the loaded tenant, call `GET /v1.0/users/6c59d957-25f0-4222-b959-c738fcc2598e/transitiveMemberOf` on the Graph listener to list the Testers group. Without a valid token, the emulator answers `401` with a Graph error and no user data:

   ```console
   $ curl -sS -i http://127.0.0.1:62321/v1.0/users
   HTTP/1.1 401 Unauthorized
   content-type: application/json
   request-id: 7eb10839fdb62e9e10e7f929147e3e9e
   content-length: 283
   date: Sat, 12 Dec 2026 15:28:01 GMT

   {"error":{"code":"InvalidAuthenticationToken","innerError":{"client-request-id":null,"date":"2026-12-12T15:28:01.7739276Z","request-id":"7eb10839fdb62e9e10e7f929147e3e9e"},"message":"The bearer token is missing or invalid. Supply a valid token from the configured local authority."}}
   ```

A change made through the management API, such as `azure-double tenant resource set` or `delete`, appears in the next Graph request. To test throttling, add a fault rule as [Throttle Microsoft Graph](../../management.md#throttle-microsoft-graph) describes.

## Differences from Azure

- The Graph listener doesn't sign users in or issue tokens. Send sign-in requests to the Microsoft Entra authority listener instead.
- Token validation follows emulator-only rules. Microsoft states that real Microsoft Graph tokens use proprietary validation, so don't use these rules as production guidance.
- Only the reads and membership actions in [Routes and queries](routes.md#routes-and-queries) are served. Graph write requests aren't served; a test changes data through the management API.
- Collection filters accept string equality joined by `or` on `displayName`, `mailNickname`, `mail`, `userPrincipalName`, and `onPremisesUserPrincipalName`, with `$select`, `$top`, and `$count`. Service principal collections filter on `appId` and `servicePrincipalNames/any(c:c eq '<name>')` instead. Filter case rules and malformed-filter errors aren't emulated.
- `checkMemberGroups` accepts at most 20 distinct existing group IDs. More than 20 IDs, duplicate or invalid IDs, and `getMemberGroups` results above its documented limit get an emulator `NotImplemented` error instead of Azure's response.
- `checkMemberGroups` and `getMemberGroups` return no continuation link.
- A supported read that the caller is allowed to make returns `404` if the user or service principal is missing. The exact error code for a missing membership action target isn't established.
- Full route-specific permission checks and conditional access challenges aren't emulated. An application token without Graph roles can list its own service principal only if the full filtered result contains that principal alone. Other supported requests return `403 Authorization_RequestDenied` except supported `/me` forms, which return `400 BadRequest` for every application token. Unsupported query options can return `501 NotImplemented` first. See [local authentication](routes.md#local-authentication).
- Service principal pages contain at most 100 results and `$count=true` requires `ConsistencyLevel: eventual`. Reads omit `customSecurityAttributes` and reject an explicit selection of that property. See [routes and queries](routes.md#routes-and-queries) for projection and the unresolved Microsoft Graph behavior for selected certificate keys on lists.
- Membership responses never include directory roles, and the Graph listener does not expose `wids`, `signInSessionsValidFromDateTime`, or `federatedIdentityCredentials`. Tenant import accepts `federatedIdentityCredentials` on an application, but the authority does not accept federated client assertions.
- The Portal has no Microsoft Graph page.
