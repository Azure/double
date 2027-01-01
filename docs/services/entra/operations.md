# Operations

[Microsoft Entra ID authority](README.md) / Operations

What each request to the authority does, what it answers, and the requests it refuses. The [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), [client-credentials flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow), and [OpenID Connect documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) define the protocol fields. [Coverage](coverage.md) lists every route and grant type.

## Discovery

| Document | Answer |
|---|---|
| v2.0 metadata for a tenant, `organizations`, or `common` | `token_endpoint_auth_methods_supported` lists:<br>`client_secret_post`<br>`private_key_jwt` |
| v1.0 metadata of a tenant | Issuer `https://sts.windows.net/{tenant-id}/`<br>Under Azure Double's own cloud, `https://sts.<suffix>/{tenant-id}/`<br>The same signing keys as v2.0 |
| Keys | The tenant's RSA public key<br>`organizations` lists every imported tenant's key with its issuer. |
| Instance discovery | Api-version 1.0 or 1.1, for this authority or `login.microsoftonline.com`<br>Answers for this authority's host with or without its port. |

Every address in the metadata documents and in an instance discovery answer starts with the authority's origin from the startup output, with its port, such as `https://localhost:7402/`. The v1.0 issuer is the one exception.

The `token_endpoint_auth_methods_supported` field lists only authentication methods. Use `private_key_jwt` with an assertion signed by a certificate registered for the client. For the `client_credentials` grant, use a tenant-specific endpoint.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Authorization code | Lifetime | 60 seconds | Redeems once |
| Access token | Lifetime | 1 hour | |
| Refresh token | Lifetime | 24 hours | |
| Browser session | Lifetime | 1 hour | Ends earlier at sign-out |
| Signing key | Key | One 2,048-bit RSA key for each tenant | Lost when Azure Double restarts |

Signing keys, codes, refresh records, and browser sessions stay in provider memory, isolated by tenant. Restarting discards them. Each tenant gets its own key the first time a request signs a token or publishes the tenant's keys.

Credential dates, grant expiry, token times, and error timestamps follow the instance's [service time](../../management.md#service-time), the one clock Microsoft Graph and the other providers read. A test that sets or stops it with `azure-double time` expires a code or token without waiting, as [Reproduce token expiry without waiting](../../management.md#reproduce-token-expiry-without-waiting) describes. Microsoft Graph accepts the tokens the authority issues after the change.

### Refused requests

| Request | Answer |
|---|---|
| Instance discovery for another host | `invalid_instance`, AADSTS50049 |
| Any other malformed instance discovery request | `invalid_request`, AADSTS50050 |
| The v1.0 authorize and token endpoints | `unsupported_operation` |
| Tenant-independent v1.0 metadata and keys | Not served |

## Authorization

### Requests

| Part | Accepted |
|---|---|
| `response_type` | `code`, with an S256 code challenge |
| `response_mode` | `query` or `form_post` |
| `redirect_uri` | An exact match in one of:<br>`web.redirectUris`<br>`spa.redirectUris`<br>`publicClient.redirectUris` |
| `claims` | Client capabilities<br>ID token claims requested as `null`, `{}`, or `{"essential":false}` |
| `client_info=1` | Adds `client_info` to the callback and the token responses |

