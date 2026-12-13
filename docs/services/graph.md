# Microsoft Graph

The Microsoft Graph emulator in Azure Double answers the directory reads that a .NET application makes through the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 API: users, groups, their direct and nested memberships, and the membership check actions. It reads one shared tenant that a test seeds through the management API, so the test controls every user, group, and membership the application sees. [Microsoft Graph in the `azure-double` executable](../graph.md) describes the routes, query options, and local token validation in detail.

## What it emulates

The emulator serves Microsoft Graph API version `v1.0` on the listener that `azure-double start` reports as `graph`. The last six operations in the table are sign-in authority requests that the application makes before it calls Microsoft Graph. The emulator doesn't serve them.

| Operation | Request | In Azure Double | Microsoft documentation |
|---|---|---|---|
| `users.user.ListUser` | `GET /v1.0/users` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0) |
| `users.user.GetUser` | `GET /v1.0/users/{user-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) |
| `groups.group.ListGroup` | `GET /v1.0/groups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-list?view=graph-rest-1.0) |
| `groups.group.GetGroup` | `GET /v1.0/groups/{group-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/group-get?view=graph-rest-1.0) |
| `me.user.GetUser` | `GET /v1.0/me` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) |
| `directoryObjects.directoryObject.GetDirectoryObject` | `GET /v1.0/directoryObjects/{directoryObject-id}` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-get?view=graph-rest-1.0) |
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

Microsoft.Graph 5.99.0 sends requests to its default base URL, `https://graph.microsoft.com/v1.0`. The acceptance tests keep that URL and change only where the connection goes:

