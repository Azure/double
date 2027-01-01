# Microsoft Graph

The Microsoft Graph emulator in Azure Double answers the directory reads that a .NET application makes through the [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 API: users, groups, service principals, their direct and nested memberships, and the membership check actions. Each request reads the tenant that its access token's `tid` claim names. A test loads that tenant through the [management API](../../management.md#tenants), so the test controls every user, group, and membership the application sees. [Microsoft Graph in the `azure-double` executable](routes.md) describes the routes, query options, and local token validation in detail.

## What it emulates

The emulator serves Microsoft Graph API version `v1.0` on the listener that `azure-double start` reports as `graph`. The last six operations in the table are sign-in authority requests that the application makes before it calls Microsoft Graph. The emulator doesn't serve them.

For the signed-in user's memberships, see [Routes and queries](routes.md#routes-and-queries) for `GET /v1.0/me/memberOf`, `POST /v1.0/me/checkMemberGroups`, and `POST /v1.0/me/getMemberGroups`. Like `GET /v1.0/me`, all three require a delegated token.

<!-- table:what-it-emulates:start -->
| Operation | Summary | Status | Details |
| --- | --- | --- | --- |
| `users.user.ListUser` | Lists users. | Graph listener | [Details](reference.yaml#L53) |
| `users.user.GetUser` | Reads a user. | Graph listener | [Details](reference.yaml#L59) |
| `groups.group.ListGroup` | Lists groups. | Graph listener | [Details](reference.yaml#L65) |
| `groups.group.GetGroup` | Reads a group. | Graph listener | [Details](reference.yaml#L71) |
| `me.user.GetUser` | Reads the signed-in user. | Graph listener | [Details](reference.yaml#L77) |
| `directoryObjects.directoryObject.GetDirectoryObject` | Reads a user or group by object ID. | Graph listener | [Details](reference.yaml#L83) |
| `servicePrincipals.servicePrincipal.ListServicePrincipal` | Lists service principals. | Graph listener | [Details](reference.yaml#L89) |
| `servicePrincipals.servicePrincipal.GetServicePrincipal` | Reads a service principal by object ID. | Graph listener | [Details](reference.yaml#L95) |
| `servicePrincipals.servicePrincipal.GetServicePrincipalByAppId` | Reads a service principal by `appId`. | Graph listener | [Details](reference.yaml#L101) |
| `users.ListMemberOf` | Lists a user's direct memberships. | Graph listener | [Details](reference.yaml#L107) |
| `users.ListTransitiveMemberOf` | Lists a user's direct and nested memberships. | Graph listener | [Details](reference.yaml#L113) |
| `groups.ListMemberOf` | Lists a group's direct memberships. | Graph listener | [Details](reference.yaml#L119) |
| `groups.ListTransitiveMemberOf` | Lists a group's direct and nested memberships. | Graph listener | [Details](reference.yaml#L125) |
| `users.user.checkMemberGroups` | Checks a user's transitive memberships. | Graph listener | [Details](reference.yaml#L131) |
| `directoryObjects.directoryObject.checkMemberGroups` | Checks a directory object's transitive memberships. | Graph listener | [Details](reference.yaml#L137) |
| `groups.group.checkMemberGroups` | Checks a group's transitive memberships. | Graph listener | [Details](reference.yaml#L143) |
| `users.user.getMemberGroups` | Gets a user's transitive group IDs. | Graph listener | [Details](reference.yaml#L149) |
| `directoryObjects.directoryObject.getMemberGroups` | Gets a directory object's transitive group IDs. | Graph listener | [Details](reference.yaml#L155) |
| `groups.group.getMemberGroups` | Gets a group's transitive group IDs. | Graph listener | [Details](reference.yaml#L161) |
| `OpenID Connect discovery` | Serves the tenant's OpenID configuration. | Entra listener | [Details](reference.yaml#L167) |
| `Fetch signing keys from the discovery document's jwks_uri` | Serves the tenant's signing keys. | Entra listener | [Details](reference.yaml#L173) |
| `OAuth authorization request` | Starts a browser sign-in. | Entra listener | [Details](reference.yaml#L179) |
| `OAuth token request: client_credentials and authorization_code` | Issues tokens for client credentials and authorization codes. | Entra listener | [Details](reference.yaml#L185) |
| `OpenID Connect sign-out` | Signs the user out. | Entra listener | [Details](reference.yaml#L191) |
| `MSAL instance discovery` | Answers MSAL's instance discovery. | Entra listener | [Details](reference.yaml#L197) |

<details>
<summary>The operations table that the portal catalog reads</summary>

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

</details>
<!-- table:what-it-emulates:end -->

## Full Microsoft Graph Operation Reference

<!-- operations:start -->
Azure Double implements 22 of the 63 listed operations of Microsoft Graph v1.0, from [msgraph-metadata at 30f6fb5](https://github.com/microsoftgraph/msgraph-metadata/tree/30f6fb54ea37691aef76a9d09cab413f14c82004). The list has selected operations from these areas: Directory Objects, Groups, Service Principals, Signed-in User, Users. The other operations of Microsoft Graph, including the rest of these areas, aren't listed or counted.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Directory Objects

3 of 10 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | directoryObjects.directoryObject.GetDirectoryObject<br>`GET /directoryObjects/{directoryObject-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | directoryObjects.directoryObject.checkMemberGroups<br>`POST /directoryObjects/{directoryObject-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | directoryObjects.directoryObject.getMemberGroups<br>`POST /directoryObjects/{directoryObject-id}/getMemberGroups` |
| ❌ | directoryObjects.directoryObject.ListDirectoryObject<br>`GET /directoryObjects` |
| ❌ | directoryObjects.directoryObject.CreateDirectoryObject<br>`POST /directoryObjects` |
| ❌ | directoryObjects.directoryObject.UpdateDirectoryObject<br>`PATCH /directoryObjects/{directoryObject-id}` |
| ❌ | directoryObjects.directoryObject.DeleteDirectoryObject<br>`DELETE /directoryObjects/{directoryObject-id}` |
| ❌ | directoryObjects.directoryObject.checkMemberObjects<br>`POST /directoryObjects/{directoryObject-id}/checkMemberObjects` |
| ❌ | directoryObjects.directoryObject.getMemberObjects<br>`POST /directoryObjects/{directoryObject-id}/getMemberObjects` |
| ❌ | directoryObjects.GetCount-3210<br>`GET /directoryObjects/$count` |

### Groups

6 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | groups.group.ListGroup<br>`GET /groups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | groups.group.GetGroup<br>`GET /groups/{group-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | groups.ListMemberOf<br>`GET /groups/{group-id}/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | groups.group.checkMemberGroups<br>`POST /groups/{group-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | groups.group.getMemberGroups<br>`POST /groups/{group-id}/getMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | groups.ListTransitiveMemberOf<br>`GET /groups/{group-id}/transitiveMemberOf` |
| ❌ | groups.group.CreateGroup<br>`POST /groups` |
| ❌ | groups.group.UpdateGroup<br>`PATCH /groups/{group-id}` |
| ❌ | groups.group.DeleteGroup<br>`DELETE /groups/{group-id}` |
| ❌ | groups.group.checkMemberObjects<br>`POST /groups/{group-id}/checkMemberObjects` |
| ❌ | groups.group.getMemberObjects<br>`POST /groups/{group-id}/getMemberObjects` |
| ❌ | groups.group.GetGroupByUniqueName<br>`GET /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.group.UpdateGroupByUniqueName<br>`PATCH /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.group.DeleteGroupByUniqueName<br>`DELETE /groups(uniqueName='{uniqueName}')` |
| ❌ | groups.GetCount-044a<br>`GET /groups/$count` |

### Service Principals

3 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "app_id_filter_finds_the_principal") | servicePrincipals.servicePrincipal.ListServicePrincipal<br>`GET /servicePrincipals` |
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "service_principal_reads_by_id_and_app_id") | servicePrincipals.servicePrincipal.GetServicePrincipal<br>`GET /servicePrincipals/{servicePrincipal-id}` |
| [✅](../../../crates/azure-double/tests/graph_service_principals.rs "service_principal_reads_by_id_and_app_id") | servicePrincipals.servicePrincipal.GetServicePrincipalByAppId<br>`GET /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.servicePrincipal.CreateServicePrincipal<br>`POST /servicePrincipals` |
| ❌ | servicePrincipals.servicePrincipal.UpdateServicePrincipal<br>`PATCH /servicePrincipals/{servicePrincipal-id}` |
| ❌ | servicePrincipals.servicePrincipal.DeleteServicePrincipal<br>`DELETE /servicePrincipals/{servicePrincipal-id}` |
| ❌ | servicePrincipals.ListMemberOf<br>`GET /servicePrincipals/{servicePrincipal-id}/memberOf` |
| ❌ | servicePrincipals.servicePrincipal.checkMemberGroups<br>`POST /servicePrincipals/{servicePrincipal-id}/checkMemberGroups` |
| ❌ | servicePrincipals.servicePrincipal.checkMemberObjects<br>`POST /servicePrincipals/{servicePrincipal-id}/checkMemberObjects` |
| ❌ | servicePrincipals.servicePrincipal.getMemberGroups<br>`POST /servicePrincipals/{servicePrincipal-id}/getMemberGroups` |
| ❌ | servicePrincipals.servicePrincipal.getMemberObjects<br>`POST /servicePrincipals/{servicePrincipal-id}/getMemberObjects` |
| ❌ | servicePrincipals.ListTransitiveMemberOf<br>`GET /servicePrincipals/{servicePrincipal-id}/transitiveMemberOf` |
| ❌ | servicePrincipals.servicePrincipal.UpdateServicePrincipalByAppId<br>`PATCH /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.servicePrincipal.DeleteServicePrincipalByAppId<br>`DELETE /servicePrincipals(appId='{appId}')` |
| ❌ | servicePrincipals.GetCount-da6d<br>`GET /servicePrincipals/$count` |

### Signed-in User

4 of 8 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_bearer.rs "graph_accepts_a_delegated_member_token") | me.user.GetUser<br>`GET /me` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | me.ListMemberOf<br>`GET /me/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | me.checkMemberGroups<br>`POST /me/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | me.getMemberGroups<br>`POST /me/getMemberGroups` |
| ❌ | me.user.UpdateUser<br>`PATCH /me` |
| ❌ | me.checkMemberObjects<br>`POST /me/checkMemberObjects` |
| ❌ | me.getMemberObjects<br>`POST /me/getMemberObjects` |
| ❌ | me.ListTransitiveMemberOf<br>`GET /me/transitiveMemberOf` |

### Users

6 of 15 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/graph_membership.rs "directory_reads_return_the_tenants_users_and_groups") | users.user.ListUser<br>`GET /users` |
| [✅](../../../crates/azure-double/tests/graph_bearer.rs "graph_accepts_each_of_its_audiences") | users.user.GetUser<br>`GET /users/{user-id}` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | users.ListMemberOf<br>`GET /users/{user-id}/memberOf` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | users.user.checkMemberGroups<br>`POST /users/{user-id}/checkMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "membership_actions_return_direct_and_nested_groups") | users.user.getMemberGroups<br>`POST /users/{user-id}/getMemberGroups` |
| [✅](../../../crates/azure-double/tests/graph_membership.rs "a_nested_group_is_only_a_transitive_membership") | users.ListTransitiveMemberOf<br>`GET /users/{user-id}/transitiveMemberOf` |
| ❌ | users.user.CreateUser<br>`POST /users` |
| ❌ | users.user.UpdateUser<br>`PATCH /users/{user-id}` |
| ❌ | users.user.DeleteUser<br>`DELETE /users/{user-id}` |
| ❌ | users.user.checkMemberObjects<br>`POST /users/{user-id}/checkMemberObjects` |
| ❌ | users.user.getMemberObjects<br>`POST /users/{user-id}/getMemberObjects` |
| ❌ | users.user.GetUserByUserPrincipalName<br>`GET /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.user.UpdateUserByUserPrincipalName<br>`PATCH /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.user.DeleteUserByUserPrincipalName<br>`DELETE /users(userPrincipalName='{userPrincipalName}')` |
| ❌ | users.GetCount-ee47<br>`GET /users/$count` |
<!-- operations:end -->

## Point a client at the emulator

Use Azure Double's [Microsoft Entra ID authority listener](../entra/README.md) for normal local sign-in and token issuance. Send the resulting Graph access token as a bearer token to the separate Graph listener. Graph uses the local authority by default; no separate issuer is required. The [group-membership walkthrough](../../building.md#try-it-check-a-group-membership) in Build from source gets a token from the local authority with `client_credentials` and calls `/v1.0/users/{user-id}/checkMemberGroups` on Graph. That application token isn't for `/me`.

To point the released Microsoft.Graph 5.99.0 client at the local HTTPS listener:

1. Start Azure Double with a Graph HTTPS listener at `localhost`, as [Serve a listener over HTTPS](../../cli.md#serve-a-listener-over-https) describes.
2. Use the HTTPS URL that `start` reports for Graph, including the port, and append `/v1.0` for the SDK base URL.
3. Configure the test client's `HttpClient` to trust the installation root from `azure-double certificate export` without changing system trust or disabling certificate validation.
4. Pass the configured `HttpClient`, authentication provider, and `baseUrl` to the `GraphServiceClient` constructor. Each request carries a bearer token that the emulator validates, as [Local authentication](routes.md#local-authentication) describes.

<!-- table:point-a-client-at-the-emulator:start -->
| Package | Summary | Details |
| --- | --- | --- |
| Microsoft.Graph | 5.99.0: the client takes the configured `HttpClient` and local base URL. | [Details](reference.yaml#L569) |
| Microsoft.Kiota.Abstractions | 1.17.1: none of its own; it builds Microsoft.Graph's requests. | [Details](reference.yaml#L573) |
| Microsoft.Kiota.Http.HttpClientLibrary | 1.17.1: none of its own; it sends over the same `HttpClient`. | [Details](reference.yaml#L577) |
| Microsoft.Identity.Client | 4.90.0: none; tokens come from the Microsoft Entra authority. | [Details](reference.yaml#L581) |
| Microsoft.Identity.Client | 4.90.1: none, for the same reason. | [Details](reference.yaml#L585) |
| Azure.Identity | 1.17.2: none, for the same reason. | [Details](reference.yaml#L589) |
| Azure.Identity | 1.21.0: none, for the same reason. | [Details](reference.yaml#L593) |
| Microsoft.Identity.Web | 4.16.1: none, for the same reason. | [Details](reference.yaml#L597) |
| Microsoft.Identity.Web.TokenCache | 4.16.1: none; it caches issued tokens. | [Details](reference.yaml#L601) |
| msgraph-sdk | 1.68.0: the adapter takes an `httpx.AsyncClient` with the local base URL. | [Details](reference.yaml#L605) |
| Microsoft.AspNetCore.Authentication.OpenIdConnect | 10.0.0: none; it signs users in through an authority. | [Details](reference.yaml#L609) |
<!-- table:point-a-client-at-the-emulator:end -->

### Use the Python SDK

The Python suite configures the released Microsoft Graph SDK for Python 1.68.0 like this:

1. Create an `httpx.AsyncClient` that verifies certificates against the installation root and has `base_url` set to the Graph URL with `/v1.0`, and add the SDK's middleware with `GraphClientFactory.create_with_default_middleware`.
2. Create a `BaseBearerTokenAuthenticationProvider` whose token provider supplies the access token and allows the host `localhost`.
3. Pass the provider and the client to `GraphRequestAdapter`, and the adapter to `GraphServiceClient`.

The suite's token comes from a test issuer that the product trusts through `AZURE_DOUBLE_GRAPH_AUTHORITY`. It doesn't cover sign-in with Azure Identity. [#389](https://github.com/Azure/double/issues/389) reviews the decision about clients that sign in only with instance discovery off.

### Accept the Azure CLI's Graph token

The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli) 2.94.1 uses a registered cloud's `--endpoint-microsoft-graph-resource-id` as both the Graph address and the token resource: [`GraphClient`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L34-L44) asks for the scope `<endpoint>/.default` and sends requests to the endpoint without its final `/`. With the `az cloud register` command that `azure-double start` prints, that endpoint is the Graph listener's origin, such as `https://localhost:7403/`. Microsoft Graph therefore accepts a token whose `aud` is the Graph listener's origin, with or without its final slash, as [Local authentication](routes.md#local-authentication) describes. Microsoft Graph [national cloud deployments](https://learn.microsoft.com/en-us/graph/deployments) each serve Graph at their own endpoint, which is the endpoint clients request tokens for; Azure Double treats its local Graph origin the same way. Real Microsoft Graph has no local origin, so only Azure Double has this rule. [Sign in with the Azure CLI](../../clients/azure-cli.md#sign-in) gives the whole sign-in.

For the authority to issue that token, import the tenant with the Microsoft Graph service principal listing the Graph listener's origin in `servicePrincipalNames`, with and without its final slash, besides `https://graph.microsoft.com` and `00000003-0000-0000-c000-000000000000`. A token request for `https://localhost:7403//.default` then returns `200` with an `access_token` whose `aud` is `https://localhost:7403/`. Without that entry, the request fails with `invalid_scope` and "The resource is not imported." The seed that [`azure-double init`](../../cli.md#create-a-seed-for-the-azure-cli) writes has this service principal, named for the default Graph address.

### Isolate Graph token validation

Use a separate fixture issuer when the test needs to control token claims and signatures rather than exercise Entra sign-in. The [Graph acceptance suite](routes.md#coverage) signs its own tokens, serves discovery and signing keys over HTTPS, and points Graph at that issuer with `AZURE_DOUBLE_GRAPH_AUTHORITY`. The suite gives Azure Double the fixture issuer's root with `--trust-root <issuer-root.pem>`. The client still trusts the Azure Double installation root for Graph HTTPS; in external suite mode, `GRAPH_PRODUCT_ROOT` points to that exported root file.

## Coverage

The matrix describes the supplied Graph test cases. [Differences from Azure](#differences-from-azure) explains how tenant import differs from the Graph API surface.

The [required list](../../../tests/acceptance/graph/suite.toml) and [locked expectations](../../../tests/acceptance/graph/pack.json) define the Microsoft.Graph 5.99.0 scenarios. No acceptance run is recorded for them, so each Supported row of the coverage matrix that the portal catalog reads says `Acceptance: not run`.

<!-- table:coverage:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| `read-directory-resources` | Reads users, groups and directory objects with their concrete types. | Supported | [Details](reference.yaml#L214) |
| `lookup-groups` | Looks groups up by name, alias, mail and escaped literals. | Supported | [Details](reference.yaml#L218) |
| `lookup-absent-group` | Answers an empty result for a group lookup that matches nothing. | Supported | [Details](reference.yaml#L222) |
| `lookup-member-and-guest-users` | Looks up member and guest users with projection and count. | Supported | [Details](reference.yaml#L226) |
| `read-direct-and-transitive-memberships` | Reads direct and nested memberships of users and groups. | Supported | [Details](reference.yaml#L230) |
| `check-transitive-group-subset` | Returns the requested group IDs that match transitive memberships. | Supported | [Details](reference.yaml#L234) |
| `check-no-matching-memberships` | Returns no IDs when no membership matches. | Supported | [Details](reference.yaml#L238) |
| `get-transitive-group-ids` | Returns all transitive group IDs, or only security groups. | Supported | [Details](reference.yaml#L242) |
| `read-own-group-memberships` | Reads the signed-in user's memberships through `/me`. | Supported | [Details](reference.yaml#L246) |
| `follow-collection-continuations` | Follows continuation links for users, groups and memberships. | Supported | [Details](reference.yaml#L250) |
| `read-own-profile-over-trusted-https` | Reads the delegated user's profile over trusted HTTPS. | Supported | [Details](reference.yaml#L254) |
| `reject-invalid-authentication` | Refuses missing, malformed, tampered, expired and misdirected tokens. | Supported | [Details](reference.yaml#L258) |
| `read-missing-user-error` | Answers a missing user with its documented error. | Supported | [Details](reference.yaml#L262) |
| `reproduce-request-ids-from-seed` | Derives error `request-id` values from a seed. | Supported | [Details](reference.yaml#L266) |
| `read-missing-membership-target` | Missing-user `memberOf` answers the error from msgraph-sdk-dotnet issue 1435. | Supported | [Details](reference.yaml#L270) |
| `read-default-user-properties` | Returns the default user properties without `$select`. | Supported | [Details](reference.yaml#L274) |
| `reject-single-user-properties-on-user-list` | Refuses single-user properties on List users. | Supported | [Details](reference.yaml#L278) |
| `reject-app-only-own-profile` | Refuses `/me` for an application-only token. | Supported | [Details](reference.yaml#L282) |
| `app-only-own-profile-exact-error` | Matches the application-only `/me` error's status, code and message. | Supported | [Details](reference.yaml#L286) |
| `injected-throttling-envelope` | Returns an injected 429 envelope, then recovers. | Supported | [Details](reference.yaml#L290) |
| `retry-throttling-and-recover` | Lets the SDK retry throttled requests and recover. | Supported | [Details](reference.yaml#L294) |
| `exhaust-throttling-retries` | Lets the SDK exhaust its retries, then recovers. | Supported | [Details](reference.yaml#L298) |
| `reflect-shared-tenant-edits` | Reflects shared tenant edits and membership removal. | Supported | [Details](reference.yaml#L302) |
| `lookup-service-principal-by-name` | Looks a service principal up by one of its names. | Supported | [Details](reference.yaml#L306) |
| `filter-service-principals-by-app-id` | Filters service principals by `appId`, joined with `or`. | Supported | [Details](reference.yaml#L310) |
| `follow-service-principal-continuations` | Follows service principal pages with a filtered total. | Supported | [Details](reference.yaml#L314) |
| `project-service-principal-certificates` | Projects service principal certificates by default and on selection. | Supported | [Details](reference.yaml#L318) |
| `read-service-principal-by-id` | Reads a service principal by ID. | Supported | [Details](reference.yaml#L322) |
| `read-service-principal-by-app-id` | Reads a service principal by `appId`. | Supported | [Details](reference.yaml#L326) |
| `reject-roleless-other-service-principal` | Denies a role-less application's read of another service principal. | Supported | [Details](reference.yaml#L330) |
| `read-missing-service-principal-app-id` | Answers a missing service principal `appId` with an error. | Supported | [Details](reference.yaml#L334) |
| `check-more-than-twenty-groups` | The result for more than 20 group IDs isn't documented. | Not implemented | [Details](reference.yaml#L338) |
| `get-member-groups-over-result-limit` | The result-limit error code is documented inconsistently. | Not implemented | [Details](reference.yaml#L342) |
| `continue-membership-post-results` | Continuation of membership POST results isn't defined. | Not implemented | [Details](reference.yaml#L346) |
| `membership-target-missing-exact-error` | The exact error for a missing membership target isn't documented. | Not implemented | [Details](reference.yaml#L350) |
| `check-duplicate-and-invalid-group-ids` | The result for duplicate and invalid group IDs isn't documented. | Not implemented | [Details](reference.yaml#L354) |
| `principal-filter-collation-and-malformation` | Filter collation and malformed filters aren't determined. | Not implemented | [Details](reference.yaml#L358) |
| `supplied-seed-route-permissions` | The supplied seed lacks permissions some routes need. | Not implemented | [Details](reference.yaml#L362) |
| `conditional-access-challenge-selection` | When to answer a 401 or 403 claims challenge isn't determined. | Not implemented | [Details](reference.yaml#L366) |
| Service principal `customSecurityAttributes` | Reads omit `customSecurityAttributes` and selecting it answers 501. | Unsupported | [Details](reference.yaml#L370) |
| Scenarios need directory roles, wids or two other fields. | The shared tenant store doesn't model these fields. | Unsupported | [Details](reference.yaml#L374) |
| The application signs in, obtains tokens, reads signing keys and signs out. | The Microsoft Entra authority serves sign-in, not Microsoft Graph. | Unsupported | [Details](reference.yaml#L379) |

<details>
<summary>The coverage matrix that the portal catalog reads</summary>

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

</details>
<!-- table:coverage:end -->

### Status labels

Each row's details in [reference.yaml](reference.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| Graph listener | The Microsoft Graph listener serves the operation. |
| Entra listener | The Microsoft Entra authority listener serves the operation. |
| Supported | Azure Double supports the behavior. The row's details give its evidence. |
| Not implemented | Azure Double doesn't implement the behavior. The row's details say why. |
| Unsupported | Azure Double doesn't support the behavior. The row's details say why. |
| Open | No live Azure tenant has confirmed the behavior. |
| Partly unresolved | Part of the behavior is unresolved against Azure. |
<!-- table:statuses:end -->

### Coverage details

Each row's details in [reference.yaml](reference.yaml) give the contract a matrix row follows and the tests that assert it, and the Status column says whether a live Azure tenant confirms it. In the details, links to `Program.cs` identify released-client assertions; links marked HTTP identify direct requests to Azure Double, not released-client runs. These citations identify tests, not run results or comparisons against a live Azure tenant.

<!-- table:coverage-details:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| `read-directory-resources` | OpenAPI description; Program.cs, including a v1 token test. | Open | [Details](reference.yaml#L386) |
| `lookup-groups` | Graph SDK `GroupsRequestBuilder`; Program.cs. | Open | [Details](reference.yaml#L391) |
| `lookup-absent-group` | OpenAPI description; Program.cs. | Open | [Details](reference.yaml#L396) |
| `lookup-member-and-guest-users` | Graph SDK `UsersRequestBuilder`; Program.cs. | Open | [Details](reference.yaml#L401) |
| `read-direct-and-transitive-memberships` | OpenAPI description; Program.cs. | Open | [Details](reference.yaml#L406) |
| `check-transitive-group-subset` | Graph SDK `CheckMemberGroupsPostResponse`; Program.cs. | Open | [Details](reference.yaml#L411) |
| `check-no-matching-memberships` | OpenAPI description; Program.cs. | Open | [Details](reference.yaml#L416) |
| `get-transitive-group-ids` | OpenAPI description; Program.cs. | Open | [Details](reference.yaml#L421) |
| `read-own-group-memberships` | Pinned getMemberGroups operation; Program.cs and an HTTP test. | Open | [Details](reference.yaml#L426) |
| `follow-collection-continuations` | Graph SDK pagination response; Program.cs. | Open | [Details](reference.yaml#L431) |
| `read-own-profile-over-trusted-https` | Graph SDK `MeRequestBuilder`; Program.cs, including a v1 token test. | Open | [Details](reference.yaml#L436) |
| `reject-invalid-authentication` | OpenAPI description; Program.cs, including a v1 token test. | Open | [Details](reference.yaml#L441) |
| `read-missing-user-error` | Learn troubleshooting article; Program.cs. | Open | [Details](reference.yaml#L446) |
| `reproduce-request-ids-from-seed` | `AZURE_DOUBLE_GRAPH_SEED` and Graph SDK `InnerError`; Program.cs and a unit test. | Open | [Details](reference.yaml#L451) |
| `read-missing-membership-target` | msgraph-sdk-dotnet issue 1435; Program.cs. | Open | [Details](reference.yaml#L457) |
| `read-default-user-properties` | List users query parameters; Program.cs. | Open | [Details](reference.yaml#L462) |
| `reject-single-user-properties-on-user-list` | List users response; Program.cs. | Open | [Details](reference.yaml#L467) |
| `reject-app-only-own-profile` | Graph SDK `MeRequestBuilder`; Program.cs. | Open | [Details](reference.yaml#L472) |
| `app-only-own-profile-exact-error` | msgraph-sdk-php issue 1163; Program.cs. | Open | [Details](reference.yaml#L477) |
| `injected-throttling-envelope` | Kiota `RetryHandler`; Program.cs. | Open | [Details](reference.yaml#L482) |
| `retry-throttling-and-recover` | Kiota `RetryHandler`; Program.cs. | Open | [Details](reference.yaml#L487) |
| `exhaust-throttling-retries` | Kiota `RetryHandler`; Program.cs. | Open | [Details](reference.yaml#L492) |
| `reflect-shared-tenant-edits` | OpenAPI description; Program.cs. | Open | [Details](reference.yaml#L497) |
| `lookup-service-principal-by-name` | Pinned properties and the Azure CLI filter; Program.cs and HTTP tests. | Open | [Details](reference.yaml#L502) |
| `filter-service-principals-by-app-id` | Pinned properties and list query parameters; HTTP tests. | Open | [Details](reference.yaml#L507) |
| `follow-service-principal-continuations` | Pinned list query parameters; Program.cs and an HTTP test. | Open | [Details](reference.yaml#L513) |
| `project-service-principal-certificates` | Pinned list and keyCredential contracts; HTTP tests. | Partly unresolved | [Details](reference.yaml#L519) |
| Service principal `customSecurityAttributes` | Pinned resource contract; HTTP tests. | Open | [Details](reference.yaml#L526) |
| `read-service-principal-by-id` | Graph SDK `ServicePrincipalItemRequestBuilder`; Program.cs. | Open | [Details](reference.yaml#L531) |
| `read-service-principal-by-app-id` | Graph SDK `ServicePrincipalsWithAppIdRequestBuilder`; Program.cs and an HTTP test. | Open | [Details](reference.yaml#L536) |
| `reject-roleless-other-service-principal` | Pinned list permissions; Program.cs and HTTP tests. | Open | [Details](reference.yaml#L541) |
| `read-missing-service-principal-app-id` | SharePoint Embedded `ApplicationService.ts`; Program.cs. | Open | [Details](reference.yaml#L547) |
<!-- table:coverage-details:end -->

### Python Client

The [Python suite](../../../tests/acceptance/graph/python/suite.toml) runs msgraph-sdk 1.68.0 with an application token from a test issuer, over HTTPS with certificate validation. It covers these three scenarios and no sign-in. The [Python expectations](../../../tests/acceptance/graph/python/pack.json) give each scenario's contract. No acceptance run is recorded here. Every scenario except `python-list-groups` can also [run against Azure](../../run-suites-against-azure.md).

<!-- table:python-client:start -->
| Scenario | Summary | Details |
| --- | --- | --- |
| `python-list-groups` | Lists the 3 seeded groups. | [Details](reference.yaml#L556) |
| `python-follow-group-continuation` | Follows 1 continuation link on the group list. | [Details](reference.yaml#L559) |
| `python-read-missing-user-error` | Reads the 404 `ODataError` for a missing user. | [Details](reference.yaml#L562) |
<!-- table:python-client:end -->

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
