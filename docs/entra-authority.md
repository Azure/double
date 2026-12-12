# Microsoft Entra ID authority

Use the local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) authority for authorization-code sign-in, application tokens, refresh, discovery, and sign-out. This emulator is for development and testing only. Never enter real credentials.

## Configure the authority

1. Start `azure-double start --authority-origin https://localhost:18443 --output json`. Read `endpoints.authority` and `endpoints.portal` from its output.
2. Export the installation root with `azure-double certificate export`. Configure certificate acceptance for the client process as described in [Manage the installation root](cli.md#manage-the-installation-root). Keep certificate, token signature, issuer, audience, lifetime, state, and nonce validation enabled.
3. [Import a tenant](management.md#tenants) with Graph-shaped organization, user, application, service principal, assignment, and delegated-grant objects. Use synthetic IDs and generate test passwords and secrets inside the harness.
4. Register the callback under `web.redirectUris` for a confidential client or `publicClient.redirectUris` for a public client. Import delegated consent for the client and API service principal object IDs. For application access, import the resource's `appRoles` and corresponding `appRoleAssignments`.

The provider reads one immutable tenant snapshot per request through `DirectoryRead` and `TenantRead`. Directory updates affect subsequent requests without restarting the host. Tenant IDs, verified domains, and principal names use the shared store's case-insensitive lookups.

A guest is a `userType` `Guest` user whose `@azureDouble.homeTenantId` annotation names its home tenant. The [user properties page](https://learn.microsoft.com/en-us/entra/external-id/user-properties) says a B2B collaboration user signs in with credentials its home organization manages. A guest imported with a password signs in at the inviting tenant with its resource-tenant principal name. A guest imported without one signs in with its home sign-in name. The authority finds the imported tenant that verifies the name's domain and authenticates the account there. It then signs in as the enabled guest object in the requested tenant whose `mail` is that name and whose home tenant is that one. The user properties page doesn't say which property links a guest object to its home account, so that link is this authority's assumption. Tokens carry the inviting tenant's `tid`, the guest object's `oid`, and an `idp` naming the home tenant's v2.0 issuer. The `client_info` names the home account. That follows from [MSAL's multi-tenant account model](https://github.com/AzureAD/microsoft-authentication-library-for-js/blob/dev/lib/msal-common/docs/multi-tenant-accounts.md), where a guest tenant profile shares the home account's identifier, and is inferred. A home account that authenticates where the requested tenant holds no such guest gets HTTP 400 `access_denied` with code `50020`. Its description follows the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes): the account "does not exist in tenant" and "needs to be added as an external user in the tenant first." The reference doesn't show how Microsoft Entra ID delivers that error from the authorize endpoint. A wrong home password returns `access_denied` without a code.

A tenant can serve a multitenant application that another tenant registers. The [multitenant guide](https://learn.microsoft.com/en-us/entra/identity-platform/howto-convert-app-to-be-multi-tenant) keeps the application object and its credentials in the registering tenant, and consent creates a service principal in each other tenant. Import the application, with its `signInAudience`, redirect URIs and credentials, in the registering tenant. Import a service principal with the same `appId`, its delegated grants, and its app role assignments in each consenting tenant. A request at a consenting tenant takes the callback and the client credential from the application object, and consent, roles, and every token claim from that tenant. This applies only when exactly one imported tenant registers the `appId` with `signInAudience` `AzureADMultipleOrgs` or `AzureADandPersonalMicrosoftAccount`. A single-tenant application (`AzureADMyOrg`, the [Graph default](https://learn.microsoft.com/en-us/graph/api/resources/application?view=graph-rest-1.0#properties)) is unknown to every other tenant, even one that holds its service principal.

A multitenant application can sign users in at `organizations` or `common`. The multitenant guide says neither is a tenant or an issuer: the platform signs the user in, discovers the user's tenant, and issues tokens whose issuer is that tenant's. [Home realm discovery](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/home-realm-discovery-policy) finds the tenant from the sign-in name. The authority takes the domain after the `@`, finds the imported tenant that verifies it, and authenticates the user there. The code, the `client_info`, and every token name that home tenant. MSAL.NET redeems the code at the alias it signed in at. Client authentication uses the registering tenant's application object, so a client assertion's `aud` names the alias token endpoint the client called. The home tenant must hold the application's service principal and the user's delegated grant. A guest's home sign-in name names its home tenant, so at an alias the account signs in there as a member. A wrong password or a domain no tenant verifies returns `access_denied` without a code.

An application whose `signInAudience` is `AzureADMyOrg` gets HTTP 400 at either alias, with code `50194`, which the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) gives as "isn't configured as a multitenant application". Its tenant-specific endpoint still serves it. An application token names no user to discover a tenant from, so client credentials at an alias return HTTP 400 with code `50059`, whose description is "Tenant-identifying information wasn't found in either the request or implied by any provided credentials." The reference doesn't say which code Microsoft Entra ID returns in that case. Request application tokens at the tenant whose service principal holds the roles.

For certificate authentication, import only the public certificate in the application's `keyCredentials`. The [certificate assertion](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) page documents PS256 with `x5t#S256` over the registered DER certificate, numeric `nbf` and `exp`, a `jti`, the client ID in `iss` and `sub`, and the token endpoint in `aud`. The authority also accepts the forms that released MSAL.NET 4.90 versions send: `nbf` and `exp` as strings of digits, and RS256 with the SHA-1 `x5t`, which MSAL.NET signs for a generic OpenID Connect authority or when the key can't sign with PSS. That page doesn't say whether Microsoft Entra ID accepts RS256. Every thumbprint header in the assertion must name the same registered certificate. The `aud` may name the listener's bound origin or the host name the client called on the same port. Keep the private key in the test client process. A matching thumbprint without a valid signature does not authenticate the client.

## Routes and state

The [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), [client-credentials flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow), and [OpenID Connect documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) define the protocol fields.

| Method and path | Behavior |
|---|---|
| `GET /{tenant}/v2.0/.well-known/openid-configuration` | Returns the tenant issuer and local endpoints, with code, query, form_post, S256, and RS256 support |
| `GET /{tenant}/discovery/v2.0/keys` | Returns the tenant's active RSA public key with `kid`, `n`, and `e` |
| `GET /organizations/v2.0/.well-known/openid-configuration` | Returns tenant-independent metadata for `organizations` or `common`: issuer `{authority}/{tenantid}/v2.0` with the literal `{tenantid}` template, and endpoints under the same selector |
| `GET /organizations/discovery/v2.0/keys` | Returns every imported tenant's signing key for `organizations` or `common`. Each key's `issuer` names its own tenant's v2.0 issuer |
| `GET /{tenant}/oauth2/v2.0/authorize` | Checks the application, registered callback, and S256 request; displays sign-in controls unless a local session exists |
| `POST /{tenant}/oauth2/v2.0/authorize` | Authenticates the imported member or guest, checks delegated consent, and returns a recorded code through query or form_post |
| `POST /{tenant}/oauth2/v2.0/token` | Authenticates confidential clients on every grant; serves authorization_code, refresh_token, and client_credentials |
| `GET /{tenant}/oauth2/v2.0/logout` | Ends the local session and returns to a registered callback with the original state, without requiring client_id |
| `GET` and `POST /organizations/oauth2/v2.0/authorize` | For `organizations` or `common`: signs the member in at the home tenant that the sign-in name's domain names, and returns a code bound to that tenant. A local session from any tenant signs in without the form |
| `POST /organizations/oauth2/v2.0/token` | For `organizations` or `common`: authenticates the client against the tenant that registers it, then redeems a code or refresh token at the signed-in user's home tenant |
| `GET /organizations/oauth2/v2.0/logout` | For `organizations` or `common`: ends the local session in whichever tenant it signed in |
| `GET /common/discovery/instance` | Returns the configured authority's discovery endpoint and host aliases for api-version 1.1 |
| `GET /{tenant}/.well-known/openid-configuration` | Returns the tenant's v1.0 metadata: issuer `https://sts.windows.net/{tenant-id}/` and the same signing keys as v2.0 |
| `GET /{tenant}/discovery/keys` | Returns the same RSA public key as the v2.0 keys route |
| `GET` and `POST /{tenant}/oauth2/authorize`, `POST /{tenant}/oauth2/token` | Listed in the v1.0 metadata; return `unsupported_operation`. Clients use the v2.0 endpoints |

Authorization codes bind to tenant, client, callback, user, scopes, nonce, and S256 challenge. A code expires after 600 seconds and redeems once. Refresh records bind to tenant, client, user, and scopes. A refresh response supplies a new refresh token without revoking the previous one. Unknown, expired, cross-tenant, and incorrectly bound grants return errors without tokens.

The browser form exposes stable selectors `#username`, `#password`, and `#submit`. Its action preserves the authorization query. A form_post response has hidden `code` and `state` fields, plus `client_info` when requested, an automatic submit script, and a `#continue` button. State values survive percent decoding, including literal plus signs and spaces.

An authorization or token request that carries `client_info=1`, as MSAL.NET's do, receives `client_info`: base64url JSON whose `uid` is the signed-in user's object ID and whose `utid` is the ID of the tenant that holds the account. These are the home account identifiers MSAL.NET's [`ClientInfo`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/ClientInfo.cs) parses and its [`AccountId`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/AccountId.cs) describes. A query response appends it to the redirect, and a form_post response posts it beside the code, where [Microsoft.Identity.Web reads it](https://github.com/AzureAD/microsoft-identity-web/blob/9c5066ed6c05c352295afbcf45d9c45472f82d5a/src/Microsoft.Identity.Web.TokenAcquisition/AspNetCore/TokenAcquisition-AspnetCore.cs#L171) before it redeems the code. Code redemption and refresh responses include it too. A request without `client_info=1` receives none.

The following sequence shows confidential sign-in. The application performs its normal callback validation.

```mermaid
sequenceDiagram
    participant Browser
    participant Application
    participant Authority
    participant Directory
    Browser->>Application: Request protected page
    Application-->>Browser: Authorization redirect with state, nonce, S256
    Browser->>Authority: Request sign-in form
    Browser->>Authority: Submit synthetic user credentials
    Authority->>Directory: Read user, application, and consent
    Authority-->>Browser: Callback form with recorded code and state
    Browser->>Application: Submit callback form
    Application->>Authority: Redeem code with client authentication and verifier
    Authority->>Directory: Verify registered client credential
    alt Client credential and code bindings are valid
        Authority-->>Application: Signed tokens
        Application->>Authority: Fetch metadata and public signing keys
        Application-->>Browser: Authenticated application session
    else Credential or code binding is invalid
        Authority-->>Application: Token error without tokens
    end
```

Tokens are compact RS256 JWS values. Each `kid` selects the private key behind the tenant's published public key. An initial delegated response includes an ID token only for `openid` and a refresh token only for `offline_access`. The refresh path issues no ID token. The [ID token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) defines the identity fields. When the code's scopes include `profile`, the ID token adds `name` from the user's imported `displayName` and `preferred_username` from its `userPrincipalName`. A guest's `preferred_username` is its resource-tenant principal name. The claims reference doesn't say which name a guest's token carries. A claim whose property isn't imported is omitted. Without `profile`, the ID token has neither claim. MSAL.NET takes the account username from `preferred_username`. Microsoft.Identity.Web names the signed-in user from it.

Application tokens select a resource from its requested `/.default` scope. Roles come from that resource's direct and transitive-group assignments. A resource allowing ACL-based access can receive a role-less token. A resource application requesting the optional `idtyp` access-token claim receives `idtyp=app`. Application responses have no refresh token. Graph, Azure Monitor, and other resource operations remain separate services. This authority issues their tokens.

The resource, not the endpoint the client calls, selects the [access token format](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#token-formats). A resource application whose `api.requestedAccessTokenVersion` is `2` receives v2.0 tokens: issuer `{authority}/{tenant-id}/v2.0`, `aud` set to the resource's application ID, and `azp` for the client. A null value, `1`, or a resource with no imported application object receives v1.0 tokens: issuer `https://sts.windows.net/{tenant-id}/`, `aud` set to the requested resource identifier, and `appid` for the client. ID tokens are always v2.0. Validate a v1.0 token against the v1.0 metadata issuer.

Signing keys, codes, refresh records, and browser sessions stay in provider memory, isolated by tenant. Restarting discards them. The service clock controls credential dates, grant expiry, token times, and error timestamps. `Entra::with_clock` accepts an explicit clock for embedded hosts; the executable follows host time.

Token errors contain `error`, `error_description`, `error_codes`, `timestamp`, `trace_id`, and `correlation_id`. An incorrect client secret returns HTTP 401 with `invalid_client` and code `7000215`. A confidential client that sends neither `client_assertion` nor `client_secret` returns HTTP 401 with `invalid_client` and code `7000218`, which the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) describes as "The request body must contain the following parameter: 'client_assertion' or 'client_secret'." An invalid client-credentials scope returns HTTP 400 with `invalid_scope` and code `70011`. Register valid synthetic credentials and request one imported resource's `/.default` scope before retrying.

## Run the behavior tests

The released-client suite is under `tests/acceptance/entra/`. It uses Microsoft.IdentityModel 8.23.0, standalone MSAL.NET 4.90.0, Microsoft.Identity.Web 4.16.1 with MSAL.NET 4.90.1, ASP.NET Core OpenIdConnect 10.0.0, and Azure.Identity 1.17.2 or 1.21.0. It fetches served metadata and keys to validate issued tokens. Browser tests use the documented form selectors.

Build the executable with `cargo build -j 6 --locked -p azure-double`. Build the standalone suite with `dotnet build tests/acceptance/entra/Entra.Acceptance.csproj --artifacts-path target/factory-evaluation/acceptance-dotnet`. Build the web variant with `-p:MsalVersion=4.90.1` and a separate artifacts directory. Select Azure.Identity 1.21.0 with `-p:AzureIdentityVersion=1.21.0`.

The `standalone.lock.json` and `web.lock.json` files pin the dependencies and package content hashes for the default Azure.Identity 1.17.2 variants. Restore with `dotnet restore tests/acceptance/entra/Entra.Acceptance.csproj --locked-mode -p:NuGetLockFilePath=standalone.lock.json`, then build with `--no-restore`. For the web variant, restore with `-p:MsalVersion=4.90.1 -p:NuGetLockFilePath=web.lock.json` in a separate artifacts directory and pass `-p:MsalVersion=4.90.1 --no-restore` to the build. A lockfile mismatch fails the restore instead of selecting another package version.

Run `tests/acceptance/entra/run.sh` inside a fresh Linux browser container with egress blocked and `login.microsoftonline.com` routed to loopback. Set `PRODUCT` to the built Linux executable and `SUITE` to the compiled acceptance DLL. The container needs .NET 10, OpenSSL, curl, NSS `certutil`, and the installed Playwright Chromium browser and Node runtime at the paths used by the script. It generates isolated certificate and product state, configures only that process and browser profile, and removes that state on exit. With no arguments it runs every test in the selected variant; pass exact `test_` method names to select tests. The code-expiry test waits 601 seconds without changing host time.

Set `ACCEPTANCE_SCENARIOS` to comma-separated locked scenario IDs to run every named test for those scenarios instead of selecting individual methods. Use the web variant for `member-web-sign-in` and `web-sign-out-callback`. Unknown scenarios, open cases, unavailable methods, and mixing scenario IDs with method arguments fail with exit code 2 before contacting the product.

Set `ACCEPTANCE_RESULTS` to a writable file path to write `{"cases":[{"id":"...","outcome":"passed","detail":"...","tests":["tests/acceptance/entra/Program.cs::test_tenant_discovery_and_signing_keys"]}]}`. The runner replaces that file at startup and updates it after each method. A case passes only after every named method completes successfully. A failed method produces `failed`; a missing method produces `error`. Both return exit code 1. Exit code 0 means every selected case passed. The runner omits tokens and SDK exception messages from results.

Run `run.sh test_acceptance_result_reporting` to check the results adapter against the built authority. This test checks successful client calls, failed product connections, incomplete scenario execution, invalid selection, and replacement of stale results.

The matching-host configuration uses `https://login.microsoftonline.com` on port 443. Also run `test_instance_discovery_pinned_port_routing` with `AUTHORITY_ORIGIN=https://localhost:18443` for MSAL.NET 4.90.0 and `AUTHORITY_ORIGIN=https://localhost` for 4.90.1. The [pinned MSAL source](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) defines instance discovery's request and response-dependent routing. Keep instance discovery enabled.

The suite uses the existing [fault rules](management.md#fault-rules) for bounded metadata and token failures. It does not replace authority responses in a client transport. Run `cargo test -j 6 --locked -p azure-double --test entra` for the HTTP regression tests.

## Not implemented

These scenarios retain open validation. Their expected results are not replaced with guessed behavior.

| Scenario | Open validation and source |
|---|---|
| `common-and-organizations-issuer-validation` | `local-issuer-template-acceptance`: the tenant-independent metadata and keys validate each tenant's tokens through `AadIssuerValidator` and `EnableAadSigningKeyIssuerValidation`, as [Validate the issuer](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#validate-the-issuer) describes. Member sign-in and code redemption under `common` and `organizations` pass the HTTP regression tests. The scenario's member sign-in through the released clients hasn't run in the acceptance suite, so it remains open. |
| `native-client-certificate-compatibility` | `certificate-wire-compatibility`: released MSAL.NET 4.90.0 and 4.90.1 assertions, in the PS256 `x5t#S256` and RS256 `x5t` forms with string `nbf` and `exp` and with or without `x5c`, authenticate client credentials and Microsoft.Identity.Web code redemption. Certificate authentication on refresh, and whether Microsoft Entra ID accepts RS256, remain open. [MSAL's native assertion representation](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/JsonWebToken.cs) defines the forms. |
| `refresh-id-token-format` | `refresh-id-token-signing`: the scenario records conflicting [refresh-response](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#refresh-the-access-token) and ID-token documentation, with no matching reference recording. |
| `unknown-signing-key-refresh` | `unknown-kid-recovery`: recoverability and the rollover control remain open in the [pinned validator analysis](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/8b16f418b3d587416d293e9ba34c5d310781cdb3/src/Microsoft.IdentityModel.JsonWebTokens/JsonWebTokenHandler.ValidateToken.cs). |

The shared directory has no `signInSessionsValidFromDateTime`, `wids`, or directory-role source, so refresh revocation through that timestamp is unsupported. The directory imports and checks an application's `federatedIdentityCredentials`, but the token endpoint doesn't accept a federated client assertion. Logout ends a browser session; it does not revoke refresh tokens. A `claims` parameter that only declares client capabilities, `{"access_token":{"xms_cc":{"values":[...]}}}`, is accepted on authorize and token requests, as the [claims challenge guide](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge#client-capabilities) describes. MSAL sends that object whenever an application sets client capabilities, and Azure.Identity sets `CP1` when a caller enables continuous access evaluation. The authority doesn't issue the `xms_cc` optional claim or continuous access evaluation tokens, so the tokens are the same as without the declaration. Any other `claims` request, including a claims challenge, returns an explicit unsupported-operation error. The shared directory holds no personal Microsoft accounts, so `consumers` returns an unsupported-operation error. The v1.0 tenant-independent metadata, keys, and endpoints are also unsupported.

See [Manage Azure Double](management.md) to change or remove imported test state.
