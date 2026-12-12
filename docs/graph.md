# Microsoft Graph

Azure Double serves the directory reads below through [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 routes in the `azure-double` executable. Import synthetic users, groups and membership edges through the [tenant management API](management.md#tenants). Each Graph request takes one immutable snapshot of that shared tenant. Management edits appear in the next request.

The request and response contracts come from [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/overview), the [v1.0 OpenAPI description at a55727ff617f5e834137b249c424af3af5d5595b](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml), and [Microsoft.Graph 5.99.0 source](https://github.com/microsoftgraph/msgraph-sdk-dotnet/tree/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated). The coverage below uses Microsoft.Graph 5.99.0 and Microsoft.Kiota.Http.HttpClientLibrary 1.17.1.

## Routes and queries

| Request | Result |
| --- | --- |
| `GET /v1.0/users`, `GET /v1.0/groups` | A resource collection |
| `GET /v1.0/users/{id-or-principal-name}` | A user, including a URL-encoded guest principal name |
| `GET /v1.0/groups/{id}` | A group |
| `GET /v1.0/directoryObjects/{id}` | A user or group with its concrete `@odata.type` |
| `GET /v1.0/me` | The delegated token's user |
| `GET /v1.0/users/{id}/memberOf`, `GET /v1.0/groups/{id}/memberOf` | Direct group memberships |
| `GET /v1.0/users/{id}/transitiveMemberOf`, `GET /v1.0/groups/{id}/transitiveMemberOf` | Direct and nested group memberships |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/checkMemberGroups` | The requested IDs that match transitive memberships |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/getMemberGroups` | Transitive group IDs; `securityEnabledOnly: true` restricts user-target results to security groups |

Collection reads accept `$select`, `$top`, `$count` and the selected `$filter` forms. Filters use string equality joined by `or` on `displayName`, `mailNickname`, `mail`, `userPrincipalName` and `onPremisesUserPrincipalName`. Quote a literal with single quotes and escape an embedded quote by doubling it. The covered filters use exact-case literals. Send `ConsistencyLevel: eventual` with the advanced user query in the coverage matrix.

A collection page contains at most `$top` resources, or 100 without `$top`. Follow the entire `@odata.nextLink` with the same authentication and required headers. It preserves the path and query options and uses the configured Graph origin. The request's `Host` header does not affect that origin. The last page has no continuation link.

`checkMemberGroups` accepts `{"groupIds":["<group-id>"]}` for at most 20 distinct existing groups. `getMemberGroups` accepts `{"securityEnabledOnly":false}` for results below the documented 11000-ID limit. Neither action implements continuation. Unsupported inputs return an emulator `NotImplemented` error. Azure's response for each unresolved case remains undetermined.

A missing user returns a Graph JSON error with status 404. A membership read (`memberOf`, `transitiveMemberOf`) or action (`checkMemberGroups`, `getMemberGroups`) on an object that doesn't exist returns 404 with code `Request_ResourceNotFound` and the message "Resource '{id}' does not exist or one of its queried reference-property objects are not present." That code and message are what Microsoft Graph returns for a membership read on a missing user, as reproduced in [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435) and [msgraph-sdk-dotnet#290](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/290). For the two actions, the same status and code are inferred: a public report of the same message for checkMemberGroups shows no status or code, and `membership-target-missing-exact-error` below stays open. Error details use `error.innerError` with `request-id`, `date` and `client-request-id`. The [host fault rules](management.md#fault-rules) supply throttling before Graph routing. The Graph provider contains no fault or throttling implementation.

## Local authentication

The resource server fetches `/{tenant}/.well-known/openid-configuration` for v1.0 tokens or `/{tenant}/v2.0/.well-known/openid-configuration` for v2.0 tokens from the authority origin, then fetches the document's `jwks_uri` over HTTP. The advertised key URL must use the configured authority's scheme and authority. Connections use IPv4 loopback and the configured port, while HTTP and TLS retain the configured hostname. No DNS lookup or redirect can send an authority request to another machine.

These token rules are **emulator-only**. Do not use them as production guidance for validating Microsoft's proprietary Graph tokens. Graph verifies RS256 with `ring` against the fetched RSA key, the discovery issuer, audience, `nbf` and `exp`. A v1.0 token uses the v1 issuer and may use either Graph resource URI audience spelling; a v2.0 token uses the v2 issuer. The accepted audiences are `https://graph.microsoft.com`, `https://graph.microsoft.com/` and `00000003-0000-0000-c000-000000000000`. The `tid` must identify a loaded tenant. A delegated token has a nonempty `scp`; its `oid` must resolve to a user in that tenant. An application token has nonempty `roles` and cannot read `/me`. Missing or invalid authentication returns 401 without a user representation.

The selected scenarios provide sufficient consent explicitly. Route-specific permission enforcement and conditional-access challenge selection are not modeled. No token-signature, issuer, audience, lifetime or HTTPS certificate check is disabled.

The [access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) documents the v1.0 issuer `https://sts.windows.net/{tenant}/`, the v1.0 `appid` claim and the v2.0 `azp` claim. Graph takes the issuer from the matching discovery document and does not require either client claim for these reads. The test issuer serves both discovery versions with its own generated signing keys; it never contacts Microsoft Entra ID.

| Setting | Meaning |
| --- | --- |
| `AZURE_DOUBLE_GRAPH_AUTHORITY` | An optional authority origin override; otherwise Graph uses the runtime's authority listener origin |
| `AZURE_DOUBLE_GRAPH_AUTHORITY_ROOT` | The PEM root certificate for HTTPS authority discovery and key requests; required with an HTTPS authority |
| `AZURE_DOUBLE_GRAPH_TIME` | Optional Unix seconds that stop Graph's clock at that instant; otherwise Graph follows the host clock |

Use the [HTTPS listener options](cli.md) to supply a certificate for `graph.microsoft.com`. Keep client certificate validation enabled and configure trust only for the test process or its container. On Windows, supplying a host certificate uses a process-local fallback certificate instead of persisting an installation root. This changes no trust store.

## Coverage

The named tests in [Program.cs](../tests/acceptance/graph/Program.cs) send requests through the pinned released SDK to the built executable. The fixture generates a test-only RSA issuer and certificates, serves discovery and JWKS over HTTPS, imports its own tenant, and removes its state afterward. It keeps the SDK's default Graph endpoint and uses the .NET connection callback to route that name to the local listener. Certificate name, chain and validity checks remain enabled.

The tests also check the authority request paths, continuation origins, action metadata, error timestamps and the SDK's minimum retry delay. Graph error dates follow the controlled service clock; injected throttling dates follow the host fault rule's clock.

| Scenario | Test |
| --- | --- |
| Directory collections, individual reads and concrete types | `test_read_directory_resources` |
| Group names, alias, mail and escaped literals | `test_lookup_groups` |
| Empty group lookup | `test_lookup_absent_group` |
| Member and guest principal lookup, projection and count | `test_lookup_member_and_guest_users` |
| Direct and nested user and group memberships | `test_read_direct_and_transitive_memberships` |
| Transitive subset, including 20 candidates | `test_check_transitive_group_subset` |
| No matching membership | `test_check_no_matching_memberships` |
| All groups and security-only user groups | `test_get_transitive_group_ids` |
| User, group and membership continuation | `test_follow_collection_continuations` |
| Delegated profile over HTTPS with both audiences and discovery/key fetches | `test_read_own_profile_over_trusted_https` |
| v1.0 delegated profile with all 3 audiences, with and without `appid` | `test_v1_delegated_profile` |
| v1.0 application-only user read with all 3 audiences, with and without `appid` | `test_v1_application_user_read` |
| v1.0 token with a v2.0 issuer rejected | `test_v1_wrong_issuer_rejected` |
| Missing, malformed, tampered, wrong-issuer, wrong-audience, expired and future tokens | `test_reject_invalid_authentication` |
| Missing user and deserialized error details | `test_read_missing_user_error` |
| Membership reads on a missing user or group | `test_read_missing_membership_target` |
| checkMemberGroups and getMemberGroups on a missing user, group or directory object | `test_check_missing_membership_target` |
| Application-only profile rejection | `test_reject_app_only_own_profile` |
| Injected 429 envelope and recovery | `test_injected_throttling_envelope` |
| SDK retries and recovery | `test_retry_throttling_and_recover` |
| SDK retry exhaustion and subsequent recovery | `test_exhaust_throttling_retries` |
| Shared tenant edits and membership removal | `test_reflect_shared_tenant_edits` |

Build the executable with `cargo build -j 6 --locked`. Set `AZURE_DOUBLE_BINARY` to that executable, then run `dotnet run --project tests/acceptance/graph/Graph.Acceptance.csproj`. The test program exits nonzero if any test fails. Pass a test name after `--` to run one case. Set `GRAPH_CONTROL_CLOSE=1` to direct SDK connections to a control listener that closes every connection; every named test must fail against that control.

The [acceptance suite](../tests/acceptance/graph/suite.toml) includes every locked case from its [specification pack](../tests/acceptance/graph/pack.json). Set `GRAPH_SEED` to a 16-digit hexadecimal value to reproduce fixture identifiers and test order. Set `GRAPH_RESULTS` and `GRAPH_GENERATED` to output file paths to retain scenario results and generated values. An independent HTTP client checks resource creation, updates, deletion, tenant and principal isolation, and unchanged tenant state after rejected authentication or conditional imports.

## Not implemented

- `check-more-than-twenty-groups`: the [checkMemberGroups contract](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) permits up to 20 groups but does not establish the response above 20. No Azure reference run is authorized.
- `get-member-groups-over-result-limit`: [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) gives `Directory_ResultSizeLimitExceeded`; the pinned OpenAPI description gives `DirectoryResultSizeLimitExceeded`. No reference result resolves the spelling.
- `continue-membership-post-results`: the pinned OpenAPI description has `x-ms-pageable`, but the [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) and [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) documentation does not establish the continuation method, body or token rules.
- `app-only-own-profile-exact-error`: [user-get](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) prohibits application permissions for `/me`, but the locked open validation has no established rejection status, code and message together.
- `membership-target-missing-exact-error`: the [general error documentation](https://learn.microsoft.com/en-us/graph/errors) and [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) do not establish `Request_ResourceNotFound` for a missing action target.
- `check-duplicate-and-invalid-group-ids`: [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0) warns that invalid IDs can fail the request but does not establish duplicate handling or exact malformed-ID responses.
- `principal-filter-collation-and-malformation`: the [user resource](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0) and [advanced queries](https://learn.microsoft.com/en-us/graph/aad-advanced-queries) documentation establishes filtering forms. It does not determine the selected property's collation or exact malformed-filter error.
- `supplied-seed-route-permissions`: [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0), [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0) and [user memberOf](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) require permissions beyond the supplied seed on some routes. The locked open validation leaves full enforcement and exact wire errors unresolved.
- `conditional-access-challenge-selection`: [claims challenges](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge) describes 401 with a Bearer challenge; [Graph errors](https://learn.microsoft.com/en-us/graph/errors) also describes 403 `insufficient_claims`. The locked open validation leaves their selection conditions unresolved.
- Directory roles, `wids`, `federatedIdentityCredentials` and `signInSessionsValidFromDateTime`: the [shared tenant store](../crates/azure-double-directory/src/tenant.rs) does not model these values. The [user](https://learn.microsoft.com/en-us/graph/api/resources/user?view=graph-rest-1.0) and [membership](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0) documentation does not supply values for a local fixture.
