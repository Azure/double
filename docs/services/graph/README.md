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

Use Azure Double's [Microsoft Entra ID authority listener](../entra/README.md) for normal local sign-in and token issuance. Send the resulting Graph access token as a bearer token to the separate Graph listener. Graph uses the local authority by default; no separate issuer is required. The [Getting Started group-membership walkthrough](../../getting-started.md#try-it-check-a-group-membership) gets a token from the local authority with `client_credentials` and calls `/v1.0/users/{user-id}/checkMemberGroups` on Graph. That application token isn't for `/me`.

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
| Microsoft.AspNetCore.Authentication.OpenIdConnect | 10.0.0 | None. It signs users in through a sign-in authority. |

### Isolate Graph token validation

Use a separate fixture issuer when the test needs to control token claims and signatures rather than exercise Entra sign-in. The [Graph acceptance suite](routes.md#coverage) signs its own tokens, serves discovery and signing keys over HTTPS, and points Graph at that issuer with `AZURE_DOUBLE_GRAPH_AUTHORITY`. The suite gives Azure Double the fixture issuer's root with `--trust-root <issuer-root.pem>`. The client still trusts the Azure Double installation root for Graph HTTPS; in external suite mode, `GRAPH_PRODUCT_ROOT` points to that exported root file.

## Coverage

The matrix describes the supplied Graph test cases. [Differences from Azure](#differences-from-azure) explains how tenant import differs from the Graph API surface.

<!-- coverage-matrix:start -->
Each required row cites the contract and the executable assertion in the Microsoft.Graph 5.99.0 acceptance suite. The suite's [required list](../../../tests/acceptance/graph/suite.toml) and [locked expectations](../../../tests/acceptance/graph/pack.json) define the cases. The citations identify tests, not run results. No revision-specific run result is verified here, and no scenario has been compared against a live Azure tenant.

| Behavior | Status | Contract | Assertion | Azure validation |
|---|---|---|---|---|
| `read-directory-resources` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L66-L86), [v1 token](../../../tests/acceptance/graph/Program.cs#L325-L335) | Open |
| `lookup-groups` | Supported | [GroupsRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Groups/GroupsRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L88-L109) | Open |
| `lookup-absent-group` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L111-L121) | Open |
| `lookup-member-and-guest-users` | Supported | [UsersRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Users/UsersRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L123-L153) | Open |
| `read-direct-and-transitive-memberships` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L155-L167) | Open |
| `check-transitive-group-subset` | Supported | [CheckMemberGroupsPostResponse.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Users/Item/CheckMemberGroups/CheckMemberGroupsPostResponse.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L169-L185) | Open |
| `check-no-matching-memberships` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L187-L195) | Open |
| `get-transitive-group-ids` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L197-L211) | Open |
| `read-own-group-memberships` | Supported | [getMemberGroups HTTP request](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0#http-request) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L213-L239) | Open |
| `follow-collection-continuations` | Supported | [BaseCollectionPaginationCountResponse.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Models/BaseCollectionPaginationCountResponse.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L241-L292) | Open |
| `read-own-profile-over-trusted-https` | Supported | [MeRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Me/MeRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L294-L309), [v1 token](../../../tests/acceptance/graph/Program.cs#L311-L323) | Open |
| `reject-invalid-authentication` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L353-L365), [v1 token](../../../tests/acceptance/graph/Program.cs#L337-L351) | Open |
| `read-missing-user-error` | Supported | [Learn troubleshooting article](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L367-L385) | Open |
| `read-missing-membership-target` | Supported | [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L403-L408) | Open |
| `read-default-user-properties` | Supported | [List users, optional query parameters](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L410-L427) | Open |
| `reject-single-user-properties-on-user-list` | Supported | [List users, response](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#response) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L429-L440) | Open |
| `reject-app-only-own-profile` | Supported | [MeRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/Me/MeRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L442-L448) | Open |
| `app-only-own-profile-exact-error` | Supported | [msgraph-sdk-php#1163](https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L450-L461) | Open |
| `injected-throttling-envelope` | Supported | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L463-L481) | Open |
| `retry-throttling-and-recover` | Supported | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L483-L492) | Open |
| `exhaust-throttling-retries` | Supported | [RetryHandler.cs](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/RetryHandler.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L494-L505) | Open |
| `reflect-shared-tenant-edits` | Supported | [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L507-L524) | Open |
| `lookup-service-principal-by-name` | Supported | [servicePrincipal properties](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal?view=graph-rest-1.0#properties) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L553-L564) | Open |
| `read-service-principal-by-id` | Supported | [ServicePrincipalItemRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipals/Item/ServicePrincipalItemRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L566-L572) | Open |
| `read-service-principal-by-app-id` | Supported | [ServicePrincipalsWithAppIdRequestBuilder.cs](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipalsWithAppId/ServicePrincipalsWithAppIdRequestBuilder.cs) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L574-L579) | Open |
| `reject-roleless-other-service-principal` | Supported | [JSON batching example](https://learn.microsoft.com/en-us/graph/json-batching#example-json-batch-response) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L581-L594) | Open |
| `read-missing-service-principal-app-id` | Supported | [ApplicationService.ts](https://github.com/microsoft/SharePoint-Embedded-VS-Code-Extension/blob/b93365a6f4cf265bae2c7697689f41d33f9b332e/src/services/Graph/ApplicationService.ts#L806-L813) | [Program.cs](../../../tests/acceptance/graph/Program.cs#L596-L608) | Open |
| `check-more-than-twenty-groups` | Not implemented | The checkMemberGroups documentation permits up to 20 group IDs but does not define the response above 20. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Source](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `get-member-groups-over-result-limit` | Not implemented | The Learn page and pinned OpenAPI description disagree on the result-limit error code. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Source](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0). |
| `continue-membership-post-results` | Not implemented | The pinned OpenAPI description marks these operations pageable, but does not define continuation method, body or token rules. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Source](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml). |
| `membership-target-missing-exact-error` | Not implemented | The documented error guidance does not establish the exact error code for a missing membership action target; the emulator answers `501 NotImplemented`. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Sources](https://learn.microsoft.com/en-us/graph/errors), [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `check-duplicate-and-invalid-group-ids` | Not implemented | The checkMemberGroups documentation warns that invalid IDs can fail the request but does not establish duplicate handling or exact malformed-ID responses. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Source](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0). |
| `principal-filter-collation-and-malformation` | Not implemented | The user and advanced-query documentation describes filtering forms but does not determine property collation or the exact malformed-filter error. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Sources](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0), [advanced queries](https://learn.microsoft.com/en-us/graph/aad-advanced-queries). |
| `supplied-seed-route-permissions` | Not implemented | The supplied seed lacks permissions required by some routes, and the locked validation does not establish full enforcement or exact wire errors. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Sources](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0), [user-list-memberof](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0). |
| `conditional-access-challenge-selection` | Not implemented | Microsoft documentation describes both 401 claims challenges and 403 insufficient_claims responses but does not establish the selection conditions for this scenario. | Not applicable: excluded in `tests/acceptance/graph/suite.toml`. [Sources](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge), [errors](https://learn.microsoft.com/en-us/graph/errors). |
| Scenarios need directory roles, wids, federatedIdentityCredentials or signInSessionsValidFromDateTime. | Unsupported | The supplied shared tenant store does not model these fields or resource types. Scenarios requiring them cannot receive fabricated values or memberships. | Not applicable: out of scope. [Sources](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0), [user resource](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0), [OpenAPI description](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml). |
| The application signs in, obtains tokens, reads signing keys and signs out. | Unsupported | [Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need): retain these dependencies in discovery without implementing another identity provider in Graph. Azure Monitor tokens and workload federation also belong to the identity build. | Not applicable: out of scope. [OIDC protocols](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc), retrieved 2026-12-12; [instance discovery](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs), api-version=1.1. |
<!-- coverage-matrix:end -->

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
- A missing user or service principal returns `404` with a Graph error. The exact error code for a missing membership action target isn't established.
- Route-specific permission checks and conditional access challenges aren't emulated. An application token without `roles` reads only its own service principal, and gets Microsoft Graph's `403 Authorization_RequestDenied` for every other request, including a filter that matches nothing. On `/me` and its membership forms it gets the `400 BadRequest` every application token gets there.
- A service principal list whose `$select` names `keyCredentials` returns each certificate's `key`, as List servicePrincipals documents, although the keyCredential resource page limits the key to single reads. See [routes](routes.md#routes-and-queries).
- Membership responses never include directory roles, and the Graph listener does not expose `wids`, `signInSessionsValidFromDateTime`, or `federatedIdentityCredentials`. Tenant import accepts `federatedIdentityCredentials` on an application, but the authority does not accept federated client assertions.
- The Portal has no Microsoft Graph page.