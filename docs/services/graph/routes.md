# Microsoft Graph routes and queries

Azure Double serves the directory reads below through [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 routes in the `azure-double` executable. Import synthetic users, groups and membership edges through the [tenant management API](../../management.md#tenants). Each Graph request takes one immutable snapshot of that shared tenant. Management edits appear in the next request.

The request and response contracts come from [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/overview), the [v1.0 OpenAPI description at a55727ff617f5e834137b249c424af3af5d5595b](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml), and [Microsoft.Graph 5.99.0 source](https://github.com/microsoftgraph/msgraph-sdk-dotnet/tree/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated). The coverage below uses Microsoft.Graph 5.99.0 and Microsoft.Kiota.Http.HttpClientLibrary 1.17.1.

## Routes and queries

<!-- table:routes-and-queries:start -->
| Request | Summary | Details |
| --- | --- | --- |
| `GET /v1.0/users`, `GET /v1.0/groups` | A resource collection | [Details](routes.yaml#L23) |
| `GET /v1.0/users/{id-or-principal-name}` | A user, including a URL-encoded guest principal name | [Details](routes.yaml#L25) |
| `GET /v1.0/groups/{id}` | A group | [Details](routes.yaml#L27) |
| `GET /v1.0/directoryObjects/{id}` | A user or group with its concrete `@odata.type` | [Details](routes.yaml#L29) |
| `GET /v1.0/servicePrincipals` | A service principal collection | [Details](routes.yaml#L31) |
| `GET /v1.0/servicePrincipals/{id}`, `GET /v1.0/servicePrincipals(appId='{appId}')` | A service principal, by object ID or by `appId` | [Details](routes.yaml#L34) |
| `GET /v1.0/me` | The delegated token's user | [Details](routes.yaml#L37) |
| `GET /v1.0/me/memberOf`, `POST …/checkMemberGroups`, `POST …/getMemberGroups` | The delegated token's user's memberships and membership actions | [Details](routes.yaml#L39) |
| `GET /v1.0/users/{id}/memberOf`, `GET /v1.0/groups/{id}/memberOf` | Direct group memberships | [Details](routes.yaml#L43) |
| `GET /v1.0/users/{id}/transitiveMemberOf`, `GET …/groups/{id}/transitiveMemberOf` | Direct and nested group memberships | [Details](routes.yaml#L45) |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/checkMemberGroups` | The requested IDs that match transitive memberships | [Details](routes.yaml#L48) |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/getMemberGroups` | Transitive group IDs; `securityEnabledOnly: true` keeps users' security groups | [Details](routes.yaml#L50) |
<!-- table:routes-and-queries:end -->

Collection reads accept `$select`, `$top`, `$count` and the selected `$filter` forms. Filters use string equality joined by `or` on `displayName`, `mailNickname`, `mail`, `userPrincipalName` and `onPremisesUserPrincipalName`. Quote a literal with single quotes and escape an embedded quote by doubling it. On `/v1.0/servicePrincipals`, filters use the same string equality joined by `or` on `appId` and on `servicePrincipalNames/any(c:c eq '<name>')`, with any lambda variable name; the [service principal resource](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal?view=graph-rest-1.0#properties) marks both properties filterable with `eq` and requires `any` on the `servicePrincipalNames` collection. The user, group and membership collections don't accept these two fields. The covered filters use exact-case literals. Send `ConsistencyLevel: eventual` with the advanced user query in the coverage matrix.

In a `$filter` value, use `+` or `%20` for a space, as in the [Microsoft Graph query encoding examples](https://learn.microsoft.com/en-us/graph/query-parameters#encoding-query-parameters). Encode a literal plus sign as `%2B`. For example, `$filter=mail+eq+'member%2Btag@tenant.example'` matches `member+tag@tenant.example`.

Single-resource reads accept only `$select`. `checkMemberGroups` and `getMemberGroups` accept no query options. Azure Double returns `501 Not Implemented` with error code `NotImplemented` when a route does not model a supplied query option.

Without `$select`, a user carries only the properties that [List users](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters) and [Get user](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) return by default, and a group carries only the properties that the [group resource](https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0#properties) marks as returned by default. With a supported `$select`, a resource carries the named properties and `id`. Selecting a single-user-only property, such as `aboutMe`, on `/users` returns `501`.

A service principal read without `$select` returns its stored properties except `customSecurityAttributes`, and each `keyCredentials` entry's `key` is null. Selecting `customSecurityAttributes` returns `501 NotImplemented` on the list and both single-read routes: the [pinned service principal resource contract][sp-resource] requires explicit selection and separate authorization, which Azure Double does not model.

Azure Double returns the stored public certificate key on a single read or list when `$select` names `keyCredentials`. The [pinned list contract][sp-list] documents keys on a selected list, but the [keyCredential resource contract][key-resource] limits them to selected single-object reads. Which rule Microsoft Graph applies to lists remains unresolved: HTTP tests check Azure Double's behavior, not Microsoft's. Azure Double does not model the documented 150 requests per minute throttling limit for selecting `keyCredentials`.

A collection page contains at most `$top` resources, or 100 without `$top`. A service principal page never exceeds 100, even with a larger `$top`, as the [pinned list contract][sp-list] specifies. For a service principal list with `$count=true`, send `ConsistencyLevel: eventual`; without it Azure Double returns `501 NotImplemented`. The `@odata.count` is the total number of filtered matches before paging. The separate `/servicePrincipals/$count` route is not modeled. Follow the entire `@odata.nextLink` with the same authentication and required headers, including `ConsistencyLevel: eventual` for a service principal list with a count. The link preserves the path and query options and uses the configured Graph origin. The request's `Host` header does not affect that origin. The last page has no continuation link.

[sp-list]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/27cf2238ad4c0775d467133fb79bc5f6068a9814/api-reference/v1.0/api/serviceprincipal-list.md#optional-query-parameters
[sp-resource]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/00334ab9285742532d79551798d86e1739121b93/api-reference/v1.0/resources/serviceprincipal.md#properties
[key-resource]: https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/3f81c806141321522239d3961620df39b98efb25/api-reference/v1.0/resources/keycredential.md#properties

`checkMemberGroups` accepts `{"groupIds":["<group-id>"]}` for at most 20 distinct existing groups. `getMemberGroups` accepts `{"securityEnabledOnly":false}` for results below the documented 11000-ID limit. Neither action implements continuation. Unsupported inputs return an emulator `NotImplemented` error. Azure's response for each unresolved case remains undetermined.

A user, group, directory object or service principal that doesn't exist, read directly or through `memberOf` or `transitiveMemberOf`, returns 404 with code `Request_ResourceNotFound` and the message "Resource '{id}' does not exist or one of its queried reference-property objects are not present.", with the ID or principal name as the path gives it. Microsoft Learn shows that code and message for [a user that a query can't find](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user), and [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435) and [msgraph-sdk-dotnet#290](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/290) reproduce them with status 404 for a missing user's `memberOf`. The same answer for groups, other directory objects, service principals and `transitiveMemberOf` is inferred from those sources. For a missing service principal by object ID, Azure CLI's recorded live run [test_service_principal_scenario.yaml#L997](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_service_principal_scenario.yaml#L997) shows exactly this 404, code and message. No Microsoft recording or fixture shows the answer for `servicePrincipals(appId='{appId}')`. Microsoft's [SharePoint Embedded extension](https://github.com/microsoft/SharePoint-Embedded-VS-Code-Extension/blob/b93365a6f4cf265bae2c7697689f41d33f9b332e/src/services/Graph/ApplicationService.ts#L806-L813) treats `Request_ResourceNotFound` or 404 from that request as "not found", so Azure Double answers it with the same 404 and code, and a message that names the `appId`. That message is Azure Double's own choice, inferred from the object-ID recording. A service principal collection's `@odata.context` names `$metadata#servicePrincipals`, and with `$select` it lists the selected properties in parentheses, such as `$metadata#servicePrincipals(id,displayName)`, as the examples on [List servicePrincipals](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0#examples) show. A single service principal read with `$select` carries `@odata.context` in the form `$metadata#servicePrincipals(appId,displayName)/$entity`, as the examples on [Get servicePrincipal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0#examples) show. No source shows the answer to `checkMemberGroups` or `getMemberGroups` on an object that doesn't exist, so those return the emulator's `NotImplemented` error, and `membership-target-missing-exact-error` below stays open. Error details use `error.innerError` with `request-id`, `date` and `client-request-id`. The [host fault rules](../../management.md#fault-rules) supply throttling before Graph routing. The Graph provider contains no fault or throttling implementation.

## Local authentication

The resource server fetches `/{tenant}/.well-known/openid-configuration` for v1.0 tokens or `/{tenant}/v2.0/.well-known/openid-configuration` for v2.0 tokens from the authority origin, then fetches the document's `jwks_uri`, over HTTPS or plain HTTP as the authority origin's scheme says. The advertised key URL must use the configured authority's scheme and authority. Connections use IPv4 loopback and the configured port, while HTTP and TLS retain the configured hostname. No DNS lookup or redirect can send an authority request to another machine.

These token rules are **emulator-only**. Do not use them as production guidance for validating Microsoft's proprietary Graph tokens. Graph verifies RS256 with `ring` against the fetched RSA key, the discovery issuer, audience, `nbf` and `exp`. A v1.0 token uses the v1 issuer and may use either Graph resource URI audience spelling; a v2.0 token uses the v2 issuer. The accepted audiences are `https://graph.microsoft.com`, `https://graph.microsoft.com/` and `00000003-0000-0000-c000-000000000000`. Azure Double also accepts the configured Graph listener origin, with or without its final slash, and refuses the origin of any other local listener. [Accept the Azure CLI's Graph token](README.md#accept-the-azure-clis-graph-token) explains why and how to get such a token. The `tid` must identify a loaded tenant. A delegated token has a nonempty `scp`; its `oid` must resolve to a user in that tenant. Missing, malformed, expired or wrong-audience authentication returns `401 InvalidAuthenticationToken`.

An application token without Graph application roles can read its own service principal by object ID or `appId`, or list it when the **full filtered result**, before paging, contains only that principal. [List servicePrincipals](https://github.com/microsoftgraph/microsoft-graph-docs-contrib/blob/27cf2238ad4c0775d467133fb79bc5f6068a9814/api-reference/v1.0/api/serviceprincipal-list.md#permissions-for-specific-scenarios) and [Get servicePrincipal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0) document reads of an app's own details without application permission. Other supported requests with such a token return `403 Authorization_RequestDenied` except the supported `/me` forms. Denying an empty filtered result is an emulator choice. The [JSON batching example](https://learn.microsoft.com/en-us/graph/json-batching#example-json-batch-response) shows the `403` code and message, "Insufficient privileges to complete the operation."

A request that the Microsoft Graph provider refuses and the [authorizer](../../providers.md) lets through runs as an application principal that can read every service principal, not only its own. Supported `/me` requests still return `400 BadRequest` for it.

Supported `GET /me`, `GET /me/memberOf`, `POST /me/checkMemberGroups` and `POST /me/getMemberGroups` requests return `400 BadRequest` for an application token, with or without Graph application roles. The message is "/me request is only valid with delegated authentication flow." [msgraph-sdk-php#1163](https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163) and [msgraph-sdk-dotnet#1681](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681) report this response for `GET /me`; Azure Double applies the same response to the supported membership forms. Unsupported query options can return `501 NotImplemented` before these `403` or `400` checks.

The selected scenarios provide sufficient consent explicitly. Route-specific permission enforcement and conditional-access challenge selection are not modeled. No token-signature, issuer, audience, lifetime or HTTPS certificate check is disabled.

The [access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) documents the v1.0 issuer `https://sts.windows.net/{tenant}/`, the v1.0 `appid` claim and the v2.0 `azp` claim. Graph takes the issuer from the matching discovery document and does not require either client claim for these reads. The test issuer serves both discovery versions with its own generated signing keys; it never contacts Microsoft Entra ID.

<!-- table:local-authentication:start -->
| Setting | Summary | Details |
| --- | --- | --- |
| `AZURE_DOUBLE_GRAPH_AUTHORITY` | An optional authority origin override | [Details](routes.yaml#L167) |
| `AZURE_DOUBLE_GRAPH_SEED` | An optional seed for error `request-id` values | [Details](routes.yaml#L170) |
<!-- table:local-authentication:end -->

Use the [HTTPS listener options](../../cli.md#serve-a-listener-over-https) to serve Graph at `localhost` and trust the local certificate in the client. Graph reads the local HTTPS authority's discovery document and signing keys with the same trust as every provider, described in [What Azure Double trusts](../../cli.md#what-azure-double-trusts), and needs no root setting of its own. The audience and issuer claims identify the token; they do not choose network destinations.

## Coverage

The named tests in [Program.cs](../../../tests/acceptance/graph/Program.cs) send requests through the pinned released SDK to the built executable. The fixture generates a test-only RSA issuer and certificates, serves discovery and JWKS over HTTPS, imports its own tenant, and removes its state afterward. It sets `GraphServiceClient`'s `baseUrl` to the localhost HTTPS listener's `/v1.0` URL and rejects requests to any other origin. The Graph client trusts only the product's exported installation root. Azure Double trusts the separate fixture issuer root through `--trust-root`. Certificate name, chain and validity checks remain enabled. The tests pass the `GraphServiceClient` an `HttpClient` with Kiota's `RetryHandler` and a request observer, in place of the SDK's default handlers, and an anonymous authentication provider; each request carries a token from the test issuer. Sign-in through MSAL or Azure Identity is not covered.

The tests also check the authority request paths, continuation origins, action metadata, error timestamps and the SDK's minimum retry delay. Graph checks token lifetimes and dates its errors with the instance's [service time](../../management.md#service-time), the clock the fault rules also use. The fixture stops that clock at a fixed instant before it signs tokens, with the same requests as `azure-double time stop` and `time set`.

Service principal reads are covered by [graph_service_principals.rs](../../../crates/azure-double/tests/graph_service_principals.rs), which sends the requests that released clients send through the HTTP path:

<!-- table:coverage:start -->
| Client | Summary | Details |
| --- | --- | --- |
| Azure CLI 2.94.1 Key Vault, `az ad sp show` and role assignment commands | Lists service principals filtered on `servicePrincipalNames`, percent-encoded. | [Details](routes.yaml#L142) |
| Azure CLI 2.94.1 `az ad sp show` | Reads a service principal by object ID. | [Details](routes.yaml#L147) |
| Microsoft.Graph 5.99.0 `ServicePrincipals` | Lists service principals with a filter and a projection. | [Details](routes.yaml#L151) |
| Microsoft.Graph 5.99.0 `ServicePrincipals[id]` | Reads a service principal by object ID. | [Details](routes.yaml#L155) |
| Microsoft.Graph 5.99.0 `ServicePrincipalsWithAppId(appId)` | Reads a service principal by its `appId` alternate key. | [Details](routes.yaml#L159) |
<!-- table:coverage:end -->

A service principal's `servicePrincipalNames` hold what its tenant document gives; Azure Double doesn't add the `appId`. Include the `appId` in `servicePrincipalNames` so the Azure CLI's lookup finds the service principal.

<!-- table:coverage-2:start -->
| Scenario | Summary | Details |
| --- | --- | --- |
| Directory collections, individual reads and concrete types | Lists and reads users, groups and directory objects. | [Details](routes.yaml#L57) |
| Group names, alias, mail and escaped literals | Looks groups up by name, alias and mail. | [Details](routes.yaml#L60) |
| Empty group lookup | A group lookup that matches nothing. | [Details](routes.yaml#L63) |
| Member and guest principal lookup, projection and count | Looks up member and guest users. | [Details](routes.yaml#L66) |
| Direct and nested user and group memberships | Reads direct and nested memberships. | [Details](routes.yaml#L69) |
| Transitive subset, including 20 candidates | Checks up to 20 candidate groups. | [Details](routes.yaml#L72) |
| No matching membership | A membership check that matches nothing. | [Details](routes.yaml#L75) |
| All groups and security-only user groups | Gets all or only security group IDs. | [Details](routes.yaml#L78) |
| `/me` memberships for a member and a non-member, and the app-only refusal | Reads `/me` memberships, and refuses them to an application. | [Details](routes.yaml#L81) |
| User, group and membership continuation | Follows continuation links. | [Details](routes.yaml#L85) |
| Delegated profile over HTTPS with both audiences and discovery/key fetches | Reads the delegated profile over HTTPS. | [Details](routes.yaml#L88) |
| v1.0 delegated profile with all 3 audiences, with and without `appid` | Reads the profile with a v1.0 delegated token. | [Details](routes.yaml#L91) |
| v1.0 application-only user read with all 3 audiences, with and without `appid` | Reads a user with a v1.0 application token. | [Details](routes.yaml#L94) |
| v1.0 token with a v2.0 issuer rejected | Refuses a v1.0 token with a v2.0 issuer. | [Details](routes.yaml#L97) |
| Tokens: missing, malformed, tampered, wrong issuer or audience, expired, future | Refuses invalid tokens. | [Details](routes.yaml#L100) |
| Missing user, its documented error and deserialized error details | Reads the error for a missing user. | [Details](routes.yaml#L104) |
| `memberOf` on a missing user and its documented error | Reads the error for `memberOf` on a missing user. | [Details](routes.yaml#L107) |
| Default user properties without `$select` in list, get and `/me` | Returns default user properties without `$select`. | [Details](routes.yaml#L110) |
| `$select=aboutMe` refused with 501 on List users and returned on Get user | Refuses `aboutMe` on List users only. | [Details](routes.yaml#L113) |
| Application-only profile rejection | Refuses `/me` to an application. | [Details](routes.yaml#L116) |
| Application-only profile rejection's exact status, code and message | Matches the exact `/me` refusal. | [Details](routes.yaml#L119) |
| Injected 429 envelope and recovery | Returns an injected 429, then recovers. | [Details](routes.yaml#L122) |
| SDK retries and recovery | Lets the SDK retry and recover. | [Details](routes.yaml#L125) |
| SDK retry exhaustion and subsequent recovery | Lets the SDK exhaust its retries, then recovers. | [Details](routes.yaml#L128) |
| Shared tenant edits and membership removal | Reflects shared tenant edits. | [Details](routes.yaml#L131) |
| Seeded `request-id` values match the body, differ per error and repeat per seed | Derives `request-id` values from a seed. | [Details](routes.yaml#L134) |
<!-- table:coverage-2:end -->

Build the executable with `cargo build -j 6 --locked`. Set `AZURE_DOUBLE_BINARY` to that executable, then run `dotnet run --project tests/acceptance/graph/Graph.Acceptance.csproj`. The test program exits nonzero if any test fails. Pass a test name, from a scenario's `test` field in [routes.yaml](routes.yaml), after `--` to run one case. Set `GRAPH_CONTROL_CLOSE=1` to direct SDK connections to a control listener that closes every connection; every named test must fail against that control.

The [acceptance suite](../../../tests/acceptance/graph/suite.toml) includes every locked case from its [specification pack](../../../tests/acceptance/graph/pack.json). `test_reproduce_request_ids_from_seed` starts a second product, so it runs only when the test program starts the product itself; under the acceptance check, which starts one product for the suite, it reports skipped, and the suite excludes it. Set `GRAPH_SEED` to a 16-digit hexadecimal value to reproduce fixture identifiers and test order. Set `GRAPH_RESULTS` and `GRAPH_GENERATED` to output file paths to retain scenario results and generated values. An independent HTTP client checks resource creation, updates, deletion, tenant and principal isolation, and unchanged tenant state after rejected authentication or conditional imports.

To run the suite through the [acceptance check](../../../factory/checks/acceptance/README.md), build the images with Podman from one context: the repository, a Linux `azure-double` executable at its root, and a `fixture` directory with a test certificate authority's `root.pem` and the `localhost` server certificate `leaf.pem` and key `key.pem` it issues, made as `Fixture.Certificates` makes them and valid for the run. Build the product image with [Product.Containerfile](../../../tests/acceptance/graph/Product.Containerfile); it runs the executable as user 65532 and exports the product's installation root to `/fixture/product-root.pem`. Copy that file into the context's `fixture` directory, then build the client image with [Client.Containerfile](../../../tests/acceptance/graph/Client.Containerfile), which restores the locked NuGet packages from the configured package source and sets `GRAPH_EXTERNAL=1`, so the tests reach the product container instead of starting their own executable. The client trusts that root, so rebuild the client image whenever the product image changes. Build the tools image as the acceptance check describes. Set the client and tools image IDs in `suite.toml`, then run `cargo run --locked -p factory-acceptance-check --bin acceptance -- --image <product image> --suite tests/acceptance/graph/suite.toml --report <report file> --control`.

The [Python suite](../../../tests/acceptance/graph/python/suite.toml) starts the product with the same arguments as the .NET suite, and each of its tests serves the test issuer. Build the context and the product image as above, with [Product.Containerfile](../../../tests/acceptance/graph/Product.Containerfile), and copy `/fixture/product-root.pem` into the context's `fixture` directory. Then build the client image with [Client.Containerfile](../../../tests/acceptance/graph/python/Client.Containerfile), which takes `leaf.pem` and `key.pem` from that directory, from the checkout root:

```console
podman build --platform linux/amd64 -t localhost/graph-python-client -f tests/acceptance/graph/python/Client.Containerfile <context directory>
```

The client trusts the product image's root and serves the fixture certificate, so rebuild the client image whenever the product image changes. Build the tools image as the [acceptance check](../../../factory/checks/acceptance/README.md) describes, and set its ID as `tools` in the Python `suite.toml`. Then run `cargo run --locked -p factory-acceptance-check --bin acceptance -- --image <product image> --suite tests/acceptance/graph/python/suite.toml --report <report file> --control`.

## Not implemented

- `check-more-than-twenty-groups`: the [checkMemberGroups contract](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) permits up to 20 groups but does not establish the response above 20. No Azure reference run is authorized.
- `get-member-groups-over-result-limit`: [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) gives `Directory_ResultSizeLimitExceeded`; the pinned OpenAPI description gives `DirectoryResultSizeLimitExceeded`. No reference result resolves the spelling.
- `continue-membership-post-results`: the pinned OpenAPI description has `x-ms-pageable`, but the [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) and [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) documentation does not establish the continuation method, body or token rules.
- `membership-target-missing-exact-error`: no published contract or recorded result gives the status, code and message for `checkMemberGroups` or `getMemberGroups` on a target that doesn't exist. A [community report](https://community.powerplatform.com/forums/thread/details/?threadid=63866d0d-e239-4b05-b968-854add296573) shows only the message, and the [general error documentation](https://learn.microsoft.com/en-us/graph/errors) gives only general 404 guidance. The `transitiveMemberOf` and group membership reads on a missing object return the inferred 404 without a locked test.
- `check-duplicate-and-invalid-group-ids`: [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) warns that invalid IDs can fail the request but does not establish duplicate handling or exact malformed-ID responses.
- `principal-filter-collation-and-malformation`: the [user resource](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0) and [advanced queries](https://learn.microsoft.com/en-us/graph/aad-advanced-queries) documentation establishes filtering forms. It does not determine the selected property's collation or exact malformed-filter error.
- `supplied-seed-route-permissions`: [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0), [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) and [user memberOf](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) require permissions beyond the supplied seed on some routes. The locked open validation leaves full enforcement and exact wire errors unresolved.
- `conditional-access-challenge-selection`: [claims challenges](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge) describes 401 with a Bearer challenge; [Graph errors](https://learn.microsoft.com/en-us/graph/errors) also describes 403 `insufficient_claims`. The locked open validation leaves their selection conditions unresolved.
- Directory roles, `wids`, `federatedIdentityCredentials` and `signInSessionsValidFromDateTime`: the [shared tenant store](../../../crates/azure-double-directory/src/tenant.rs) does not model these values. The [user](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0) and [membership](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) documentation does not supply values for a local fixture.
