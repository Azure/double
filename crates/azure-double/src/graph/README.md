# Microsoft Graph provider

How the Graph provider validates tokens, pages collections, and chooses its answers. Users read [Microsoft Graph](../../../../docs/services/graph/README.md); this page is for changing the code.

## Sources

The request and response contracts come from [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/overview), the [v1.0 OpenAPI description at a55727f](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml), and the [Microsoft.Graph 5.99.0 source](https://github.com/microsoftgraph/msgraph-sdk-dotnet/tree/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated).

## Fetching the authority

The resource server fetches the discovery document from the authority origin, then the document's `jwks_uri`, over HTTPS or plain HTTP as the authority origin's scheme says. The advertised key URL must use the configured authority's scheme and host. Connections go to IPv4 loopback on the configured port, while HTTP and TLS keep the configured host name, so no Domain Name System (DNS) lookup or redirect can send an authority request to another machine.

Graph verifies RS256 with `ring` against the fetched RSA key. The audience and issuer claims identify the token; they don't choose network destinations. The test issuer serves both discovery versions with its own generated signing keys and never contacts Microsoft Entra ID.

## Authorization

A request that the provider refuses and the [authorizer](../../../../docs/providers.md) lets through runs as an application principal that can read every service principal, not only its own. Supported `/me` requests still return `400 BadRequest` for it. Denying an empty filtered result to a role-less application is an emulator choice.

## Error messages

Applications read the code, not the message, so the user pages give only the `404` message. The others:

- `401 InvalidAuthenticationToken`: "The bearer token is missing or invalid. Supply a valid token from the configured local authority."
- `403 Authorization_RequestDenied`: "Insufficient privileges to complete the operation."
- `400 BadRequest` on `/me` for an application token: "/me request is only valid with delegated authentication flow."
- `404` for a missing service principal by `appId`: a message that names the `appId`.

A service principal collection's `@odata.context` names `$metadata#servicePrincipals`, with the selected properties in parentheses when the request has `$select`, as the examples on [List servicePrincipals](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-list?view=graph-rest-1.0#examples) show. A selected single read adds `/$entity`, as the examples on [Get servicePrincipal](https://learn.microsoft.com/en-us/graph/api/serviceprincipal-get?view=graph-rest-1.0#examples) show.

## Page ranges

[Verus](https://github.com/verus-lang/verus) checks the [page range](range.rs) that every collection page uses, for every filtered count, offset, and positive page size:

- An offset past the filtered count fails.
- Otherwise the page holds exactly the smaller of the page size and the remaining count, from the offset on.
- A page has a next offset exactly when results remain after it. That offset is the first remaining position, past the page's own offset, with no overflow, so each next-page request advances or ends the walk.
- Following those offsets from zero visits every position once, in order, and stops.

The proof assumes the filtered results and their order stay the same between requests. It doesn't cover filtering, ordering, the cursor encoding in `@odata.nextLink`, authorization, or HTTP: the [collection paging tests](../graph.rs), the [service principal paging tests](../../tests/graph_service_principals.rs), and the released-client scenarios cover those. [Run the proof](../../../../docs/local-checks.md#graph-page-range-proof) separately from the tests.

## Throttling

The [host fault rules](../../../../docs/management.md#fault-rules) answer before Graph routes a request. The Graph provider holds no fault or throttling code.

## Client sources

The client source lines that build each request in [Client requests](../../../../docs/services/graph/operations.md#client-requests):

- Azure CLI 2.94.1 service principal lookup by `servicePrincipalNames`: [keyvault/custom.py#L634](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/custom.py#L634), [keyvault/custom.py#L779](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/custom.py#L779), [role/util.py#L19](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/util.py#L19), [role/custom.py#L1628](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1628), [role/custom.py#L1866](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1866), [_graph_client.py#L184](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L184), [_graph_client.py#L361](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L361).
- `az ad sp show`: [role/custom.py#L1397](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1397), [_graph_client.py#L194](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L194).
- `az ad user list`: [role/custom.py#L2192](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L2192), [_graph_client.py#L297](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L297).
- `az ad user show`: [role/custom.py#L2184](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L2184), [_graph_client.py#L307](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L307).
- `az ad group list`: [role/custom.py#L2235](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L2235), [_graph_client.py#L247](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L247).
- `az ad group member check`: [role/_validators.py#L20](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_validators.py#L20), [role/custom.py#L2275](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L2275), [_graph_client.py#L237](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L237).
- Microsoft.Graph 5.99.0: [ServicePrincipalsRequestBuilder.cs#L69](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipals/ServicePrincipalsRequestBuilder.cs#L69), [ServicePrincipalItemRequestBuilder.cs#L195](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipals/Item/ServicePrincipalItemRequestBuilder.cs#L195), [ServicePrincipalsWithAppIdRequestBuilder.cs#L27](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated/ServicePrincipalsWithAppId/ServicePrincipalsWithAppIdRequestBuilder.cs#L27).

## Acceptance fixture

The [.NET fixture](../../../../tests/acceptance/graph/Fixture.cs) generates a test-only RSA issuer and certificates, serves discovery and signing keys over HTTPS, imports its own tenant, and removes its state afterward. It sets the client's base URL to the listener's `/v1.0` URL and rejects requests to any other origin. The client trusts only the product's exported installation root, and Azure Double trusts the fixture issuer's root through `--trust-root`.

The tests pass the `GraphServiceClient` an `HttpClient` with Kiota's `RetryHandler` and a request observer in place of the SDK's default handlers. They also check the authority request paths, continuation origins, action metadata, error timestamps, and the SDK's minimum retry delay. The fixture stops the [service time](../../../../docs/management.md#service-time) at a fixed instant before it signs tokens.

An independent HTTP client checks resource creation, updates, deletion, tenant and principal isolation, and unchanged tenant state after rejected authentication or conditional imports.

`cargo xtask acceptance-suite graph` builds the product image with [Product.Containerfile](../../../../tests/acceptance/graph/Product.Containerfile), which runs the executable as user 65532 and exports the installation root. The [Client.Containerfile](../../../../tests/acceptance/graph/Client.Containerfile) restores the locked NuGet packages and sets `GRAPH_EXTERNAL=1`, so the tests reach the product container. The test program makes the test certificate authority with `--certificates <directory>`.

The [Python suite](../../../../tests/acceptance/graph/python/suite.toml) starts the product with the same arguments, and each of its tests serves the test issuer. Its [Client.Containerfile](../../../../tests/acceptance/graph/python/Client.Containerfile) takes the same product root and test certificate.

## Sources of unresolved answers

- `404` for a missing user and its `memberOf`: [Microsoft Learn](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user), [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435), and [msgraph-sdk-dotnet#290](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/290). The same answer for groups, other directory objects, service principals, and `transitiveMemberOf` is inferred.
- `404` for a missing service principal by `appId`: no Microsoft recording shows it. The message that names the `appId` is Azure Double's own choice, inferred from the [object-ID recording](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_service_principal_scenario.yaml#L997).
- The `403` code and message come from the [JSON batching example](https://learn.microsoft.com/en-us/graph/json-batching#example-json-batch-response).
- The `/me` refusal comes from [msgraph-sdk-php#1163](https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163) and [msgraph-sdk-dotnet#1681](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681), which report it for `GET /me`. Azure Double applies it to the membership forms too.
- A missing membership action target: a [community report](https://community.powerplatform.com/forums/thread/details/?threadid=63866d0d-e239-4b05-b968-854add296573) shows only the message, and [Graph errors](https://learn.microsoft.com/en-us/graph/errors) gives only general `404` guidance.
- The [shared tenant store](../../../azure-double-directory/src/tenant.rs) doesn't model directory roles, `wids`, `federatedIdentityCredentials`, or `signInSessionsValidFromDateTime`, and the documentation supplies no values for a local fixture.