A code binds to the tenant, client, callback, user, scopes, nonce, and S256 challenge. It expires after 60 seconds and redeems once. The [authorization-code documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#successful-response) states: "Authorization codes are short lived. Typically, they expire after about 1 minute."

A browser session signs in again without a form until it expires or the user signs out. A `form_post` response has hidden `code` and `state` fields, plus `client_info` when requested, an automatic submit script, and a `#continue` button. State values survive percent decoding, including literal plus signs and spaces.

`client_info` is base64url JSON whose `uid` is the signed-in user's object ID and whose `utid` is the ID of the tenant that holds the account. These are the home account identifiers MSAL.NET's [`ClientInfo`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/ClientInfo.cs) parses and its [`AccountId`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/AccountId.cs) describes.

A query response appends `client_info` to the redirect. A form_post response posts it beside the code, where [Microsoft.Identity.Web reads it](https://github.com/AzureAD/microsoft-identity-web/blob/9c5066ed6c05c352295afbcf45d9c45472f82d5a/src/Microsoft.Identity.Web.TokenAcquisition/AspNetCore/TokenAcquisition-AspnetCore.cs#L171) before it redeems the code. Code redemption and refresh responses include it too. A request without `client_info=1` receives none.

### Authorization errors

Once the authority finds the application and an exact match for its `redirect_uri`, it returns a refused authorization request to that redirect URI, as [RFC 6749 section 4.1.2.1](https://www.rfc-editor.org/rfc/rfc6749#section-4.1.2.1) defines. Only the delivery follows that section: the `error` values, such as `unsupported_operation`, are Azure Double's existing codes.

The authorization code flow's [error response](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#error-response) says "Error responses may also be sent to the `redirect_uri` so the app can handle them appropriately", and lists `invalid_request` and `unsupported_response_type`. It doesn't say which refusals Microsoft Entra ID sends to the redirect URI, so returning a refused claims challenge or a missing grant there is inferred.

A query response redirects with `error`, `error_description`, and the request's `state` when it had one. A form_post response posts the same fields as hidden inputs, with the automatic submit script and `#continue` button of a code response, as the [form post response mode](https://openid.net/specs/oauth-v2-form-post-response-mode-1_0.html#FormPostResponseMode) defines.

MSAL for Python 1.40.0's `acquire_token_by_auth_code_flow` checks that `state` and returns that `error` and `error_description` to the application ([`obtain_token_by_auth_code_flow`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/oauth2cli/oauth2.py#L609-L638)).

The authority refuses these requests with `unsupported_operation` at the callback:

- A `response_type` other than `code`, a missing or non-S256 PKCE challenge, or a `claims` request outside the forms the authority accepts: "Use the code flow with S256 and query or form_post. The claims parameter may only declare client capabilities and request ID token claims as null, {} or {"essential":false}."
- A sign-in whose scopes no imported delegated grant covers: "The delegated grant is not imported. Import consent for this resource."

The authority checks the response mode before these refusals. A `response_mode` other than `query` or `form_post` receives HTTP 400 JSON with `unsupported_operation` and the first description above, on the authority's own origin. It has no error parameters at the callback, as [OpenID Connect Core section 3.1.2.6](https://openid.net/specs/openid-connect-core-1_0.html#AuthError) defines, since the response mode decides how they would return.

A request with an unsupported response mode that is also refused for its flow or its grant receives the same HTTP 400.

[OAuth 2.0 Multiple Response Types](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html) sections [2.1](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#ResponseModes), [3](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#id_token), and [5](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#Combinations) make the fragment the default response mode, for errors as well as successes, of a response type that contains `token` or `id_token`. [Section 7](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#Security) never encodes those responses in the query.

The authority doesn't implement the fragment, so such a refused response type in the default or the `query` response mode receives the same HTTP 400. With `response_mode=form_post`, it returns to the redirect URI. Another refused value, such as `none`, returns in the query, its default under RFC 6749 and [section 4](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#none).

A registered redirect URI is never a redirect target when it has a fragment, which [RFC 6749 section 3.1.2](https://www.rfc-editor.org/rfc/rfc6749#section-3.1.2) forbids. Nor is it one when its scheme is `javascript`, `data`, `vbscript`, or `file` in any letter case, which is Azure Double's own guard.

The authority refuses an authorization request, or a sign-out with such a `post_logout_redirect_uri`, on its own origin as it refuses an unregistered address. The description says the address has a fragment or one of those schemes, so it can't be a redirect target.

These answer on the authority's own origin and never redirect:

| Request | Answer |
|---|---|
| An unregistered application, or a missing or unregistered `redirect_uri` | HTTP 400 **Can't continue** page to a GET with `Sec-Fetch-Dest: document`<br>HTTP 400 JSON `invalid_request` to any other request |
| An unknown client | `invalid_request` in JSON |
| A registered `redirect_uri` with a fragment or an unsafe scheme | HTTP 400, naming the reason |
| An unsupported response mode | HTTP 400 JSON `unsupported_operation` |
| A refused response type whose default is the fragment, outside `form_post` | HTTP 400 JSON `unsupported_operation` |
| A refused password or guest sign-in | See [Guests and aliases](#guests-and-aliases) |

## Token endpoint

### Grants

| Grant | Answer |
|---|---|
| `authorization_code` | Access token<br>ID token only for `openid`<br>Refresh token only for `offline_access` |
| `refresh_token` | New access and refresh tokens, and no ID token<br>The previous refresh token isn't revoked. |
| `client_credentials` | Access token for one resource's `/.default` scope, and no refresh token |

Refresh records bind to the tenant, client, user, and scopes. Unknown, expired, cross-tenant, and incorrectly bound grants return errors without tokens.

The token endpoint checks the tenant again at each redemption. It refuses a grant with `invalid_grant` while the user's account is disabled or the client's consent doesn't cover the grant's scopes. It accepts the grant again once the account or the consent is back, if the grant hasn't expired.

### Tokens

Tokens are compact RS256 JWS values. Each `kid` selects the private key behind the tenant's published public key. The [ID token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) defines the identity fields.

When the code's scopes include `profile`, the ID token adds `name` from the user's imported `displayName` and `preferred_username` from its `userPrincipalName`. A claim whose property isn't imported is omitted. Without `profile`, the ID token has neither claim. MSAL.NET takes the account username from `preferred_username`, and Microsoft.Identity.Web names the signed-in user from it.

A guest's `preferred_username` is its resource-tenant principal name. The claims reference doesn't say which name a guest's token carries.

The scopes in a delegated request identify its resource, as the [scopes and permissions reference](https://learn.microsoft.com/en-us/entra/identity-platform/scopes-oidc) describes. A scope without a resource identifier, such as `User.Read`, is a Microsoft Graph permission. The [scopes reference at a pinned commit](https://github.com/MicrosoftDocs/entra-docs/blob/b38714994adddaa78114e6550c2adaa5c6c340df/docs/identity-platform/scopes-oidc.md?plain=1#L44) states that `scope=User.Read` is equivalent to `https://graph.microsoft.com/User.Read`.

Under the default, a bare scope names `https://graph.microsoft.com`. Under Azure Double's own cloud it names `https://graph.<suffix>`, an emulator choice that follows the cloud's Microsoft Graph resource ID, so the tenant's Microsoft Graph service principal lists that name in `servicePrincipalNames`.

The sign-in scopes `openid`, `profile`, `email`, and `offline_access` don't change the resource another scope identifies. A request for sign-in scopes alone asks Microsoft Graph for them, so the imported consent must list them. The `offline_access` scope requests a refresh token without granting an API permission. A request whose scopes identify two resources has no consent and is refused.

Application tokens select a resource from its requested `/.default` scope. Roles come from that resource's direct and transitive-group assignments. A resource allowing ACL-based access can receive a role-less token. A resource application requesting the optional `idtyp` access-token claim receives `idtyp=app`.

Graph, Azure Monitor, and other resource operations remain separate services. This authority issues their tokens.

The resource determines the [access token format](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#token-formats) regardless of which endpoint the client calls:

| Resource | Access token |
|---|---|
| `api.requestedAccessTokenVersion` is `2` | v2.0: issuer `{authority}/{tenant-id}/v2.0`<br>`aud` the resource's application ID, and `azp` the client |
| `api.requestedAccessTokenVersion` is null or `1`, or no imported application object | v1.0: `aud` the requested resource identifier, and `appid` the client<br>`iss` the tenant's [v1.0 metadata](coverage.md#v1-discovery) issuer |

The [access token reference at a pinned commit](https://github.com/MicrosoftDocs/entra-docs/blob/b38714994adddaa78114e6550c2adaa5c6c340df/docs/identity-platform/access-tokens.md?plain=1#L39) states the v1.0 rule. ID tokens are always v2.0. The `sts.<suffix>` issuer under Azure Double's own cloud is an emulator choice, not Azure behavior.

Validate a v1.0 token against the v1.0 metadata issuer, as Microsoft.IdentityModel's `AadIssuerValidator` does. It [reads the token's version from its issuer](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L477-L488) and [drops `/v2.0` from the authority](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L362-L368) to read the v1.0 metadata.

### Client assertions

For certificate authentication, import only the public certificate in the application's `keyCredentials`. The [certificate assertion](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) page documents PS256 with `x5t#S256` over the registered DER certificate, `nbf` and `exp`, a `jti`, the client ID in `iss` and `sub`, and the token endpoint in `aud`.

| Field | Accepted |
|---|---|
| Algorithm | PS256 with `x5t#S256`, or RS256 with the SHA-1 `x5t` |
| Thumbprints | Every thumbprint header names the same registered certificate.<br>With or without `=` padding |
| `iss`, `sub` | The client ID |
| `jti`, `exp` | Required |
| `nbf` | Checked only when present |
| Dates | Integers, fractions, or strings of digits |
| `aud` | The token endpoint the client called, including an alias endpoint<br>The listener's bound origin, or the host name the client called on that port |

[RFC 7523 section 3](https://www.rfc-editor.org/rfc/rfc7523#section-3) requires `exp` and makes `nbf` optional. [RFC 7519 section 2](https://www.rfc-editor.org/rfc/rfc7519#section-2) allows a `NumericDate` that isn't an integer, and the authority counts a fraction as the second it falls in.

MSAL for Python 1.39.0, which azure-cli 2.94.1 uses for `az login --service-principal --certificate`, sends no `nbf` and writes `iat` and `exp` in fractional seconds. azure-cli gives it only the certificate's SHA-1 thumbprint, so it signs RS256 with `x5t`. It writes thumbprints with the `=` padding that base64url omits under [RFC 7515 section 2](https://www.rfc-editor.org/rfc/rfc7515#section-2).

The authority also accepts the forms that released MSAL.NET 4.90 versions send: `nbf` and `exp` as strings of digits, and RS256 with the SHA-1 `x5t`. MSAL.NET signs that for a generic OpenID Connect authority or when the key can't sign with PSS. The certificate page doesn't say whether Microsoft Entra ID accepts RS256.

A matching thumbprint without a valid signature doesn't authenticate the client. The directory imports and checks an application's `federatedIdentityCredentials`, but the token endpoint doesn't accept a federated client assertion.

### Claims requests

A `claims` parameter that only declares client capabilities, `{"access_token":{"xms_cc":{"values":[...]}}}`, is accepted on authorize and token requests, as the [claims challenge guide](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge#client-capabilities) describes. MSAL sends that object whenever an application sets client capabilities, and Azure.Identity sets `CP1` when a caller enables continuous access evaluation.

MSAL for Node.js adds an `id_token` member that requests `signin_state`, `login_hint` and `tenant_region_sub_scope` with `{"essential":false}`. The authority accepts an `id_token` member whose every claim is requested as `null`, `{}`, or `{"essential":false}`.

[OpenID Connect Core section 5.5.1](https://openid.net/specs/openid-connect-core-1_0.html#IndividualClaimsRequests) calls those requests voluntary, with no value constraint, so the authority may leave the claims out. The ID token holds the claims it would hold without the request. The authority doesn't issue the `xms_cc` optional claim or continuous access evaluation tokens, so the tokens are the same as without the declaration.

An ID token claim requested as essential, or with a `value` or `values`, returns the same error as a claims challenge, and the error names the accepted forms. Any other `claims` request, including a claims challenge, returns `unsupported_operation`. `/authorize` returns it as [Authorization errors](#authorization-errors) describes; `/token` returns it directly.

### Refused token requests

Token errors contain `error`, `error_description`, `error_codes`, `timestamp`, `trace_id`, and `correlation_id`. The [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) gives the descriptions quoted below.

| Request | Answer |
|---|---|
| A `grant_type` that Azure Double doesn't serve | `unsupported_operation` |
| No `client_id` | HTTP 400 `invalid_request`, code `900144`<br>"The request body must contain the following parameter: 'client_id'." |
| A `client_id` that the tenant doesn't hold | HTTP 400 `unauthorized_client`, code `700016`<br>"The application wasn't found in the directory/tenant." |
| At `common` or `organizations`, an `appId` no imported tenant registers | HTTP 400 `unauthorized_client`, code `700016` |
| A confidential client with neither `client_assertion` nor `client_secret` | HTTP 401 `invalid_client`, code `7000218`<br>"The request body must contain the following parameter:<br>'client_assertion' or 'client_secret'." |
| An incorrect client secret | HTTP 401 `invalid_client`, code `7000215` |
| An assertion that expired or is used before its `nbf`<br>An assertion that names another audience or issuer | HTTP 401 `invalid_client`, code `7000215` |
| An assertion that no registered certificate it names verifies | HTTP 401 `invalid_client`, code `700027`<br>"Client assertion failed signature validation." |
| An assertion whose `sub` differs from its `iss` | HTTP 401 `invalid_client`, code `50048`<br>"Subject mismatches Issuer claim in the client assertion." |
| An invalid client-credentials scope | HTTP 400 `invalid_scope`, code `70011` |
| A refresh for a scope outside the grant | `invalid_scope`, code `70011` |
| A disabled user's grant, or a grant the consent no longer covers | `invalid_grant` |
| A grant whose tenant was deleted | `invalid_request` at the tenant's own endpoint<br>`invalid_grant` at `common` and `organizations` |

The tenant holds a client when it registers the application, or when it holds a service principal for exactly one multitenant registration of it.

The reference gives no code of its own for an expired assertion, one used before its `nbf`, or one that names another audience or issuer, so the authority uses `7000215` for those.

For an invalid scope, register valid synthetic credentials and request one imported resource's `/.default` scope before retrying.

## Guests and aliases

The [user properties page](https://learn.microsoft.com/en-us/entra/external-id/user-properties) says a B2B collaboration user signs in with credentials its home organization manages. A guest imported with a password signs in at the inviting tenant with its resource-tenant principal name. A guest imported without one signs in with its home sign-in name.

For a home sign-in name, the authority finds the imported tenant that verifies the name's domain and authenticates the account there.

It then signs in as the enabled guest object in the requested tenant whose `mail` is that name and whose home tenant is that one. The user properties page doesn't say which property links a guest object to its home account, so that link is this authority's assumption.

Tokens carry the inviting tenant's `tid`, the guest object's `oid`, and an `idp` naming the home tenant's v2.0 issuer. The `client_info` names the home account. That follows from [MSAL's multi-tenant account model](https://github.com/AzureAD/microsoft-authentication-library-for-js/blob/dev/lib/msal-common/docs/multi-tenant-accounts.md), where a guest tenant profile shares the home account's identifier, and is inferred.

A tenant can serve a multitenant application that another tenant registers. The [multitenant guide](https://learn.microsoft.com/en-us/entra/identity-platform/howto-convert-app-to-be-multi-tenant) keeps the application object and its credentials in the registering tenant, and consent creates a service principal in each other tenant.

A request at a consenting tenant takes the callback and the client credential from the application object, and consent, roles, and every token claim from that tenant. [Import a multitenant application](seed.md#import-a-multitenant-application) gives the registration this needs.

A multitenant application can sign users in at `organizations` or `common`. The [multitenant guide](https://learn.microsoft.com/en-us/entra/identity-platform/howto-convert-app-to-be-multi-tenant) says neither is a tenant or an issuer: the platform signs the user in, discovers the user's tenant, and issues tokens whose issuer is that tenant's. Each `/organizations/` route also answers with `common` in place of `organizations`.

[Home realm discovery](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/home-realm-discovery-policy) finds the tenant from the sign-in name. The authority takes the domain after the `@`, finds the imported tenant that verifies it, and authenticates the user there. The code, the `client_info`, and every token name that home tenant. MSAL.NET redeems the code at the alias it signed in at.

At an alias, client authentication uses the registering tenant's application object, so a client assertion's `aud` names the alias token endpoint the client called. The home tenant must hold the application's service principal and the user's delegated grant. A guest's home sign-in name names its home tenant, so at an alias the account signs in there as a member.

| Request | Answer |
|---|---|
| A home account that authenticates where the requested tenant holds no such guest | HTTP 400 `access_denied`, code `50020` |
| A wrong home password | `access_denied` without a code |
| At an alias, a wrong password or a domain no tenant verifies | `access_denied` without a code |
| At an alias, an application whose `signInAudience` is `AzureADMyOrg` | HTTP 400, code `50194` |
| At an alias, client credentials | HTTP 400, code `50059` |
| `consumers` in place of a served tenant route | `unsupported_operation` |

The `50020` description follows the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes): the account "does not exist in tenant" and "needs to be added as an external user in the tenant first." The reference doesn't show how Microsoft Entra ID delivers that error from the authorize endpoint.

The reference gives `50194` as "isn't configured as a multitenant application"; the application's tenant-specific endpoint still serves it.

An application token names no user to discover a tenant from, so client credentials at an alias get `50059`: "Tenant-identifying information wasn't found in either the request or implied by any provided credentials." The reference doesn't say which code Microsoft Entra ID returns in that case.

Request application tokens at the tenant whose service principal holds the roles.

The `consumers` alias returns `unsupported_operation` because the directory holds no personal accounts.

## Sign-out

Sign-out ends the local browser session and returns to `post_logout_redirect_uri` with the encoded `state`, without needing `client_id`. It doesn't revoke refresh tokens. At an alias, it ends the local session in whichever tenant it signed in.

| Request | Answer |
|---|---|
| No live local session of the tenant in the address, or of any tenant at an alias | `unsupported_operation` |
| A `post_logout_redirect_uri` that the session's application doesn't register | `invalid_request`, and the session stays |
| An application the tenant no longer holds | `invalid_request` |
| A `post_logout_redirect_uri` with a fragment or an unsafe scheme | Refused on the authority's own origin |
