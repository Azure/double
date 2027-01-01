# Operations

[Microsoft Graph](README.md) / Operations

What each request does and what it answers. Graph serves Microsoft Graph v1.0 on the listener that `azure-double start` reports as `graph`, and the [Microsoft Entra ID](../entra/README.md) authority listener issues its tokens. [Coverage](coverage.md) lists every operation of the pinned specification.

The Entra authority listener, not Graph, serves OpenID Connect discovery, signing keys, authorization, token, sign-out, and MSAL instance discovery requests. [Entra operation coverage](../entra/coverage.md) lists those routes.

- [Operations and their documentation](#operations-and-their-documentation)
- [Routes and queries](#routes-and-queries)
- [Errors](#errors)
- [Local authentication](#local-authentication)
- [Settings](#settings)

## Operations and their documentation

Each operation that Graph serves, and each sign-in request that the Entra authority listener serves for Graph's clients, with an example request and its Microsoft documentation.

<!-- table:operations:start -->
| Operation | Summary | Status | Details |
| --- | --- | --- | --- |
| `users.user.ListUser` | Lists users. | Graph listener | [Details](operations.yaml#L34) |
| `users.user.GetUser` | Reads a user. | Graph listener | [Details](operations.yaml#L40) |
| `groups.group.ListGroup` | Lists groups. | Graph listener | [Details](operations.yaml#L46) |
| `groups.group.GetGroup` | Reads a group. | Graph listener | [Details](operations.yaml#L52) |
| `me.user.GetUser` | Reads the signed-in user. | Graph listener | [Details](operations.yaml#L58) |
| `directoryObjects.directoryObject.GetDirectoryObject` | Reads a user or group by object ID. | Graph listener | [Details](operations.yaml#L64) |
| `servicePrincipals.servicePrincipal.ListServicePrincipal` | Lists service principals. | Graph listener | [Details](operations.yaml#L70) |
| `servicePrincipals.servicePrincipal.GetServicePrincipal` | Reads a service principal by object ID. | Graph listener | [Details](operations.yaml#L76) |
| `servicePrincipals.servicePrincipal.GetServicePrincipalByAppId` | Reads a service principal by `appId`. | Graph listener | [Details](operations.yaml#L82) |
| `me.ListMemberOf` | Lists the signed-in user's direct memberships. | Graph listener | [Details](operations.yaml#L88) |
| `me.checkMemberGroups` | Checks the signed-in user's transitive memberships. | Graph listener | [Details](operations.yaml#L94) |
| `me.getMemberGroups` | Gets the signed-in user's transitive group IDs. | Graph listener | [Details](operations.yaml#L100) |
| `users.ListMemberOf` | Lists a user's direct memberships. | Graph listener | [Details](operations.yaml#L106) |
| `users.ListTransitiveMemberOf` | Lists a user's direct and nested memberships. | Graph listener | [Details](operations.yaml#L112) |
| `groups.ListMemberOf` | Lists a group's direct memberships. | Graph listener | [Details](operations.yaml#L118) |
| `groups.ListTransitiveMemberOf` | Lists a group's direct and nested memberships. | Graph listener | [Details](operations.yaml#L124) |
| `users.user.checkMemberGroups` | Checks a user's transitive memberships. | Graph listener | [Details](operations.yaml#L130) |
| `directoryObjects.directoryObject.checkMemberGroups` | Checks a directory object's transitive memberships. | Graph listener | [Details](operations.yaml#L136) |
| `groups.group.checkMemberGroups` | Checks a group's transitive memberships. | Graph listener | [Details](operations.yaml#L142) |
| `users.user.getMemberGroups` | Gets a user's transitive group IDs. | Graph listener | [Details](operations.yaml#L148) |
| `directoryObjects.directoryObject.getMemberGroups` | Gets a directory object's transitive group IDs. | Graph listener | [Details](operations.yaml#L154) |
| `groups.group.getMemberGroups` | Gets a group's transitive group IDs. | Graph listener | [Details](operations.yaml#L160) |
| `OpenID Connect discovery` | Serves the tenant's OpenID configuration. | Entra listener | [Details](operations.yaml#L166) |
| `Fetch signing keys from the discovery document's jwks_uri` | Serves the tenant's signing keys. | Entra listener | [Details](operations.yaml#L172) |
| `OAuth authorization request` | Shows the sign-in page and, on POST, signs in and returns a code. | Entra listener | [Details](operations.yaml#L178) |
| `OAuth token request` | Issues tokens for client credentials, codes and refresh tokens. | Entra listener | [Details](operations.yaml#L184) |
| `OpenID Connect sign-out` | Signs the user out. | Entra listener | [Details](operations.yaml#L190) |
| `MSAL instance discovery` | Answers MSAL's instance discovery. | Entra listener | [Details](operations.yaml#L196) |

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
| `me.ListMemberOf` | `GET /v1.0/me/memberOf` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) |
| `me.checkMemberGroups` | `POST /v1.0/me/checkMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) |
| `me.getMemberGroups` | `POST /v1.0/me/getMemberGroups` | Served by the Microsoft Graph listener | [Microsoft documentation](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) |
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
| `OAuth token request` | `POST /{tenant}/oauth2/v2.0/token` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `OpenID Connect sign-out` | `GET /{tenant}/oauth2/v2.0/logout` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) |
| `MSAL instance discovery` | `GET /common/discovery/instance` | Served by the Microsoft Entra authority listener | [Microsoft documentation](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) |

</details>
<!-- table:operations:end -->

The status labels:

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| Graph listener | The Microsoft Graph listener serves the operation. |
| Entra listener | The Microsoft Entra authority listener serves the operation. |
<!-- table:statuses:end -->

## Routes and queries

Each request reads the tenant that its token's `tid` claim names. A change through the [management API](../../management.md#tenants) appears in the next request, because Graph serves no writes.

### Routes

| Request | Answer |
|---|---|
| `GET /v1.0/users`<br>`GET /v1.0/groups` | A resource collection. |
| `GET /v1.0/users/{id-or-principal-name}` | A user, including a URL-encoded guest principal name. |
| `GET /v1.0/groups/{id}` | A group. |
| `GET /v1.0/directoryObjects/{id}` | A user or group with its concrete `@odata.type`. |
| `GET /v1.0/servicePrincipals` | A [service principal collection](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0). |
| `GET /v1.0/servicePrincipals/{id}`<br>`GET /v1.0/servicePrincipals(appId='{appId}')` | A [service principal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0), by object ID or by its `appId` alternate key. |
| `GET /v1.0/me` | The delegated token's user. |
| `GET /v1.0/me/memberOf`<br>`POST /v1.0/me/checkMemberGroups`<br>`POST /v1.0/me/getMemberGroups` | The same memberships and actions for the delegated token's user.<br>[memberOf](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0#http-request), [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0#http-request), and [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0#http-request) document these forms. |
| `GET /v1.0/users/{id}/memberOf`<br>`GET /v1.0/groups/{id}/memberOf` | Direct group memberships. |
| `GET /v1.0/users/{id}/transitiveMemberOf`<br>`GET /v1.0/groups/{id}/transitiveMemberOf` | Direct and nested group memberships. |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/checkMemberGroups` | The requested IDs that match transitive memberships. |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/getMemberGroups` | Transitive group IDs.<br>`securityEnabledOnly: true` keeps only a user's security groups. |

### Query options

| Request | Accepts |
|---|---|
| A collection | `$select`<br>`$top`<br>`$count`<br>`$filter` |
| A single resource | `$select` |
| `checkMemberGroups`, `getMemberGroups` | No query options |
| `$filter` on users, groups, and memberships | `eq` joined by `or` on `displayName`, `mailNickname`, `mail`,<br>`userPrincipalName`, or `onPremisesUserPrincipalName` |
| `$filter` on service principals | `eq` joined by `or` on `appId`,<br>or `servicePrincipalNames/any(c:c eq '<name>')` with any variable name |
| A literal | Single quotes, with an embedded quote doubled. Exact case. |
| A space or plus sign in `$filter` | A space as `+` or `%20`, a plus sign as `%2B` |
| An advanced user query, or `$count=true` on service principals | Needs the header `ConsistencyLevel: eventual` |

For example, `$filter=mail+eq+'member%2Btag@tenant.example'` matches `member+tag@tenant.example`, as the [Microsoft Graph query encoding examples](https://learn.microsoft.com/en-us/graph/query-parameters#encoding-query-parameters) describe. The [service principal resource](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal?view=graph-rest-1.0#properties) marks `appId` and `servicePrincipalNames` filterable. The user, group, and membership collections don't accept these two fields.

### Returned fields

| Field | Value |
|---|---|
| Properties without `$select` | The defaults of [List users](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters), [Get user](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0), and the [group resource](https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0#properties).<br>A service principal carries its stored properties. |
| Properties with `$select` | The named properties and `id` |
| `customSecurityAttributes` | Never returned |
| `keyCredentials[].key` | Null unless `$select` names `keyCredentials` |
| `@odata.type` | The concrete type on a `directoryObjects` read |
| `@odata.context` | `$metadata#servicePrincipals(id,displayName)` on a selected list,<br>with `/$entity` on a selected single read |
| `@odata.count` | The filtered total before paging |
| `@odata.nextLink` | On every page but the last.<br>It keeps the query and uses the configured Graph origin.<br>Follow it with the same token and headers. |

### Client requests

The requests that released clients send. [graph_service_principals.rs](../../../crates/azure-double/tests/graph_service_principals.rs) sends them over HTTP, and [client.rs](../../../crates/azure-double/tests/client.rs) runs the Azure CLI. The [Microsoft Graph provider notes](../../../crates/azure-double/src/graph/README.md#client-sources) link each client's source.

| Client | Request |
|---|---|
| Azure CLI 2.94.1 `az keyvault create`, `set-policy`, and `delete-policy`<br>`az ad sp show` and role assignments | `GET /v1.0/servicePrincipals?$filter=servicePrincipalNames%2Fany%28c%3Ac%20eq%20%27<id>%27%29`<br>The whole filter is percent-encoded. |
| Azure CLI 2.94.1 `az ad sp show` | `GET /v1.0/servicePrincipals/{id}` |
| Azure CLI 2.94.1 `az ad user list` | `GET /v1.0/users` |
| Azure CLI 2.94.1 `az ad user show` | `GET /v1.0/users/{id}` |
| Azure CLI 2.94.1 `az ad group list` | `GET /v1.0/groups` |
| Azure CLI 2.94.1 `az ad group member check` | `GET /v1.0/groups` with `$filter=displayName eq '<name>'` for a group name<br>`POST /v1.0/directoryObjects/{id}/checkMemberGroups` |
| `Microsoft.Graph` 5.99.0 `ServicePrincipals` | `GET /v1.0/servicePrincipals` with `$filter` and `$select` |
| `Microsoft.Graph` 5.99.0 `ServicePrincipals[id]` | `GET /v1.0/servicePrincipals/{id}` |
| `Microsoft.Graph` 5.99.0 `ServicePrincipalsWithAppId(appId)` | `GET /v1.0/servicePrincipals(appId='{appId}')` |

A service principal's `servicePrincipalNames` hold what its tenant document gives, and Azure Double doesn't add the `appId`. Include the `appId` in `servicePrincipalNames` so the Azure CLI's lookup finds the service principal.

## Errors

An error body carries `error.code`, `error.message`, and `error.innerError` with `request-id`, `date`, and `client-request-id`. The date is the instance's [service time](../../management.md#service-time).

| Status | Code | When |
|---|---|---|
| `400` | `BadRequest` | An application token calls a `/me` route. |
| `401` | `InvalidAuthenticationToken` | The token is missing, malformed, expired, or for another audience. |
| `403` | `Authorization_RequestDenied` | An application without Graph roles reads anything<br>but its own service principal. |
| `404` | `Request_ResourceNotFound` | A user, group, directory object, or service principal doesn't exist,<br>read directly or through `memberOf` or `transitiveMemberOf`. |
| `429` | `TooManyRequests` | A [fault rule](../../management.md#throttle-microsoft-graph) throttles the path. |
| `501` | `NotImplemented` | See [Refused requests](#refused-requests). |

An application reads the `404` message: "Resource '{id}' does not exist or one of its queried reference-property objects are not present.", with the ID as the path gives it.

### Refused requests

| Request | Answer |
|---|---|
| A query option that the route doesn't serve,<br>or a `$select` of `customSecurityAttributes` | `501` |
| `$top` that isn't a positive integer, `$count` other than `true` or `false`,<br>or a `$filter` outside the forms above | `501` |
| Malformed percent encoding,<br>or a `$skiptoken` that doesn't decode or is past the end | `501` |
| `$select` of a single-user property, such as `aboutMe`, on `/users` | `501` |
| `$count=true` on service principals without `ConsistencyLevel: eventual`,<br>or `/servicePrincipals/$count` | `501` |
| More than 20, duplicate, or invalid `checkMemberGroups` IDs,<br>or more than 11,000 `getMemberGroups` results | `501` |
| A membership action on an object that doesn't exist | `501` |

A `501` can come before the `403` and `400` checks.

## Local authentication

These token rules are for the emulator only. Don't use them to validate Microsoft's Graph tokens in production.

| Check | Rule |
|---|---|
| Keys | From the authority's discovery document, then its `jwks_uri`:<br>`/{tenant}/.well-known/openid-configuration` for v1.0<br>`/{tenant}/v2.0/.well-known/openid-configuration` for v2.0 |
| Signature | RS256 with a fetched key |
| Issuer | The discovery document's issuer: `https://sts.windows.net/{tenant}/` for v1.0 |
| Audience | `https://graph.microsoft.com`<br>`https://graph.microsoft.com/`<br>`00000003-0000-0000-c000-000000000000`<br>The Graph listener origin, with or without `/` |
| Lifetime | `nbf` and `exp`, against the [service time](../../management.md#service-time) |
| Tenant | `tid` names a loaded tenant |
| Delegated token | A nonempty `scp`, and an `oid` that names a user in the tenant |
| Application without Graph roles | Reads its own service principal by ID or `appId`,<br>or lists it when the whole filtered result holds only it |
| Client claims | `appid` and `azp` aren't required |

No signature, issuer, audience, lifetime, or certificate check is turned off. Graph reaches a local HTTPS authority with the trust that [What Azure Double trusts](../../cli.md#what-azure-double-trusts) describes. [Connect the Azure CLI](connect.md#azure-cli) explains why the Graph origin is an audience. The [access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) documents the issuers and client claims.

## Settings

Azure Double reads the environment variables when it starts.

| Setting | Default | Accepted |
|---|---|---|
| `AZURE_DOUBLE_GRAPH_AUTHORITY` | The runtime's authority listener origin | An authority origin that serves discovery and signing keys |
| `AZURE_DOUBLE_GRAPH_SEED` | A seed drawn from the host | A whole number from 0 to 18446744073709551615 |
| Page size | 100 | `$top`, a positive integer |
| Service principal page size | 100 | At most 100, even with a larger `$top` |
| `checkMemberGroups` body | | `{"groupIds":[...]}` with at most 20 distinct existing groups |
| `getMemberGroups` body | | `{"securityEnabledOnly":false}`, or `true` for a user's security groups<br>At most 11,000 results |

With the same `AZURE_DOUBLE_GRAPH_SEED` and the same requests in the same order, the `request-id` values in Graph's error responses repeat. Only a `start` that includes Graph validates the seed, and an invalid value stops that start. Other commands ignore it.
