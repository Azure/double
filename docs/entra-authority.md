# Microsoft Entra ID authority

Use the local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) authority to test registered callbacks, S256 code bindings, and conditional token fields over HTTP. This is an emulator for development and testing only. Never enter real credentials. The host serves HTTP; the released-client scenarios that require HTTPS remain unimplemented.

## Load the directory

1. Start `azure-double start --output json`. Read the authority and portal addresses from `endpoints.authority` and `endpoints.portal`.
2. [Import a tenant](management.md#tenants) through the existing tenant management commands or API. Supply Graph-shaped organization, member user, application, service principal, and delegated grant objects with synthetic IDs. Set `passwordProfile.password` on the test user and `passwordCredentials[].secretText` on the confidential application. Generate both test credentials inside your harness.
3. Register the local callback in the application's `web.redirectUris`, `spa.redirectUris`, or `publicClient.redirectUris`. Import an `oauth2PermissionGrant` whose `clientId` and `resourceId` are the client and API service principal object IDs. Its `scope` contains the API's delegated permission names.

The authority takes one immutable snapshot of the shared tenant store per request. A later request reads directory changes without restarting the host. It resolves tenant IDs and verified domains through that store. Sign-in supports imported, enabled member accounts; the provider does not implement a consent screen.

## Routes and state

The routes implement the subset of Microsoft's [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) exercised by the HTTP tests. The [OpenID Connect documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) describes discovery and sign-out. The [ID token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) defines the identity fields.

| Method and path | Behavior |
|---|---|
| `GET /{tenant}/v2.0/.well-known/openid-configuration` | Advertises the tenant issuer and local authorization, token, key, and sign-out endpoints |
| `GET /{tenant}/discovery/v2.0/keys` | Returns the tenant's active RSA public key, with `kid`, `n`, and `e` |
| `GET /{tenant}/oauth2/v2.0/authorize` | Checks the client, registered callback, code response type, and S256 challenge, then displays the sign-in form unless a local session exists |
| `POST /{tenant}/oauth2/v2.0/authorize` | Authenticates the imported member account, checks imported delegated consent, records a code, and returns it through `query` or `form_post` |
| `POST /{tenant}/oauth2/v2.0/token` | Authenticates the confidential client against its imported credentials and their dates, then redeems a recorded code or refresh token |
| `GET /{tenant}/oauth2/v2.0/logout` | Uses the local session to check the registered callback, clears that session, and returns the request's encoded `state` without requiring `client_id` |

Authorization codes are opaque server-side records bound to tenant, client, callback, user, scopes, nonce, and S256 challenge. A code expires after 600 seconds and redeems once. Refresh records bind to the same tenant, client, user, and scopes; redemption replaces them. Unknown, reused, expired, cross-tenant, and incorrectly bound grants return errors without tokens. Unsupported grant types return an explicit unsupported-operation error.

The browser form uses the stable emulator selectors `#username`, `#password`, and `#submit`. Submit `username` and `password` as form fields to the form's action. The action preserves the authorization query. A `form_post` authorization response contains a callback form with hidden `code` and optional `state` fields, an automatic submit script, and a `#continue` button.

Access tokens and initial ID tokens are RS256 compact JWS values. Each token's `kid` selects the tenant key published by discovery. Keys are generated in memory per tenant; restarting the provider discards keys and protocol state. An initial response includes `id_token` only for `openid` and a refresh token only for `offline_access`. The refresh path issues no ID token. The disputed refresh ID-token case below remains unimplemented.

The service clock controls credential dates, code and refresh validity, token lifetime fields, and error timestamps. Rust harnesses can supply a stopped `azure_double_ambient::Clock` through `Entra::with_clock`. A new provider follows the host clock by default.

Token errors contain `error`, `error_description`, `error_codes`, `timestamp`, `trace_id`, and `correlation_id`. An invalid client credential returns HTTP 401 and `error_codes` containing `7000215`. Register valid synthetic credentials and check their validity dates before retrying.

## Check the HTTP subset

Run `cargo test -j 6 -p azure-double --test entra`. The tests start the real executable on allocated loopback ports and import isolated tenants through the management API. They check mismatched PKCE rejection, registered callbacks, token-field omission, code single use, tenant isolation, confidential-client authentication, refresh binding, and sign-out state. Every access or ID token examined by these tests has its signature verified with a key fetched from the served `jwks_uri`; the tests also check issuer, audience, lifetime, tenant, user, and the initial ID token's nonce.

These HTTP checks do not establish released-client compatibility. Keep signature, issuer, audience, nonce, lifetime, and certificate checks enabled in applications. Do not disable HTTPS enforcement to use a released client with this HTTP-only host.

## Not implemented

The table records the required scenarios whose locked actions or reference inputs are unavailable. An open expectation remains open; it is not replaced with a guessed response.

| Scenario | Missing input or contract and recorded gap |
|---|---|
| `discover-configuration` | the host has no HTTPS listener on the target base; target-base listener gap |
| `validate-issued-id-token-with-discovered-keys` | the host has no HTTPS listener on the target base; target-base listener gap |
| `web-authorization-code-sign-in` | the host has no HTTPS listener on the target base; target-base listener gap |
| `msal-authorization-code-redemption` | the host has no HTTPS listener on the target base; target-base listener gap |
| `refresh-delegated-access` | the host has no HTTPS listener on the target base; target-base listener gap |
| `client-secret-app-only-token` | the host has no HTTPS listener on the target base; target-base listener gap. The provider does not implement client credentials |
| `reject-incorrect-client-secret` | the host has no HTTPS listener on the target base; target-base listener gap |
| `browser-end-session` | the host has no HTTPS listener on the target base; target-base listener gap |
| `retry-transient-token-failure` | the host has no HTTPS listener on the target base, and the base's fault rules answer Graph only; target-base listener gap and operator audit A8 |
| `retry-transient-metadata-failure` | the host has no HTTPS listener on the target base, and the base's fault rules answer Graph only; target-base listener gap and operator audit A8 |
| `resource-claims-challenge-retry` | the host has no HTTPS listener on the target base; target-base listener gap |
| `certificate-client-assertion-acceptance` | The assertion encoding contract is open; investigation `certificate-assertion-encoding-acceptance` |
| `federated-assertion-trust-validation` | The shared store supplies no federated credentials or issuer verification keys, and the contract is open; investigation `federation-trust-input-contract` |
| `offline-instance-discovery` | The documented offline routing contract is open; investigation `documented-offline-instance-routing` |
| `guest-home-and-resource-identity` | The guest identity fixture contract is open; investigation `guest-home-account-fixture` |
| `resource-audience-and-token-version` | The resource-specific token contract is open; investigation `resource-specific-token-contract` |
| `refresh-response-id-token-signature` | The refresh ID-token signing contract is disputed; investigation `refresh-id-token-signing-contract` |
| `conditional-access-device-rejection` | The policy input and error mapping contract is open; investigation `conditional-access-error-mapping` |
| `signing-key-rollover-client-refresh` | The selected validator's key-refresh contract is open; investigation `selected-validator-key-refresh` |
| `documented-browser-sign-in-controls` | Browser acceptance remains open pending the selector-contract investigation `emulator-browser-selector-contract`; the emulator selectors are documented above |

The shared store has no sign-in-session revocation timestamp or directory-role source. Revocation through `signInSessionsValidFromDateTime`, `wids`, directory roles, and federated credentials are unsupported. Authorization and token requests with a nonempty `claims` parameter return an explicit unsupported-operation error.

See [Manage Azure Double](management.md) to change or remove the imported test state.
