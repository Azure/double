# Microsoft Entra ID authority

Use the local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) authority for authorization-code sign-in, application tokens, refresh, discovery, and sign-out. This emulator is for development and testing only. Never enter real credentials.

## Configure the authority

1. Start `azure-double start --authority-origin https://localhost:18443 --output json`. Read `endpoints.authority` and `endpoints.portal` from its output.
2. Export the installation root with `azure-double certificate export`. Configure certificate acceptance for the client process as described in [Manage the installation root](cli.md#manage-the-installation-root). Keep certificate, token signature, issuer, audience, lifetime, state, and nonce validation enabled.
3. [Import a tenant](management.md#tenants) with Graph-shaped organization, user, application, service principal, assignment, and delegated-grant objects. Use synthetic IDs and generate test passwords and secrets inside the harness.
4. Register the callback under `web.redirectUris` for a confidential client or `publicClient.redirectUris` for a public client. Import delegated consent for the client and API service principal object IDs. For application access, import the resource's `appRoles` and corresponding `appRoleAssignments`.

For [Microsoft.Identity.Web](https://learn.microsoft.com/en-us/entra/msal/dotnet/microsoft-identity-web/) applications, keep `Instance = https://login.microsoftonline.com/` and the imported `TenantId` when Azure Double serves the public host name. That configuration needs no endpoint change. For a loopback origin, change `Instance`. Changing only `Authority` has no effect while `Instance` or `TenantId` is set; the [4.15.0 authority configuration code](https://github.com/AzureAD/microsoft-identity-web/blob/4.15.0/src/Microsoft.Identity.Web.TokenAcquisition/MergedOptions.cs#L476-L507) logs a warning and ignores `Authority` in that combination.

The provider reads one immutable tenant snapshot per request through `DirectoryRead` and `TenantRead`. Directory updates affect subsequent requests without restarting the host. Tenant IDs, verified domains, and principal names use the shared store's case-insensitive lookups. A guest signs in with its explicitly imported resource-tenant principal name. Its `@azureDouble.homeTenantId` annotation supplies the distinct home identity provider.

For certificate authentication, import only the public certificate in the application's `keyCredentials`. The documented [certificate assertion](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) uses PS256, `x5t#S256` over the registered DER certificate, numeric `nbf` and `exp`, a `jti`, client ID in `iss` and `sub`, and the token endpoint in `aud`. Keep the private key in the test client process. A matching thumbprint without a valid signature does not authenticate the client.

## Routes and state

The [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), [client-credentials flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow), and [OpenID Connect documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) define the protocol fields.

| Method and path | Behavior |
|---|---|
| `GET /{tenant}/v2.0/.well-known/openid-configuration` | Returns the tenant issuer and local endpoints, with code, query, form_post, S256, and RS256 support |
| `GET /{tenant}/discovery/v2.0/keys` | Returns the tenant's active RSA public key with `kid`, `n`, and `e` |
| `GET /{tenant}/oauth2/v2.0/authorize` | Checks the application, registered callback, and S256 request; displays sign-in controls unless a local session exists |
| `POST /{tenant}/oauth2/v2.0/authorize` | Authenticates the imported member or guest, checks delegated consent, and returns a recorded code through query or form_post |
| `POST /{tenant}/oauth2/v2.0/token` | Authenticates confidential clients on every grant; serves authorization_code, refresh_token, and client_credentials |
| `GET /{tenant}/oauth2/v2.0/logout` | Ends the local session and returns to a registered callback with the original state, without requiring client_id |
| `GET /common/discovery/instance` | Returns the configured authority's discovery endpoint and host aliases for api-version 1.1 |

Authorization codes bind to tenant, client, callback, user, scopes, nonce, and S256 challenge. A code expires after 60 seconds and redeems once. The [authorization-code documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#successful-response) states: "Authorization codes are short lived. Typically, they expire after about 1 minute." Refresh records bind to tenant, client, user, and scopes. A refresh response supplies a new refresh token without revoking the previous one. Unknown, expired, cross-tenant, and incorrectly bound grants return errors without tokens.

The browser form exposes stable selectors `#username`, `#password`, and `#submit`. Its action preserves the authorization query. A form_post response has hidden `code` and `state` fields, an automatic submit script, and a `#continue` button. State values survive percent decoding, including literal plus signs and spaces.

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

Tokens are compact RS256 JWS values. Each `kid` selects the private key behind the tenant's published public key. An initial delegated response includes an ID token only for `openid` and a refresh token only for `offline_access`. The refresh path issues no ID token. The [ID token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) defines the identity fields.

Application tokens select a resource from its requested `/.default` scope. Roles come from that resource's direct and transitive-group assignments. A resource allowing ACL-based access can receive a role-less token. A resource application requesting the optional `idtyp` access-token claim receives `idtyp=app`. Application responses have no refresh token. Graph, Azure Monitor, and other resource operations remain separate services. This authority issues their tokens.

Signing keys, codes, refresh records, and browser sessions stay in provider memory, isolated by tenant. Restarting discards them. The service clock controls credential dates, grant expiry, token times, and error timestamps. `Entra::with_clock` accepts an explicit clock for embedded hosts; the executable follows host time.

Token errors contain `error`, `error_description`, `error_codes`, `timestamp`, `trace_id`, and `correlation_id`. An incorrect client secret returns HTTP 401 with `invalid_client` and code `7000215`. An invalid client-credentials scope returns HTTP 400 with `invalid_scope` and code `70011`. Register valid synthetic credentials and request one imported resource's `/.default` scope before retrying.

## Run the behavior tests

The released-client suite is under `tests/acceptance/entra/`. It uses Microsoft.IdentityModel 8.23.0, standalone MSAL.NET 4.90.0, Microsoft.Identity.Web 4.16.1 with MSAL.NET 4.90.1, ASP.NET Core OpenIdConnect 10.0.0, and Azure.Identity 1.17.2 or 1.21.0. It fetches served metadata and keys to validate issued tokens. Browser tests use the documented form selectors.

Build the executable with `cargo build -j 6 --locked -p azure-double`. Build the standalone suite with `dotnet build tests/acceptance/entra/Entra.Acceptance.csproj --artifacts-path target/factory-evaluation/acceptance-dotnet`. Build the web variant with `-p:MsalVersion=4.90.1` and a separate artifacts directory. Select Azure.Identity 1.21.0 with `-p:AzureIdentityVersion=1.21.0`.

The `standalone.lock.json` and `web.lock.json` files pin the dependencies and package content hashes for the default Azure.Identity 1.17.2 variants. Restore with `dotnet restore tests/acceptance/entra/Entra.Acceptance.csproj --locked-mode -p:NuGetLockFilePath=standalone.lock.json`, then build with `--no-restore`. For the web variant, restore with `-p:MsalVersion=4.90.1 -p:NuGetLockFilePath=web.lock.json` in a separate artifacts directory and pass `-p:MsalVersion=4.90.1 --no-restore` to the build. A lockfile mismatch fails the restore instead of selecting another package version.

Run `tests/acceptance/entra/run.sh` inside a fresh Linux browser container with egress blocked and `login.microsoftonline.com` routed to loopback. Set `PRODUCT` to the built Linux executable and `SUITE` to the compiled acceptance DLL. The container needs .NET 10, OpenSSL, curl, NSS `certutil`, and the installed Playwright Chromium browser and Node runtime at the paths used by the script. It generates isolated certificate and product state, configures only that process and browser profile, and removes that state on exit. With no arguments it runs every test in the selected variant; pass exact `test_` method names to select tests. The code-expiry test waits 61 seconds without changing host time. The Rust regression test uses a stopped service clock to verify redemption at 59 seconds and refusal without tokens at 61 seconds.

Set `ACCEPTANCE_SCENARIOS` to comma-separated locked scenario IDs to run every named test for those scenarios instead of selecting individual methods. Use the web variant for `member-web-sign-in` and `web-sign-out-callback`. Unknown scenarios, open cases, unavailable methods, and mixing scenario IDs with method arguments fail with exit code 2 before contacting the product.

Set `ACCEPTANCE_RESULTS` to a writable file path to write `{"cases":[{"id":"...","outcome":"passed","detail":"...","tests":["tests/acceptance/entra/Program.cs::test_tenant_discovery_and_signing_keys"]}]}`. The runner replaces that file at startup and updates it after each method. A case passes only after every named method completes successfully. A failed method produces `failed`; a missing method produces `error`. Both return exit code 1. Exit code 0 means every selected case passed. The runner omits tokens and SDK exception messages from results.

Run `run.sh test_acceptance_result_reporting` to check the results adapter against the built authority. This test checks successful client calls, failed product connections, incomplete scenario execution, invalid selection, and replacement of stale results.

The matching-host configuration uses `https://login.microsoftonline.com` on port 443. Also run `test_instance_discovery_pinned_port_routing` with `AUTHORITY_ORIGIN=https://localhost:18443` for MSAL.NET 4.90.0 and `AUTHORITY_ORIGIN=https://localhost` for 4.90.1. The [pinned MSAL source](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs) defines instance discovery's request and response-dependent routing. Keep instance discovery enabled.

The suite uses the existing [fault rules](management.md#fault-rules) for bounded metadata and token failures. It does not replace authority responses in a client transport. Run `cargo test -j 6 --locked -p azure-double --test entra` for the HTTP regression tests.

The packaged suite in `tests/acceptance/entra/suite.toml` selects the 19 locked cases from `pack.json` and records the 6 open cases as exclusions. The standalone and web clients write `/results.json` directly and use the acceptance check's default 600-second client timeout. The readiness budget is 60 seconds. Each suite process launches 1 Chromium browser and creates fresh browser contexts for its flows, so cookies and sessions never cross tests. It closes the browser when the suite ends. Each required case is reported once, with the exact released-client test names. The client image contains both pinned MSAL.NET variants. The launchers configure certificates and host routing inside disposable containers only.

The `Containerfile.client` build context contains published `standalone/` and `web/` outputs, `client.sh`, and synthetic `certs/` files. Restore each variant from its lockfile before publishing. The `Containerfile.product` context contains the Linux `product` executable, `product.sh`, and the same synthetic certificates. The product image sets executable permissions on the binary even when its build context comes from Windows. Keep private test keys out of the repository. The suite uses local images pinned by digest and runs without package downloads.

## Known compatibility gaps

These inputs remain unsupported and are not established by the locked suite's passing cases.

| Record | Unsupported input |
|---|---|
| DEFECTS #8 | Native MSAL.NET 4.90.0 certificate assertions with string `nbf` and `exp` values |
| DEFECTS #9 | OpenID Connect-only scopes and bare scopes at `/authorize` |
| DEFECTS #10 | Certificate assertions using RS256 with `x5t` |
| DEFECTS #13 | Certificate assertion `aud` values naming `localhost` |

The [pinned MSAL assertion source](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/JsonWebToken.cs), [OpenID Connect scopes](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc), and [certificate assertion documentation](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) describe the formats involved. The documented numeric-timestamp PS256 case does not establish support for the other certificate formats.

## Not implemented

These scenarios retain open validation. Their expected results are not replaced with guessed behavior.

| Scenario | Open validation and source |
|---|---|
| `common-and-organizations-issuer-validation` | `local-issuer-template-acceptance`: local issuer-template matching remains undetermined in the [pinned AadIssuerValidator source](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/8b16f418b3d587416d293e9ba34c5d310781cdb3/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs). |
| `native-client-certificate-compatibility` | `certificate-wire-compatibility`: Microsoft's numeric-timestamp PS256 documentation and [MSAL's native assertion representation](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/JsonWebToken.cs) do not establish acceptance of the union. |
| `refresh-id-token-format` | `refresh-id-token-signing`: the scenario records conflicting [refresh-response](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#refresh-the-access-token) and ID-token documentation, with no matching reference recording. |
| `unknown-signing-key-refresh` | `unknown-kid-recovery`: recoverability and the rollover control remain open in the [pinned validator analysis](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/8b16f418b3d587416d293e9ba34c5d310781cdb3/src/Microsoft.IdentityModel.JsonWebTokens/JsonWebTokenHandler.ValidateToken.cs). |
| `client-info-home-account-identifiers` | `client-info-service-issuance`: the [released parser](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/ClientInfo.cs) establishes parsing. Service issuance and identifier selection remain undetermined. |
| `guest-home-sign-in-name` | `guest-home-name-resolution`: the scenario's open validation identifies the home-name mapping as an inference. The [authorization request builder](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/Requests/Interactive/AuthCodeRequestComponent.cs) supplies no directory mapping. |

The shared directory has no `signInSessionsValidFromDateTime`, federated-credential, `wids`, or directory-role source. Refresh revocation through that timestamp and federated client assertions are unsupported. Logout ends a browser session; it does not revoke refresh tokens. Nonempty `claims` requests return an explicit unsupported-operation error.

See [Manage Azure Double](management.md) to change or remove imported test state.
