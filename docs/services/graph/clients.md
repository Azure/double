# Tested clients

[Microsoft Graph](README.md) / Tested clients

The released client tests of Microsoft Graph, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Microsoft.Graph` 5.99.0<br>`Microsoft.Kiota.Http.HttpClientLibrary` 1.17.1 | [suite.toml](../../../tests/acceptance/graph/suite.toml)<br>[pack.json](../../../tests/acceptance/graph/pack.json) | `cargo xtask acceptance-suite graph` |
| Python | `msgraph-sdk` 1.68.0 | [suite.toml](../../../tests/acceptance/graph/python/suite.toml)<br>[tests.json](../../../tests/acceptance/graph/python/tests.json)<br>[pack.json](../../../tests/acceptance/graph/python/pack.json) | `cargo xtask acceptance-suite graph/python` |

`suite.toml` pins the client versions, lists the required cases, and gives the reason for each case it excludes. `pack.json` gives each case's contract. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs a suite on Linux with Podman. Both suites call Microsoft Graph API version `v1.0`. No acceptance run is recorded.

Both suites sign their own tokens with a test issuer and reach Graph over HTTPS with certificate validation on. Sign-in through the Microsoft Authentication Library (MSAL) or Azure Identity isn't covered. `reproduce-request-ids-from-seed` starts a second product, so the suite excludes it, and it runs only when the test program starts the product itself.

Rust tests send the same requests without a released client: [graph_service_principals.rs](../../../crates/azure-double/tests/graph_service_principals.rs) for service principals, [graph_bearer.rs](../../../crates/azure-double/tests/graph_bearer.rs) for tokens, [graph_queries.rs](../../../crates/azure-double/tests/graph_queries.rs) for query options, and [graph_membership.rs](../../../crates/azure-double/tests/graph_membership.rs) for membership actions. [client.rs](../../../crates/azure-double/tests/client.rs) runs the Azure CLI 2.94.1 user and group commands.

### Run the .NET suite directly

1. Build the executable with `cargo build -j 6 --locked`, and set `AZURE_DOUBLE_BINARY` to it.
2. Run `dotnet run --project tests/acceptance/graph/Graph.Acceptance.csproj`. The program exits nonzero if any test fails.
3. To run one test, pass its name, such as `test_lookup_groups`, after `--`.

Set `GRAPH_SEED` to 16 hexadecimal digits to repeat the fixture identifiers and test order. Set `GRAPH_RESULTS` and `GRAPH_GENERATED` to file paths to keep the results and generated values. Set `GRAPH_CONTROL_CLOSE=1` to send the client to a listener that closes every connection, where every test must fail.

To run one Python test, pass `--test <name>` to [run.py](../../../tests/acceptance/graph/python/run.py).

## Runs against Azure

Add `--azure <subscription> --test-tenant <tenant-id>` to either command to run the cases against a Microsoft Entra tenant, as [Run suites against Azure](../../run-suites-against-azure.md) describes.

The runner needs the right to create and permanently delete users, groups, app registrations, and service principals, and to grant tenant-wide admin consent. A run creates 2 users, 20 security groups, 2 Microsoft 365 groups, and 2 app registrations, and signs in only as applications.

[Azure.cs](../../../tests/acceptance/graph/Azure.cs#L41) lists the cases that run on Azure and gives the reason for each skipped one. The Python run skips `python-list-groups`, because it lists the whole directory.

The report goes to `target/acceptance-suite/graph/azure-report.json` or `target/acceptance-suite/graph-python/azure-report.json`. The program doesn't record headers and bodies, so a Graph run leaves no `azure-exchanges.json`. Run `test_run_azure.py -v` in `tests/acceptance/graph/python` with the client image's Python to check what the report holds, without a tenant.

## Cases by client

The matrix describes the supplied .NET cases. No acceptance run is recorded for them, so each Supported row of the coverage matrix that the portal catalog reads says `Acceptance: not run`. [clients.yaml](clients.yaml) holds each row's details.

<!-- table:coverage:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| `read-directory-resources` | Reads users, groups and directory objects with their concrete types. | Supported | [Details](clients.yaml#L43) |
| `lookup-groups` | Looks groups up by name, alias, mail and escaped literals. | Supported | [Details](clients.yaml#L47) |
| `lookup-absent-group` | Answers an empty result for a group lookup that matches nothing. | Supported | [Details](clients.yaml#L51) |
| `lookup-member-and-guest-users` | Looks up member and guest users with projection and count. | Supported | [Details](clients.yaml#L55) |
| `read-direct-and-transitive-memberships` | Reads direct and nested memberships of users and groups. | Supported | [Details](clients.yaml#L59) |
| `check-transitive-group-subset` | Returns the requested group IDs that match transitive memberships. | Supported | [Details](clients.yaml#L63) |
| `check-no-matching-memberships` | Returns no IDs when no membership matches. | Supported | [Details](clients.yaml#L67) |
| `get-transitive-group-ids` | Returns all transitive group IDs, or only security groups. | Supported | [Details](clients.yaml#L71) |
| `read-own-group-memberships` | Reads the signed-in user's memberships through `/me`. | Supported | [Details](clients.yaml#L75) |
| `follow-collection-continuations` | Follows continuation links for users, groups and memberships. | Supported | [Details](clients.yaml#L79) |
| `read-own-profile-over-trusted-https` | Reads the delegated user's profile over trusted HTTPS. | Supported | [Details](clients.yaml#L83) |
| `reject-invalid-authentication` | Refuses missing, malformed, tampered, expired and misdirected tokens. | Supported | [Details](clients.yaml#L87) |
| `read-missing-user-error` | Answers a missing user with its documented error. | Supported | [Details](clients.yaml#L91) |
| `reproduce-request-ids-from-seed` | Derives error `request-id` values from a seed. | Supported | [Details](clients.yaml#L95) |
| `read-missing-membership-target` | Missing-user `memberOf` answers the error from msgraph-sdk-dotnet issue 1435. | Supported | [Details](clients.yaml#L99) |
| `read-default-user-properties` | Returns the default user properties without `$select`. | Supported | [Details](clients.yaml#L103) |
| `reject-single-user-properties-on-user-list` | Refuses single-user properties on List users. | Supported | [Details](clients.yaml#L107) |
| `reject-app-only-own-profile` | Refuses `/me` for an application-only token. | Supported | [Details](clients.yaml#L111) |
| `app-only-own-profile-exact-error` | Matches the application-only `/me` error's status, code and message. | Supported | [Details](clients.yaml#L115) |
| `injected-throttling-envelope` | Returns an injected 429 envelope, then recovers. | Supported | [Details](clients.yaml#L119) |
| `retry-throttling-and-recover` | Lets the SDK retry throttled requests and recover. | Supported | [Details](clients.yaml#L123) |
| `exhaust-throttling-retries` | Lets the SDK exhaust its retries, then recovers. | Supported | [Details](clients.yaml#L127) |
| `reflect-shared-tenant-edits` | Reflects shared tenant edits and membership removal. | Supported | [Details](clients.yaml#L131) |
| `lookup-service-principal-by-name` | Looks a service principal up by one of its names. | Supported | [Details](clients.yaml#L135) |
| `filter-service-principals-by-app-id` | Filters service principals by `appId`, joined with `or`. | Supported | [Details](clients.yaml#L139) |
| `follow-service-principal-continuations` | Follows service principal pages with a filtered total. | Supported | [Details](clients.yaml#L143) |
| `project-service-principal-certificates` | Projects service principal certificates by default and on selection. | Supported | [Details](clients.yaml#L147) |
| `read-service-principal-by-id` | Reads a service principal by ID. | Supported | [Details](clients.yaml#L151) |
| `read-service-principal-by-app-id` | Reads a service principal by `appId`. | Supported | [Details](clients.yaml#L155) |
| `reject-roleless-other-service-principal` | Denies a role-less application's read of another service principal. | Supported | [Details](clients.yaml#L159) |
| `read-missing-service-principal-app-id` | Answers a missing service principal `appId` with an error. | Supported | [Details](clients.yaml#L163) |
| `check-more-than-twenty-groups` | The result for more than 20 group IDs isn't documented. | Not implemented | [Details](clients.yaml#L167) |
| `get-member-groups-over-result-limit` | The result-limit error code is documented inconsistently. | Not implemented | [Details](clients.yaml#L171) |
| `continue-membership-post-results` | Continuation of membership POST results isn't defined. | Not implemented | [Details](clients.yaml#L175) |
| `membership-target-missing-exact-error` | The exact error for a missing membership target isn't documented. | Not implemented | [Details](clients.yaml#L179) |
| `check-duplicate-and-invalid-group-ids` | The result for duplicate and invalid group IDs isn't documented. | Not implemented | [Details](clients.yaml#L183) |
| `principal-filter-collation-and-malformation` | Filter collation and malformed filters aren't determined. | Not implemented | [Details](clients.yaml#L187) |
| `supplied-seed-route-permissions` | The supplied seed lacks permissions some routes need. | Not implemented | [Details](clients.yaml#L191) |
| `conditional-access-challenge-selection` | When to answer a 401 or 403 claims challenge isn't determined. | Not implemented | [Details](clients.yaml#L195) |
| Service principal `customSecurityAttributes` | Reads omit `customSecurityAttributes` and selecting it answers 501. | Unsupported | [Details](clients.yaml#L199) |
| Scenarios need directory roles, wids or two other fields. | The shared tenant store doesn't model these fields. | Unsupported | [Details](clients.yaml#L203) |
| The application signs in, obtains tokens, reads signing keys and signs out. | The Microsoft Entra authority serves sign-in, not Microsoft Graph. | Unsupported | [Details](clients.yaml#L208) |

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

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| Supported | Azure Double supports the behavior. The row's details give its evidence. |
| Not implemented | Azure Double doesn't implement the behavior. The row's details say why. |
| Unsupported | Azure Double doesn't support the behavior. The row's details say why. |
| Open | No live Azure tenant has confirmed the behavior. |
| Partly unresolved | Part of the behavior is unresolved against Azure. |
<!-- table:statuses:end -->

### Coverage details

Each row's details in [clients.yaml](clients.yaml) give the contract a matrix row follows and the tests that assert it, and the Status column says whether a live Azure tenant confirms it. Links to `Program.cs` identify released-client assertions. Links marked HTTP identify direct requests to Azure Double. These citations identify tests, not run results or comparisons against a live Azure tenant.

<!-- table:coverage-details:start -->
| Behavior | Summary | Status | Details |
| --- | --- | --- | --- |
| `read-directory-resources` | OpenAPI description; Program.cs, including a v1 token test. | Open | [Details](clients.yaml#L215) |
| `lookup-groups` | Graph SDK `GroupsRequestBuilder`; Program.cs. | Open | [Details](clients.yaml#L220) |
| `lookup-absent-group` | OpenAPI description; Program.cs. | Open | [Details](clients.yaml#L225) |
| `lookup-member-and-guest-users` | Graph SDK `UsersRequestBuilder`; Program.cs. | Open | [Details](clients.yaml#L230) |
| `read-direct-and-transitive-memberships` | OpenAPI description; Program.cs. | Open | [Details](clients.yaml#L235) |
| `check-transitive-group-subset` | Graph SDK `CheckMemberGroupsPostResponse`; Program.cs. | Open | [Details](clients.yaml#L240) |
| `check-no-matching-memberships` | OpenAPI description; Program.cs. | Open | [Details](clients.yaml#L245) |
| `get-transitive-group-ids` | OpenAPI description; Program.cs. | Open | [Details](clients.yaml#L250) |
| `read-own-group-memberships` | Pinned getMemberGroups operation; Program.cs and an HTTP test. | Open | [Details](clients.yaml#L255) |
| `follow-collection-continuations` | Graph SDK pagination response; Program.cs. | Open | [Details](clients.yaml#L260) |
| `read-own-profile-over-trusted-https` | Graph SDK `MeRequestBuilder`; Program.cs, including a v1 token test. | Open | [Details](clients.yaml#L265) |
| `reject-invalid-authentication` | OpenAPI description; Program.cs, including a v1 token test. | Open | [Details](clients.yaml#L270) |
| `read-missing-user-error` | Learn troubleshooting article; Program.cs. | Open | [Details](clients.yaml#L275) |
| `reproduce-request-ids-from-seed` | `AZURE_DOUBLE_GRAPH_SEED` and Graph SDK `InnerError`; Program.cs and a unit test. | Open | [Details](clients.yaml#L280) |
| `read-missing-membership-target` | msgraph-sdk-dotnet issue 1435; Program.cs. | Open | [Details](clients.yaml#L286) |
| `read-default-user-properties` | List users query parameters; Program.cs. | Open | [Details](clients.yaml#L291) |
| `reject-single-user-properties-on-user-list` | List users response; Program.cs. | Open | [Details](clients.yaml#L296) |
| `reject-app-only-own-profile` | Graph SDK `MeRequestBuilder`; Program.cs. | Open | [Details](clients.yaml#L301) |
| `app-only-own-profile-exact-error` | msgraph-sdk-php issue 1163; Program.cs. | Open | [Details](clients.yaml#L306) |
| `injected-throttling-envelope` | Kiota `RetryHandler`; Program.cs. | Open | [Details](clients.yaml#L311) |
| `retry-throttling-and-recover` | Kiota `RetryHandler`; Program.cs. | Open | [Details](clients.yaml#L316) |
| `exhaust-throttling-retries` | Kiota `RetryHandler`; Program.cs. | Open | [Details](clients.yaml#L321) |
| `reflect-shared-tenant-edits` | OpenAPI description; Program.cs. | Open | [Details](clients.yaml#L326) |
| `lookup-service-principal-by-name` | Pinned properties and the Azure CLI filter; Program.cs and HTTP tests. | Open | [Details](clients.yaml#L331) |
| `filter-service-principals-by-app-id` | Pinned properties and list query parameters; HTTP tests. | Open | [Details](clients.yaml#L336) |
| `follow-service-principal-continuations` | Pinned list query parameters; Program.cs and an HTTP test. | Open | [Details](clients.yaml#L342) |
| `project-service-principal-certificates` | Pinned list and keyCredential contracts; HTTP tests. | Partly unresolved | [Details](clients.yaml#L348) |
| Service principal `customSecurityAttributes` | Pinned resource contract; HTTP tests. | Open | [Details](clients.yaml#L355) |
| `read-service-principal-by-id` | Graph SDK `ServicePrincipalItemRequestBuilder`; Program.cs. | Open | [Details](clients.yaml#L360) |
| `read-service-principal-by-app-id` | Graph SDK `ServicePrincipalsWithAppIdRequestBuilder`; Program.cs and an HTTP test. | Open | [Details](clients.yaml#L365) |
| `reject-roleless-other-service-principal` | Pinned list permissions; Program.cs and HTTP tests. | Open | [Details](clients.yaml#L370) |
| `read-missing-service-principal-app-id` | SharePoint Embedded `ApplicationService.ts`; Program.cs. | Open | [Details](clients.yaml#L376) |
<!-- table:coverage-details:end -->

### Python client

The [Python suite](../../../tests/acceptance/graph/python/suite.toml) runs `msgraph-sdk` 1.68.0 with an application token from a test issuer, over HTTPS with certificate validation. It covers these three scenarios and no sign-in. The [Python expectations](../../../tests/acceptance/graph/python/pack.json) give each scenario's contract.

<!-- table:python-client:start -->
| Scenario | Summary | Details |
| --- | --- | --- |
| `python-list-groups` | Lists the 3 seeded groups. | [Details](clients.yaml#L385) |
| `python-follow-group-continuation` | Follows 1 continuation link on the group list. | [Details](clients.yaml#L388) |
| `python-read-missing-user-error` | Reads the 404 `ODataError` for a missing user. | [Details](clients.yaml#L391) |
<!-- table:python-client:end -->
