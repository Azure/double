# Microsoft Graph routes and queries

Azure Double serves the directory reads below through [Microsoft Graph](https://learn.microsoft.com/en-us/graph/overview) v1.0 routes in the `azure-double` executable. Import synthetic users, groups and membership edges through the [tenant management API](../../management.md#tenants). Each Graph request takes one immutable snapshot of that shared tenant. Management edits appear in the next request.

The request and response contracts come from [Microsoft Learn](https://learn.microsoft.com/en-us/graph/api/overview), the [v1.0 OpenAPI description at a55727ff617f5e834137b249c424af3af5d5595b](https://github.com/microsoftgraph/msgraph-metadata/blob/a55727ff617f5e834137b249c424af3af5d5595b/openapi/v1.0/openapi.yaml), and [Microsoft.Graph 5.99.0 source](https://github.com/microsoftgraph/msgraph-sdk-dotnet/tree/e5344a986b532dc59c63035c5fb30c5ca605b176/src/Microsoft.Graph/Generated). The coverage below uses Microsoft.Graph 5.99.0 and Microsoft.Kiota.Http.HttpClientLibrary 1.17.1.

## Routes and queries

| Request | Result |
| --- | --- |
| `GET /v1.0/users`, `GET /v1.0/groups` | A resource collection |
| `GET /v1.0/users/{id-or-principal-name}` | A user, including a URL-encoded guest principal name |
| `GET /v1.0/groups/{id}` | A group |
| `GET /v1.0/directoryObjects/{id}` | A user or group with its concrete `@odata.type` |
| `GET /v1.0/me` | The delegated token's user |
| `GET /v1.0/me/memberOf`, `POST /v1.0/me/checkMemberGroups`, `POST /v1.0/me/getMemberGroups` | The same memberships and actions for the delegated token's user; [getMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-getmembergroups?view=graph-rest-1.0#http-request), [checkMemberGroups](https://learn.microsoft.com/en-us/graph/api/directoryobject-checkmembergroups?view=graph-rest-1.0#http-request) and [memberOf](https://learn.microsoft.com/en-us/graph/api/user-list-memberof?view=graph-rest-1.0#http-request) document these forms |
| `GET /v1.0/users/{id}/memberOf`, `GET /v1.0/groups/{id}/memberOf` | Direct group memberships |
| `GET /v1.0/users/{id}/transitiveMemberOf`, `GET /v1.0/groups/{id}/transitiveMemberOf` | Direct and nested group memberships |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/checkMemberGroups` | The requested IDs that match transitive memberships |
| `POST /v1.0/{users,groups,directoryObjects}/{id}/getMemberGroups` | Transitive group IDs; `securityEnabledOnly: true` restricts user-target results to security groups |

Collection reads accept `$select`, `$top`, `$count` and the selected `$filter` forms. Filters use string equality joined by `or` on `displayName`, `mailNickname`, `mail`, `userPrincipalName` and `onPremisesUserPrincipalName`. Quote a literal with single quotes and escape an embedded quote by doubling it. The covered filters use exact-case literals. Send `ConsistencyLevel: eventual` with the advanced user query in the coverage matrix.

In a `$filter` value, use `+` or `%20` for a space, as in the [Microsoft Graph query encoding examples](https://learn.microsoft.com/en-us/graph/query-parameters#encoding-query-parameters). Encode a literal plus sign as `%2B`. For example, `$filter=mail+eq+'member%2Btag@tenant.example'` matches `member+tag@tenant.example`.

Single-resource reads accept only `$select`. `checkMemberGroups` and `getMemberGroups` accept no query options. Azure Double returns `501 Not Implemented` with error code `NotImplemented` when a route does not model a supplied query option.

Without `$select`, a user carries only the properties that [List users](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#optional-query-parameters) and [Get user](https://learn.microsoft.com/en-us/graph/api/user-get?view=graph-rest-1.0) return by default, and a group carries only the properties that the [group resource](https://learn.microsoft.com/en-us/graph/api/resources/group?view=graph-rest-1.0#properties) marks as returned by default. With `$select`, a resource carries the named properties and `id`. `$select` on `/users` that names a property List users says only a single-user read returns, such as `aboutMe`, answers `501`, as [List users](https://learn.microsoft.com/en-us/graph/api/user-list?view=graph-rest-1.0#response) documents.

A collection page contains at most `$top` resources, or 100 without `$top`. Follow the entire `@odata.nextLink` with the same authentication and required headers. It preserves the path and query options and uses the configured Graph origin. The request's `Host` header does not affect that origin. The last page has no continuation link.

`checkMemberGroups` accepts `{"groupIds":["<group-id>"]}` for at most 20 distinct existing groups. `getMemberGroups` accepts `{"securityEnabledOnly":false}` for results below the documented 11000-ID limit. Neither action implements continuation. Unsupported inputs return an emulator `NotImplemented` error. Azure's response for each unresolved case remains undetermined.

A user, group or directory object that doesn't exist, read directly or through `memberOf` or `transitiveMemberOf`, returns 404 with code `Request_ResourceNotFound` and the message "Resource '{id}' does not exist or one of its queried reference-property objects are not present.", with the ID or principal name as the path gives it. Microsoft Learn shows that code and message for [a user that a query can't find](https://learn.microsoft.com/en-us/troubleshoot/entra/entra-id/users-groups-entra-apis/microsoft-graph-api-query-can-not-get-business-to-business-user), and [msgraph-sdk-dotnet#1435](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1435) and [msgraph-sdk-dotnet#290](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/290) reproduce them with status 404 for a missing user's `memberOf`. The same answer for groups, other directory objects and `transitiveMemberOf` is inferred from those sources. No source shows the answer to `checkMemberGroups` or `getMemberGroups` on an object that doesn't exist, so those return the emulator's `NotImplemented` error, and `membership-target-missing-exact-error` below stays open. Error details use `error.innerError` with `request-id`, `date` and `client-request-id`. The [host fault rules](../../management.md#fault-rules) supply throttling before Graph routing. The Graph provider contains no fault or throttling implementation.

## Local authentication

The resource server fetches `/{tenant}/.well-known/openid-configuration` for v1.0 tokens or `/{tenant}/v2.0/.well-known/openid-configuration` for v2.0 tokens from the authority origin, then fetches the document's `jwks_uri`, over HTTPS or plain HTTP as the authority origin's scheme says. The advertised key URL must use the configured authority's scheme and authority. Connections use IPv4 loopback and the configured port, while HTTP and TLS retain the configured hostname. No DNS lookup or redirect can send an authority request to another machine.

These token rules are **emulator-only**. Do not use them as production guidance for validating Microsoft's proprietary Graph tokens. Graph verifies RS256 with `ring` against the fetched RSA key, the discovery issuer, audience, `nbf` and `exp`. A v1.0 token uses the v1 issuer and may use either Graph resource URI audience spelling; a v2.0 token uses the v2 issuer. The accepted audiences are `https://graph.microsoft.com`, `https://graph.microsoft.com/` and `00000003-0000-0000-c000-000000000000`. The `tid` must identify a loaded tenant. A delegated token has a nonempty `scp`; its `oid` must resolve to a user in that tenant. An application token has nonempty `roles` and cannot read `/me` or its membership forms. Each answers 400 with code `BadRequest` and the message "/me request is only valid with delegated authentication flow.", the response that [msgraph-sdk-php#1163](https://github.com/microsoftgraph/msgraph-sdk-php/issues/1163) quotes for `GET /me` and [msgraph-sdk-dotnet#1681](https://github.com/microsoftgraph/msgraph-sdk-dotnet/issues/1681) reports through Microsoft.Graph v5. The same answer for the membership forms is inferred from those reports. Missing or invalid authentication returns 401 without a user representation.

The selected scenarios provide sufficient consent explicitly. Route-specific permission enforcement and conditional-access challenge selection are not modeled. No token-signature, issuer, audience, lifetime or HTTPS certificate check is disabled.

The [access-token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) documents the v1.0 issuer `https://sts.windows.net/{tenant}/`, the v1.0 `appid` claim and the v2.0 `azp` claim. Graph takes the issuer from the matching discovery document and does not require either client claim for these reads. The test issuer serves both discovery versions with its own generated signing keys; it never contacts Microsoft Entra ID.

| Setting | Meaning |
| --- | --- |
| `AZURE_DOUBLE_GRAPH_AUTHORITY` | An optional authority origin override; otherwise Graph uses the runtime's authority listener origin |

Use the [HTTPS listener options](../../cli.md#serve-a-listener-over-https) to serve Graph at `localhost` and trust the local certificate in the client. Graph reads the local HTTPS authority's discovery document and signing keys with the same trust as every provider, described in [What Azure Double trusts](../../cli.md#what-azure-double-trusts), and needs no root setting of its own. The audience and issuer claims identify the token; they do not choose network destinations.

## Coverage

The named tests in [Program.cs](../../../tests/acceptance/graph/Program.cs) send requests through the pinned released SDK to the built executable. The fixture generates a test-only RSA issuer and certificates, serves discovery and JWKS over HTTPS, imports its own tenant, and removes its state afterward. It sets `GraphServiceClient`'s `baseUrl` to the localhost HTTPS listener's `/v1.0` URL and rejects requests to any other origin. The Graph client trusts only the product's exported installation root. Azure Double trusts the separate fixture issuer root through `--trust-root`. Certificate name, chain and validity checks remain enabled. The tests pass the `GraphServiceClient` an `HttpClient` with Kiota's `RetryHandler` and a request observer, in place of the SDK's default handlers, and an anonymous authentication provider; each request carries a token from the test issuer. Sign-in through MSAL or Azure Identity is not covered.

The tests also check the authority request paths, continuation origins, action metadata, error timestamps and the SDK's minimum retry delay. Graph checks token lifetimes and dates its errors with the instance's [service time](../../management.md#service-time), the clock the fault rules also use. The fixture stops that clock at a fixed instant before it signs tokens, with the same requests as `azure-double time stop` and `time set`.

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
| The signed-in user's `/me` memberships for a member and a non-member, and their application-only refusal | `test_read_own_group_memberships` |
| User, group and membership continuation | `test_follow_collection_continuations` |
| Delegated profile over HTTPS with both audiences and discovery/key fetches | `test_read_own_profile_over_trusted_https` |
| v1.0 delegated profile with all 3 audiences, with and without `appid` | `test_v1_delegated_profile` |
| v1.0 application-only user read with all 3 audiences, with and without `appid` | `test_v1_application_user_read` |
| v1.0 token with a v2.0 issuer rejected | `test_v1_wrong_issuer_rejected` |
| Missing, malformed, tampered, wrong-issuer, wrong-audience, expired and future tokens | `test_reject_invalid_authentication` |
| Missing user, its documented error and deserialized error details | `test_read_missing_user_error` |
| `memberOf` on a missing user and its documented error | `test_read_missing_membership_target` |
| Default user properties without `$select` in list, get and `/me` | `test_read_default_user_properties` |
| `$select=aboutMe` refused with 501 on List users and returned on Get user | `test_reject_single_user_properties_on_user_list` |
| Application-only profile rejection | `test_reject_app_only_own_profile` |
| Application-only profile rejection's exact status, code and message | `test_app_only_own_profile_exact_error` |
| Injected 429 envelope and recovery | `test_injected_throttling_envelope` |
| SDK retries and recovery | `test_retry_throttling_and_recover` |
| SDK retry exhaustion and subsequent recovery | `test_exhaust_throttling_retries` |
| Shared tenant edits and membership removal | `test_reflect_shared_tenant_edits` |

Build the executable with `cargo build -j 6 --locked`. Set `AZURE_DOUBLE_BINARY` to that executable, then run `dotnet run --project tests/acceptance/graph/Graph.Acceptance.csproj`. The test program exits nonzero if any test fails. Pass a test name after `--` to run one case. Set `GRAPH_CONTROL_CLOSE=1` to direct SDK connections to a control listener that closes every connection; every named test must fail against that control.

The [acceptance suite](../../../tests/acceptance/graph/suite.toml) includes every locked case from its [specification pack](../../../tests/acceptance/graph/pack.json). Set `GRAPH_SEED` to a 16-digit hexadecimal value to reproduce fixture identifiers and test order. Set `GRAPH_RESULTS` and `GRAPH_GENERATED` to output file paths to retain scenario results and generated values. An independent HTTP client checks resource creation, updates, deletion, tenant and principal isolation, and unchanged tenant state after rejected authentication or conditional imports.

To run the suite against a packaged product, build its images from the repository root with Podman. Write the fixture with `dotnet run --project tests/acceptance/graph/Graph.Acceptance.csproj -- --certificates fixture`. It holds the issuer's root, and a `localhost` certificate and key that it signs, valid for ten years so that a pinned client image keeps working. Put the executable under test at `azure-double`, and create the product's installation state with `XDG_STATE_HOME=product-state ./azure-double certificate export > fixture/product-root.pem`. Build `tests/acceptance/graph/Client.Containerfile` and set its image ID in `suite.toml`. Build `tests/acceptance/graph/Product.Containerfile` for each executable under test: it starts from the same installation state, so the pinned client image keeps trusting it. The client trusts the issuer only through `root.pem` and Graph only through `product-root.pem`, and keeps certificate validation on.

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