1. Start Azure Double with an HTTPS listener for `graph.microsoft.com`, as [Serve a listener over HTTPS](../cli.md#serve-a-listener-over-https) describes.
2. Resolve `graph.microsoft.com` to the listener. Run `azure-double hosts apply`, as [Reach Azure Double at public host names](../cli.md#reach-azure-double-at-public-host-names) describes, or give the client an `HttpClient` whose [SocketsHttpHandler.ConnectCallback](https://learn.microsoft.com/en-us/dotnet/api/system.net.http.socketshttphandler.connectcallback) connects to the listener's loopback address and port.
3. Trust the certificate's root in the test process only, and keep certificate validation enabled.
4. Pass that `HttpClient` and an authentication provider to the `GraphServiceClient` constructor. Each request carries a bearer token that the emulator validates, as [Local authentication](../graph.md#local-authentication) describes.

| Package | Version | Setting that reaches the emulator |
|---|---|---|
| Microsoft.Graph | 5.99.0 | The `HttpClient` passed to the `GraphServiceClient` constructor, with the default base URL and `graph.microsoft.com` resolved to the listener. |
| Microsoft.Kiota.Abstractions | 1.22.0 | None of its own. It builds the requests that Microsoft.Graph sends. |
| Microsoft.Kiota.Http.HttpClientLibrary | 1.17.1 | None of its own. It sends Microsoft.Graph's requests over the same `HttpClient` and retries throttled requests. |
| Microsoft.Identity.Client | 4.90.0 | None. It requests tokens from a sign-in authority, which the Microsoft Entra authority listener serves rather than the Graph listener. |
| Microsoft.Identity.Client | 4.90.1 | None, for the same reason. |
| Azure.Identity | 1.17.2 | None, for the same reason. |
| Azure.Identity | 1.21.0 | None, for the same reason. |
| Microsoft.Identity.Web | 4.16.1 | None, for the same reason. |
| Microsoft.Identity.Web.TokenCache | 4.16.1 | None. It caches tokens that a sign-in authority issued. |
| Microsoft.AspNetCore.Authentication.OpenIdConnect | 10.0.0 | None. It signs users in through a sign-in authority. |

The Microsoft Entra authority listener issues tokens. The Graph acceptance suite uses a test issuer instead: a test signs its own tokens with a test issuer that serves OpenID Connect discovery and signing keys over HTTPS, and sets `AZURE_DOUBLE_GRAPH_AUTHORITY` to that issuer's origin. The [acceptance tests](../../tests/acceptance/graph/Program.cs) do this without patching or wrapping any client.

## Coverage

The acceptance run sent each supported scenario's requests through Microsoft.Graph 5.99.0 to the built executable. The table is generated from the scope, discovery, scenario, build, and acceptance records.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `read-directory-resources` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `lookup-groups` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `lookup-absent-group` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `lookup-member-and-guest-users` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `read-direct-and-transitive-memberships` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `check-transitive-group-subset` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `check-no-matching-memberships` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `get-transitive-group-ids` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `follow-collection-continuations` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `read-own-profile-over-trusted-https` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `reject-invalid-authentication` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `read-missing-user-error` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `reject-app-only-own-profile` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `injected-throttling-envelope` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `retry-throttling-and-recover` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `exhaust-throttling-retries` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `reflect-shared-tenant-edits` | Supported | Required. Acceptance: passed with Microsoft.Graph 5.99.0, Microsoft.Kiota.Http.HttpClientLibrary 1.17.1. |
| `check-more-than-twenty-groups` | Not implemented | The checkMemberGroups documentation permits up to 20 group IDs but does not define the response above 20. No Azure reference run is authorized. Source: https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0 |
| `get-member-groups-over-result-limit` | Not implemented | The Learn page and pinned OpenAPI description disagree on the result-limit error code, and no Azure reference run is authorized. Source: https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0 |
| `continue-membership-post-results` | Not implemented | The pinned OpenAPI description marks these operations pageable, but the operation documentation does not define continuation method, body or token rules. Source: https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml |
| `app-only-own-profile-exact-error` | Supported | Required. Application-only `GET /me` answers 400 `BadRequest` with "/me request is only valid with delegated authentication flow." Sources: https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163 and https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681 |
| `membership-target-missing-exact-error` | Not implemented | The documented error guidance does not establish the exact error code for a missing membership action target. Sources: https://learn.microsoft.com/en-us/graph/errors and https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0 |
| `check-duplicate-and-invalid-group-ids` | Not implemented | The checkMemberGroups documentation warns that invalid IDs can fail the request but does not establish duplicate handling or exact malformed-ID responses. Source: https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0 |
| `principal-filter-collation-and-malformation` | Not implemented | The user and advanced-query documentation describes filtering forms but does not determine property collation or the exact malformed-filter error. Sources: https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0 and https://learn.microsoft.com/en-us/graph/aad-advanced-queries |
| `supplied-seed-route-permissions` | Not implemented | The supplied seed lacks permissions required by some routes, and the locked validation does not establish full enforcement or exact wire errors. Sources: https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0 and https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0 |
| `conditional-access-challenge-selection` | Not implemented | Microsoft documentation describes both 401 claims challenges and 403 insufficient_claims responses but does not establish the selection conditions for this scenario. Sources: https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge and https://learn.microsoft.com/en-us/graph/errors |
| Scenarios need directory roles, wids, federatedIdentityCredentials or signInSessionsValidFromDateTime. | Unsupported | The supplied shared tenant store does not model these fields or resource types. Scenarios requiring them cannot receive fabricated values or memberships. Sources: steps\select-scope\5; https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0; https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0; https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml |
| The application signs in, obtains tokens, reads signing keys and signs out. | Unsupported | [Fake only what tests need](../design/principles.md#p8-fake-only-what-tests-need): retain these dependencies in discovery without implementing another identity provider in Graph. Azure Monitor tokens and workload federation also belong to the identity build. Sources: https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc — endpoint overview; retrieved 2026-12-12; https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs — instance discovery api-version=1.1 |
<!-- coverage-matrix:end -->

## Seed and inspect data

A test seeds users, groups, and memberships with one tenant document through the [management API](../management.md#tenants), then reads them back through the CLI or through Microsoft Graph. The Portal has no Microsoft Graph page; its [Overview and About pages](../portal.md) show runtime status only.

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

4. Read them through Microsoft Graph with a bearer token from the test issuer, such as `GET /v1.0/users/6c59d957-25f0-4222-b959-c738fcc2598e/transitiveMemberOf`, which lists the Testers group. Without a valid token, the emulator answers `401` with a Graph error and no user data:

   ```console
   $ curl -sS -i http://127.0.0.1:62321/v1.0/users
   HTTP/1.1 401 Unauthorized
   content-type: application/json
   request-id: 7eb10839fdb62e9e10e7f929147e3e9e
   content-length: 283
   date: Sat, 12 Dec 2026 15:28:01 GMT

   {"error":{"code":"InvalidAuthenticationToken","innerError":{"client-request-id":null,"date":"2026-12-12T15:28:01.7739276Z","request-id":"7eb10839fdb62e9e10e7f929147e3e9e"},"message":"The bearer token is missing or invalid. Supply a valid token from the configured local authority."}}
   ```

A change made through the management API, such as `azure-double tenant resource set` or `delete`, appears in the next Graph request. To test throttling, add a fault rule as [Throttle Microsoft Graph](../management.md#throttle-microsoft-graph) describes.

## Differences from Azure

- The emulator doesn't sign users in or issue tokens. Discovery, signing key, authorization, token, sign-out, and instance discovery requests go to a sign-in authority, which the Microsoft Entra authority listener serves. The Graph acceptance suite supplies its own test issuer.
- Token validation follows emulator-only rules. Microsoft states that real Microsoft Graph tokens use proprietary validation, so don't use these rules as production guidance.
- Only the reads and membership actions in the operations table are served. Graph write requests aren't served; a test changes data through the management API.
- Collection filters accept string equality joined by `or` on `displayName`, `mailNickname`, `mail`, `userPrincipalName`, and `onPremisesUserPrincipalName`, with `$select`, `$top`, and `$count`. Filter case rules and malformed-filter errors aren't emulated.
- `checkMemberGroups` accepts at most 20 distinct existing group IDs. More than 20 IDs, duplicate or invalid IDs, and `getMemberGroups` results above its documented limit get an emulator `NotImplemented` error instead of Azure's response.
- `checkMemberGroups` and `getMemberGroups` return no continuation link.
- A missing user returns `404` with a Graph error. The exact error code for a missing membership action target isn't established.
- Route-specific permission checks and conditional access challenges aren't emulated.
- Directory roles, `wids`, `federatedIdentityCredentials`, and `signInSessionsValidFromDateTime` aren't modeled, so memberships never include directory roles.
- The Portal has no Microsoft Graph page.