# Microsoft Entra ID authority

Use the local [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) authority for authorization-code sign-in, application tokens, refresh, discovery, and sign-out. This emulator is for development and testing only. Never enter real credentials.

## What it emulates

The [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow), [client-credentials flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow), and [OpenID Connect documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc) define the protocol fields.

The v2.0 discovery documents for a tenant, `organizations`, and `common` list `client_secret_post` and `private_key_jwt` in `token_endpoint_auth_methods_supported`. Use `private_key_jwt` with an assertion signed by a certificate registered for the client. This field lists only authentication methods. For the `client_credentials` grant, use a tenant-specific endpoint.

Every address in the metadata documents and in an instance discovery answer starts with the authority's origin from the startup output, with its port, such as `https://localhost:7402/`. The v1.0 issuer is the one exception.

MSAL for Python 1.40.0 validates an authority whose host isn't on its [list of well-known hosts](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L21-L35) by sending an instance discovery request ([`Authority._initialize_entra_authority`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L150-L195)). It builds that request's `authorization_endpoint` from the host name alone ([lines 171-177](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L171-L177)), so the address it sends, such as `https://localhost/{tenant}/oauth2/v2.0/authorize`, has no port. Azure CLI 2.94.1 uses MSAL for Python 1.39.0, which builds the address the same way.

By default the request goes to `https://login.microsoftonline.com/common/discovery/instance`, never to Azure Double, so validation can't complete on the machine. [Instance discovery](#instance-discovery) shows how each client reaches the authority.

Authorization codes bind to tenant, client, callback, user, scopes, nonce, and S256 challenge. A code expires after 60 seconds and redeems once. The [authorization-code documentation](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#successful-response) states: "Authorization codes are short lived. Typically, they expire after about 1 minute." Refresh records bind to tenant, client, user, and scopes. A refresh response supplies a new refresh token without revoking the previous one. Unknown, expired, cross-tenant, and incorrectly bound grants return errors without tokens. The token endpoint checks the tenant again at each redemption. It refuses a grant with `invalid_grant` while the user's account is disabled or the client's consent doesn't cover the grant's scopes, and accepts it again once the account or the consent is back, if the grant hasn't expired. After the grant's tenant is deleted, the `common` and `organizations` endpoints refuse the grant with `invalid_grant`, and the tenant's own endpoint returns `invalid_request`. A refresh for a scope outside the grant returns `invalid_scope` with code `70011`.

### Local sign-in

The picker and password form sign test users into the application under test through the local Entra emulator. Neither gives a test user access to the local operator portal. The portal's [**Directory** page](../../portal.md#directory) manages the test directory; the portal doesn't use those accounts to grant access.

Use the sign-in authority URL from the [startup output](../../start-azure-double.md#read-startup-output) to configure the application, and [import a test tenant](../../management.md#tenants) with the application registration and its consent. The application needs a registered callback and an S256 challenge. Start its [authorization-code flow](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) in a fresh browser and check the application and test tenant under **LOCAL EMULATOR**.

![Local sign-in page with fictional accounts and the Use a password option](images/account-picker.png)

1. Select an enabled test account to sign in without typing a password. This local shortcut selects a synthetic identity. It neither verifies a password nor models how Microsoft Entra ID authenticates a person.
2. To check an imported test password instead, open **Use a password** first. Select a row (1) to fill the test user name without signing in, or type the name in the form below the list.

![Password mode with a fictional account marked 1 and a blank form for manual entry](images/password-choice.png)

Enter only the imported test password (2). **Show** and **Hide** change its visibility. **Sign in** submits the form. **Back** (3) clears the password and returns focus to the selected row. From the list, **Back** restores one-click sign-in.

![Blank test password field marked 2 and Back marked 3 for a fictional account](images/password-entry.png)

For a guest without a password in the inviting tenant, selecting the row fills the home sign-in name from the guest's `mail`. For a guest with a local test password, it fills the inviting tenant's principal name.

If no accounts appear, open **Users** in the local portal, enable a test account with a user principal name and reload the picker. To select a B2B guest, use the inviting tenant's authority. The guest's `mail` must match the principal name of an enabled member in another imported tenant that verifies the address domain. Set the guest's `@azureDouble.homeTenantId` to that tenant's ID. The picker omits guests it can't match. At `common` and `organizations`, select the home member instead.

When the application requests `client_info=1` at authorization and redemption, picking the guest returns the home member's `uid` and home tenant's `utid` both times. The tokens still identify the inviting tenant and its guest object. The ID token's `idp` identifies the home issuer.

The password form uses `#username`, `#password`, and `#submit` and preserves the authorization query. A form_post response has hidden `code` and `state` fields, plus `client_info` when requested, an automatic submit script, and a `#continue` button. State values survive percent decoding, including literal plus signs and spaces.

#### Authorization errors

Once the authority finds the application and an exact match for its `redirect_uri`, it returns a refused authorization request to that redirect URI, as [RFC 6749 section 4.1.2.1](https://www.rfc-editor.org/rfc/rfc6749#section-4.1.2.1) defines. Only the delivery follows that section: the `error` values, such as `unsupported_operation`, are Azure Double's existing codes and are unchanged. The authorization code flow's [error response](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#error-response) says "Error responses may also be sent to the `redirect_uri` so the app can handle them appropriately", and its table lists `invalid_request` and `unsupported_response_type`. It doesn't say which refusals Microsoft Entra ID sends to the redirect URI rather than showing on its own page, so returning a refused claims challenge or a missing grant there is inferred. A query response redirects with `error`, `error_description`, and the request's `state` when it had one. A form_post response posts the same fields as hidden inputs, with the automatic submit script and `#continue` button of a code response, as the [form post response mode](https://openid.net/specs/oauth-v2-form-post-response-mode-1_0.html#FormPostResponseMode) defines. MSAL for Python 1.40.0's `acquire_token_by_auth_code_flow` checks that `state` and returns that `error` and `error_description` to the application ([`obtain_token_by_auth_code_flow`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/oauth2cli/oauth2.py#L609-L638)).

The authority refuses these requests with `unsupported_operation`:

- A `response_type` other than `code`, a missing or non-S256 PKCE challenge, or a `claims` request outside the forms the authority accepts: "Use the code flow with S256 and query or form_post. The claims parameter may only declare client capabilities and request ID token claims as null, {} or {"essential":false}."
- A sign-in whose scopes no imported delegated grant covers: "The delegated grant is not imported. Import consent for this resource."

The authority checks the response mode before these refusals. A `response_mode` other than `query` or `form_post` receives HTTP 400 JSON with `unsupported_operation` and the first description above, on the authority's own origin and without error parameters at the callback, as [OpenID Connect Core section 3.1.2.6](https://openid.net/specs/openid-connect-core-1_0.html#AuthError) defines, since the response mode decides how those parameters would return. A request refused for its flow or its grant as well receives the same HTTP 400.

[OAuth 2.0 Multiple Response Types](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html) sections [2.1](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#ResponseModes), [3](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#id_token), and [5](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#Combinations) make the fragment the default response mode, for errors as well as successes, of a response type that contains `token` or `id_token`, and [section 7](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#Security) never encodes those responses in the query. The authority doesn't implement the fragment, so such a refused response type in the default or the `query` response mode receives the same HTTP 400. With `response_mode=form_post`, it returns to the redirect URI. Another refused value, such as `none`, returns in the query, its default under RFC 6749 and [section 4](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#none).

A registered redirect URI is never a redirect target when it has a fragment, which [RFC 6749 section 3.1.2](https://www.rfc-editor.org/rfc/rfc6749#section-3.1.2) forbids, or when its scheme is `javascript`, `data`, `vbscript`, or `file` in any letter case, which is Azure Double's own guard. The authority refuses an authorization request, or a sign-out with such a `post_logout_redirect_uri`, on its own origin as it refuses an unregistered address, and the description says the address has a fragment or one of those schemes, so it can't be a redirect target. Microsoft Entra ID [accepts](https://learn.microsoft.com/en-us/entra/identity-platform/reply-url) the `http` scheme only for `localhost` redirect URIs and `https` for the others. The local authority doesn't enforce that, so imported `http` callbacks keep working.

An unregistered application, a missing, unregistered, or unsafe `redirect_uri`, an unsupported response mode, a refused response type whose default response mode is the fragment outside `form_post`, and a refused password or guest sign-in answer on the authority's own origin and never redirect.

If the browser shows **Can't continue** before account selection, compare the application's `redirect_uri` with its imported `web.redirectUris`, `spa.redirectUris`, or `publicClient.redirectUris`. Use an exact match and start sign-in again from the application. If the page says the redirect URI has a fragment or a `javascript`, `data`, `vbscript`, or `file` scheme, register the callback without a fragment and with another scheme. The local authority never redirects the browser to an unregistered or unsafe address.

![Local redirect URI error for a fictional application and tenant](images/redirect-error.png)

Azure Double shows this page to explain the [redirect URI requirement](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#request-an-authorization-code). An authorization GET with `Sec-Fetch-Dest: document` receives the page with HTTP 400. Other requests with the same redirect error receive HTTP 400 and `invalid_request` in JSON.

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

### Tokens and claims

Tokens are compact RS256 JWS values. Each `kid` selects the private key behind the tenant's published public key. An initial delegated response includes an ID token only for `openid` and a refresh token only for `offline_access`. The refresh path issues no ID token. The [ID token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference) defines the identity fields. When the code's scopes include `profile`, the ID token adds `name` from the user's imported `displayName` and `preferred_username` from its `userPrincipalName`. A guest's `preferred_username` is its resource-tenant principal name. The claims reference doesn't say which name a guest's token carries. A claim whose property isn't imported is omitted. Without `profile`, the ID token has neither claim. MSAL.NET takes the account username from `preferred_username`. Microsoft.Identity.Web names the signed-in user from it.

The scopes in a delegated request identify its resource, as the [scopes and permissions reference](https://learn.microsoft.com/en-us/entra/identity-platform/scopes-oidc) describes. A scope without a resource identifier, such as `User.Read`, is a Microsoft Graph permission: the [scopes reference at a pinned commit](https://github.com/MicrosoftDocs/entra-docs/blob/b38714994adddaa78114e6550c2adaa5c6c340df/docs/identity-platform/scopes-oidc.md?plain=1#L44) states that `scope=User.Read` is equivalent to `https://graph.microsoft.com/User.Read`. Under the default it names `https://graph.microsoft.com`. Under Azure Double's own cloud it names `https://graph.<suffix>`, an emulator choice that follows the cloud's Microsoft Graph resource ID, so the tenant's Microsoft Graph service principal lists that name in `servicePrincipalNames`. The sign-in scopes `openid`, `profile`, `email`, and `offline_access` don't change the resource another scope identifies. A request for sign-in scopes alone asks Microsoft Graph for them, so the imported consent must list them. The `offline_access` scope requests a refresh token without granting an API permission. A request whose scopes identify two resources has no consent and is refused.

Application tokens select a resource from its requested `/.default` scope. Roles come from that resource's direct and transitive-group assignments. A resource allowing ACL-based access can receive a role-less token. A resource application requesting the optional `idtyp` access-token claim receives `idtyp=app`. Application responses have no refresh token. Graph, Azure Monitor, and other resource operations remain separate services. This authority issues their tokens.

The resource determines the [access token format](https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens#token-formats) regardless of which endpoint the client calls. A resource application whose `api.requestedAccessTokenVersion` is `2` receives v2.0 tokens: issuer `{authority}/{tenant-id}/v2.0`, `aud` set to the resource's application ID, and `azp` for the client. A null value, `1`, or a resource with no imported application object receives v1.0 tokens, as the [access token reference at a pinned commit](https://github.com/MicrosoftDocs/entra-docs/blob/b38714994adddaa78114e6550c2adaa5c6c340df/docs/identity-platform/access-tokens.md?plain=1#L39) states: `aud` set to the requested resource identifier, and `appid` for the client. The `iss` claim matches the issuer in the tenant's [v1.0 discovery document](#v1-discovery). ID tokens are always v2.0. Validate a v1.0 token against the v1.0 metadata issuer, as Microsoft.IdentityModel's `AadIssuerValidator` does: it [reads the token's version from its issuer](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L477-L488) and [drops `/v2.0` from the authority](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L362-L368) to read the v1.0 metadata. The `sts.<suffix>` issuer under Azure Double's own cloud is an emulator choice, not Azure behavior.

Signing keys, codes, refresh records, and browser sessions stay in provider memory, isolated by tenant. Restarting discards them. Each tenant gets its own 2,048-bit RSA signing key the first time a request signs a token or publishes the tenant's keys. Generating a key takes tens of milliseconds, so the authority generates one key ahead on a background thread and gives it to the next tenant that needs one. `azure-double start` starts generating the first key when it brings up the authority's listener, and each tenant that takes the waiting key starts the next one. Dropping the authority waits for a spare key that is still being generated, and for each key-generating thread to exit, so none outlives the authority. A request never waits for that thread. An embedded host drops the authority when it drops its `Entra`. `azure-double start` drops it when it stops, unless a provider call still holds the authority when the one-second shutdown limit expires: the process then exits without dropping the authority, and without waiting for a key that is still being generated. A command that serves no authority, such as `azure-double --help` or `azure-double portal start`, generates no key. A tenant whose first request comes before a key is ready generates its own key during that request and doesn't wait for the one on the way. In an embedded host that calls the provider itself, `Entra::prepare_signing_key` starts generating the first key. Credential dates, grant expiry, token times, and error timestamps follow the instance's [service time](../../management.md#service-time), the one clock Microsoft Graph and the other providers read. A test that sets or stops it with `azure-double time` expires a code or token without waiting, as [Reproduce token expiry without waiting](../../management.md#reproduce-token-expiry-without-waiting) describes, and Microsoft Graph accepts the tokens the authority issues after it. In an embedded host, `Entra::with_clock` takes that shared `ServiceClock`; `Entra::new` gives the authority its own clock that follows host time.

Token errors contain `error`, `error_description`, `error_codes`, `timestamp`, `trace_id`, and `correlation_id`. A `grant_type` that Azure Double doesn't serve returns `unsupported_operation`. An incorrect client secret returns HTTP 401 with `invalid_client` and code `7000215`. A `client_id` that the tenant doesn't hold returns HTTP 400 with `unauthorized_client` and code `700016`, which the reference describes as "The application wasn't found in the directory/tenant." The tenant holds a client when it registers the application, or when it holds a service principal for exactly one multitenant registration of it. The `common` and `organizations` token endpoints return the same error when no imported tenant registers the `appId`. A token request without `client_id` returns HTTP 400 with `invalid_request` and code `900144`, "The request body must contain the following parameter: 'client_id'." The authorization endpoint refuses an unknown client with an `invalid_request` JSON body rather than the sign-in error page or consent prompt that Microsoft Entra ID shows a browser. A client assertion that no registered certificate it names verifies returns HTTP 401 with `invalid_client` and code `700027`, which the reference describes as "Client assertion failed signature validation." One whose `sub` differs from its `iss` returns code `50048`, "Subject mismatches Issuer claim in the client assertion." The reference gives no code of its own for an expired assertion, one used before its `nbf`, or one that names another audience or issuer, so the authority refuses those with `invalid_client` and code `7000215`. A confidential client that sends neither `client_assertion` nor `client_secret` returns HTTP 401 with `invalid_client` and code `7000218`, which the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) describes as "The request body must contain the following parameter: 'client_assertion' or 'client_secret'." An invalid client-credentials scope returns HTTP 400 with `invalid_scope` and code `70011`. Register valid synthetic credentials and request one imported resource's `/.default` scope before retrying.

### Instance discovery

MSAL for Python 1.40.0 sends instance discovery to the address in `instance_discovery` when that option is a string ([`authority.py` lines 150-195](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L150-L195)). Give it the authority's own discovery address and it validates the local authority, with authority validation on:

```python
app = msal.ConfidentialClientApplication(
    "<client-id>", client_credential="<client-secret>",
    authority="https://localhost:7402/<tenant-id>",
    instance_discovery="https://localhost:7402/common/discovery/instance",
    verify="azure-double-root.pem",
)
```

Azure Double answers `invalid_instance` when the request names an authorization endpoint on any host but its own or `login.microsoftonline.com`, so MSAL still refuses an authority on another host. This option is set in code, but it keeps a security check on rather than turning one off. Its documentation describes only a boolean ([description of `instance_discovery`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py#L769-L795)), so the string form is an accepted, temporary exception to [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship), under review in [#389](https://github.com/Azure/double/issues/389). After the authority refuses a token request, MSAL for Python 1.40.0 looks up the authority's aliases at `login.microsoftonline.com` whatever `instance_discovery` names ([`_get_instance_metadata` and `_get_authority_aliases`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py#L1629-L1656)), so on a machine without a network the refusal reaches the application as a connection error rather than as the authority's error response.

The Azure CLI has no setting for a discovery address. It reaches the local authority only with instance discovery off, set in the test environment with `AZURE_CORE_INSTANCE_DISCOVERY=false` or `az config set core.instance_discovery=false`. **Turning instance discovery off also turns off authority validation**: the Azure CLI then uses the authority it's given without checking it. The Azure CLI reads the setting as a boolean and passes it to MSAL for Python ([`_profile.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L983-L991)). The setting stays in the test environment, outside the application's code, so [Work with the clients customers ship](../../design/principles.md#p4-work-with-the-clients-customers-ship) accepts it; [#389](https://github.com/Azure/double/issues/389) reviews that decision.

MSAL for Python with its documented options, Azure Identity for Python, .NET and JavaScript, and MSAL.NET can't validate Azure Double's authority: each asks `login.microsoftonline.com` about it, and each can turn instance discovery off only in the application's code, which also turns off authority validation. Azure Double never asks for code that turns off a security check, so each of these clients is a gap, listed in [Differences from Azure](#differences-from-azure).

## Full Microsoft Entra ID Operation Reference

These tables are kept by hand in [reference.yaml](reference.yaml), from the linked Microsoft Learn pages. They hold every route Azure Double serves, every endpoint saved from Microsoft Entra ID's v2.0 discovery document in [discovery.json](discovery.json), and selected endpoints from those pages that Azure Double doesn't serve. [`cargo xtask coverage --check`](../../xtask.md#cargo-xtask-coverage) compares them with the routes and with the saved endpoints. It can't tell whether another endpoint is missing. [Status labels](#status-labels) explains each status.

### Endpoints

Each `/organizations/` route in this table also answers with `common` in place of `organizations`. The `consumers` alias of a served tenant route returns `unsupported_operation`, because the directory holds no personal accounts.

<!-- table:routes:start -->
| Method and path | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /{tenant}/v2.0/.well-known/openid-configuration` | Returns the tenant's v2.0 issuer and local endpoints. | served | [Details](reference.yaml#L43) |
| `GET /{tenant}/discovery/v2.0/keys` | Returns the tenant's active RSA public key. | served | [Details](reference.yaml#L48) |
| `GET /organizations/v2.0/.well-known/openid-configuration` | Returns tenant-independent metadata with the `{tenantid}` issuer template. | served | [Details](reference.yaml#L53) |
| `GET /organizations/discovery/v2.0/keys` | Returns every imported tenant's signing key with its issuer. | served | [Details](reference.yaml#L58) |
| `GET /{tenant}/oauth2/v2.0/authorize` | Checks the request and shows sign-in controls unless a session exists. | served | [Details](reference.yaml#L63) |
| `POST /{tenant}/oauth2/v2.0/authorize` | Signs in the member or guest and returns a code. | served | [Details](reference.yaml#L68) |
| `POST /{tenant}/oauth2/v2.0/token` | Serves the authorization code, refresh token and client credentials grants. | served | [Details](reference.yaml#L73) |
| `GET /{tenant}/oauth2/v2.0/logout` | Ends the local session and returns to a registered callback. | served | [Details](reference.yaml#L78) |
| `GET` and `POST /organizations/oauth2/v2.0/authorize` | Signs the member in at the home tenant of the sign-in name's domain. | served | [Details](reference.yaml#L83) |
| `POST /organizations/oauth2/v2.0/token` | Redeems a code or refresh token at the user's home tenant. | served | [Details](reference.yaml#L88) |
| `GET /organizations/oauth2/v2.0/logout` | Ends the local session in whichever tenant it signed in. | served | [Details](reference.yaml#L93) |
| `GET /common/discovery/instance` | Answers instance discovery for this authority or `login.microsoftonline.com`. | served | [Details](reference.yaml#L98) |
| <a id="v1-discovery"></a>`GET /{tenant}/.well-known/openid-configuration` | Returns v1.0 metadata, issuer `https://sts.windows.net/{tenant-id}/` by default. | served | [Details](reference.yaml#L103) |
| `GET /{tenant}/discovery/keys` | Returns the same RSA public key as the v2.0 keys route. | served | [Details](reference.yaml#L109) |
| `GET` and `POST /{tenant}/oauth2/authorize`, `POST /{tenant}/oauth2/token` | Returns `unsupported_operation`; clients use the v2.0 endpoints. | ❌ | [Details](reference.yaml#L114) |
| `POST /{tenant}/oauth2/v2.0/devicecode` | Starts the device code flow. | ❌ | [Details](reference.yaml#L122) |
| `GET /{tenant}/v2.0/adminconsent`, `GET /{tenant}/adminconsent` | Asks an administrator to consent to an application's permissions. | ❌ | [Details](reference.yaml#L128) |
| `GET /{tenant}/saml2` | Signs a user in or out with SAML 2.0. | ❌ | [Details](reference.yaml#L137) |
| `GET /{tenant}/wsfed` | Signs a user in with WS-Federation. | ❌ | [Details](reference.yaml#L143) |
| `GET /{tenant}/FederationMetadata/2007-06/FederationMetadata.xml` | Returns the tenant's SAML and WS-Federation metadata. | ❌ | [Details](reference.yaml#L149) |
| `GET /oidc/userinfo`, `POST /oidc/userinfo` | Returns claims about the signed-in user, on the Microsoft Graph host. | ❌ | [Details](reference.yaml#L155) |
| `POST /{tenant}/kerberos` | Carries Kerberos messages to Microsoft Entra Kerberos. | ❌ | [Details](reference.yaml#L164) |
<!-- table:routes:end -->

### Token Grants

This table lists the `grant_type` values that Microsoft Learn describes for `POST /{tenant}/oauth2/v2.0/token`.

<!-- table:grants:start -->
| Grant type | Summary | Status | Details |
| --- | --- | --- | --- |
| `authorization_code` | Redeems a code from the sign-in page. | ✅ | [Details](reference.yaml#L173) |
| `refresh_token` | Returns new tokens for a signed-in user. | ✅ | [Details](reference.yaml#L178) |
| `client_credentials` | Returns an application token, at a tenant-specific endpoint only. | ✅ | [Details](reference.yaml#L183) |
| `urn:ietf:params:oauth:grant-type:jwt-bearer` | Exchanges a user's token for another API's token (on-behalf-of). | ❌ | [Details](reference.yaml#L188) |
| `urn:ietf:params:oauth:grant-type:device_code` | Polls for the result of the device code flow. | ❌ | [Details](reference.yaml#L193) |
| `urn:ietf:params:oauth:grant-type:saml2-bearer` | Exchanges a SAML assertion for a token. | ❌ | [Details](reference.yaml#L198) |
| `password` | Signs a user in with the application's copy of the password. | ❌ | [Details](reference.yaml#L203) |
<!-- table:grants:end -->

## Point a client at the emulator

### Configure the authority

1. Start `azure-double start --authority-origin https://localhost:18443 --output json`. Read `endpoints.authority` and `endpoints.portal` from its output.
2. Export the installation root with `azure-double certificate export`. Configure certificate acceptance for the client process as described in [Manage the installation root](../../cli.md#manage-the-installation-root). Keep certificate, token signature, issuer, audience, lifetime, state, and nonce validation enabled.
3. [Import a tenant](../../management.md#tenants) with Graph-shaped organization, user, application, service principal, assignment, and delegated-grant objects, or pass its document with `--seed` or in `AZURE_DOUBLE_SEED` so that `start` [imports it before any listener starts](../../start-azure-double.md#load-tenants-at-start). Use synthetic IDs and generate test passwords and secrets inside the harness.
4. Register the callback under `web.redirectUris` for a confidential client or `publicClient.redirectUris` for a public client. Import delegated consent for the client and API service principal object IDs. For application access, import the resource's `appRoles` and corresponding `appRoleAssignments`.

For a configurable client, set its instance or authority to the explicit local HTTPS origin; setting only `Authority` may not override `Instance` and `TenantId`. This is not a recipe for a client that requires a public discovery endpoint.

The provider reads one immutable tenant snapshot per request through `DirectoryRead` and `TenantRead`. Directory updates affect subsequent requests without restarting the host. Tenant IDs, verified domains, and principal names use the shared store's case-insensitive lookups.

A guest is a `userType` `Guest` user whose `@azureDouble.homeTenantId` annotation names its home tenant. The [user properties page](https://learn.microsoft.com/en-us/entra/external-id/user-properties) says a B2B collaboration user signs in with credentials its home organization manages. A guest imported with a password signs in at the inviting tenant with its resource-tenant principal name. A guest imported without one signs in with its home sign-in name. The authority finds the imported tenant that verifies the name's domain and authenticates the account there. It then signs in as the enabled guest object in the requested tenant whose `mail` is that name and whose home tenant is that one. The user properties page doesn't say which property links a guest object to its home account, so that link is this authority's assumption. Tokens carry the inviting tenant's `tid`, the guest object's `oid`, and an `idp` naming the home tenant's v2.0 issuer. The `client_info` names the home account. That follows from [MSAL's multi-tenant account model](https://github.com/AzureAD/microsoft-authentication-library-for-js/blob/dev/lib/msal-common/docs/multi-tenant-accounts.md), where a guest tenant profile shares the home account's identifier, and is inferred. A home account that authenticates where the requested tenant holds no such guest gets HTTP 400 `access_denied` with code `50020`. Its description follows the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes): the account "does not exist in tenant" and "needs to be added as an external user in the tenant first." The reference doesn't show how Microsoft Entra ID delivers that error from the authorize endpoint. A wrong home password returns `access_denied` without a code.

A tenant can serve a multitenant application that another tenant registers. The [multitenant guide](https://learn.microsoft.com/en-us/entra/identity-platform/howto-convert-app-to-be-multi-tenant) keeps the application object and its credentials in the registering tenant, and consent creates a service principal in each other tenant. Import the application, with its `signInAudience`, redirect URIs and credentials, in the registering tenant. Import a service principal with the same `appId`, its delegated grants, and its app role assignments in each consenting tenant. A request at a consenting tenant takes the callback and the client credential from the application object, and consent, roles, and every token claim from that tenant. This applies only when exactly one imported tenant registers the `appId` with `signInAudience` `AzureADMultipleOrgs` or `AzureADandPersonalMicrosoftAccount`. A single-tenant application (`AzureADMyOrg`, the [Graph default](https://learn.microsoft.com/en-us/graph/api/resources/application?view=graph-rest-1.0#properties)) is unknown to every other tenant, even one that holds its service principal.

A multitenant application can sign users in at `organizations` or `common`. The multitenant guide says neither is a tenant or an issuer: the platform signs the user in, discovers the user's tenant, and issues tokens whose issuer is that tenant's. [Home realm discovery](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/home-realm-discovery-policy) finds the tenant from the sign-in name. The authority takes the domain after the `@`, finds the imported tenant that verifies it, and authenticates the user there. The code, the `client_info`, and every token name that home tenant. MSAL.NET redeems the code at the alias it signed in at. Client authentication uses the registering tenant's application object, so a client assertion's `aud` names the alias token endpoint the client called. The home tenant must hold the application's service principal and the user's delegated grant. A guest's home sign-in name names its home tenant, so at an alias the account signs in there as a member. A wrong password or a domain no tenant verifies returns `access_denied` without a code.

An application whose `signInAudience` is `AzureADMyOrg` gets HTTP 400 at either alias, with code `50194`, which the [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) gives as "isn't configured as a multitenant application". Its tenant-specific endpoint still serves it. An application token names no user to discover a tenant from, so client credentials at an alias return HTTP 400 with code `50059`, whose description is "Tenant-identifying information wasn't found in either the request or implied by any provided credentials." The reference doesn't say which code Microsoft Entra ID returns in that case. Request application tokens at the tenant whose service principal holds the roles.

For certificate authentication, import only the public certificate in the application's `keyCredentials`. The [certificate assertion](https://learn.microsoft.com/en-us/entra/identity-platform/certificate-credentials) page documents PS256 with `x5t#S256` over the registered DER certificate, `nbf` and `exp`, a `jti`, the client ID in `iss` and `sub`, and the token endpoint in `aud`. [RFC 7523 section 3](https://www.rfc-editor.org/rfc/rfc7523#section-3) requires `exp` and makes `nbf` optional, so the authority checks `nbf` only when the assertion has one. [RFC 7519 section 2](https://www.rfc-editor.org/rfc/rfc7519#section-2) allows a `NumericDate` that isn't an integer, and the authority counts a fraction as the second it falls in. MSAL for Python 1.39.0, which azure-cli 2.94.1 uses for `az login --service-principal --certificate`, sends no `nbf` and writes `iat` and `exp` in fractional seconds. azure-cli gives it only the certificate's SHA-1 thumbprint, so it signs RS256 with `x5t`. It writes thumbprints with the `=` padding that base64url omits under [RFC 7515 section 2](https://www.rfc-editor.org/rfc/rfc7515#section-2), and the authority accepts a thumbprint with or without that padding. The authority also accepts the forms that released MSAL.NET 4.90 versions send: `nbf` and `exp` as strings of digits, and RS256 with the SHA-1 `x5t`, which MSAL.NET signs for a generic OpenID Connect authority or when the key can't sign with PSS. That page doesn't say whether Microsoft Entra ID accepts RS256. Every thumbprint header in the assertion must name the same registered certificate. The `aud` may name the listener's bound origin or the host name the client called on the same port. Keep the private key in the test client process. A matching thumbprint without a valid signature does not authenticate the client.

A confidential client that redeems its code with a certificate over HTTPS uses two separate certificates. The listener's certificate, either the authority's leaf from the installation root or one supplied with `--host-certificate` as [Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes, proves the authority's endpoint to the browser and the application, and both verify it. The application's certificate in `keyCredentials` proves the application to the token endpoint: the application signs the client assertion with its own private key, and the authority checks the signature with the registered public certificate. Keep the two keys separate. The [Contoso Expenses sample](../../samples/contoso-dotnet.md) runs the whole browser flow in a dev container and redeems the code with a client secret. To use a certificate instead, register its public certificate in `keyCredentials` and give the application the certificate and private key in place of the secret.

### Certificate client credentials

To exercise application sign-in with the .NET [ClientCertificateCredential](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientcertificatecredential), use the local HTTPS authority and a certificate generated in the test process. Keep the private key in that process.

1. [Import a tenant](../../management.md#tenants) with the application's public certificate in `keyCredentials`. Set `type` to `AsymmetricX509Cert`, `usage` to `Verify`, and `key` to the base64-encoded DER certificate.
2. Import a service principal for the application and one for the resource. Include the resource identifier in the resource's `servicePrincipalNames`.
3. Start Azure Double with an HTTPS authority, such as `--authority-origin https://localhost:0`. If you limit the services with `--service`, include `authority`. Create the credential with the tenant ID, the application's `appId` and the test certificate. Set `ClientCertificateCredentialOptions.AuthorityHost` to `endpoints.authority`. Leave instance discovery on.
4. Pass the credential to the resource client. The [Key Vault acceptance suite](../../../tests/acceptance/key-vault/README.md) uses the credential to set and read a secret. [Configure the vault](../key-vault/configure.md) with the local authority. Key Vault trusts the authority's certificate through the installation root, with no vault certificate setting.

Azure.Identity 1.21.0 uses MSAL.NET 4.90.0. Its [instance discovery request](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.90.0/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs#L110-L123) gets no response because the suite permits only loopback connections. MSAL.NET [continues without network metadata](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.90.0/src/client/Microsoft.Identity.Client/Instance/Discovery/InstanceDiscoveryManager.cs#L186-L223). A successful secret request therefore doesn't establish authority validation. A certificate the application doesn't register gets HTTP 401 with `invalid_client` and [error code 700027](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes).

With azure-identity 1.27.1 and MSAL for Python 1.40.0, the [Python certificate credential](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.certificatecredential) gets no token offline. The suite refuses the nonlocal [instance discovery request](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L150-L195). With a local `/dstsv2` path, the client requests an OpenID Connect discovery document and receives HTTP 501. In both cases the client stops before it sends an authenticated request to the vault.

## Coverage

The Rust fixtures exercise local endpoints. Separate browser runs use [Microsoft.Identity.Web 4.18.0](https://www.nuget.org/packages/Microsoft.Identity.Web/4.18.0) and [MSAL.NET 4.90.1](https://www.nuget.org/packages/Microsoft.Identity.Client/4.90.1) with a tenant-specific authority. These runs check the [local shortcut](#local-sign-in) and the application's return from sign-in. They don't test Microsoft Entra ID's sign-in page or Microsoft Graph access.

<!-- table:local-coverage:start -->
| Scenario | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| [Member selection](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs) with the released clients | Selecting a member signed in, and the application redeemed the code. | ✅ |  | [Details](reference.yaml#L212) |
| [Guest selection](https://learn.microsoft.com/en-us/entra/external-id/user-properties) with the released clients | Selecting a guest signed in, and an observer verified the IDs and issuers. | ✅ | run by hand | [Details](reference.yaml#L216) |
| [Guest account picker](../../../crates/azure-double/tests/entra_tenancy.rs) | HTTP tests check the picker, `client_info` and the inviting tenant's claims. | ✅ |  | [Details](reference.yaml#L221) |
| Unregistered redirect URI ([browser](../../../portal/tests/management/signin.test.mjs), [HTTP](../../../crates/azure-double/tests/entra_tenancy.rs)) | An unregistered `redirect_uri` gets HTTP 400 and never reaches the callback. | ✅ |  | [Details](reference.yaml#L225) |
| [Authorization errors](#authorization-errors) ([tenant](../../../crates/azure-double/tests/entra.rs), [aliases](../../../crates/azure-double/tests/entra_alias.rs)) | HTTP tests check that refusals reach registered callbacks only. | ✅ |  | [Details](reference.yaml#L229) |
| [Authorization error with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/authorize_error.py) | MSAL reads the callback error without requesting a token. | ✅ |  | [Details](reference.yaml#L233) |
| [Instance discovery with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/instance_discovery.py) | MSAL validated the authority through its discovery address. | ✅ |  | [Details](reference.yaml#L237) |
| [Voluntary ID token claims with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/voluntary_claims.py) | MSAL got tokens while requesting voluntary ID token claims. | ✅ |  | [Details](reference.yaml#L241) |
| [Sign-in to Azure Double's own cloud with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/own_cloud_sign_in.py) | MSAL signed in and refreshed under `--addressing named`. | ✅ |  | [Details](reference.yaml#L245) |
| [v1.0 issuer and bare scope in both setups](../../../crates/azure-double/tests/addressing.rs) | HTTP tests check v1.0 tokens under the default cloud and Azure Double's own. | ✅ |  | [Details](reference.yaml#L249) |
| [Azure CLI 2.94.1 with `AZURE_CORE_INSTANCE_DISCOVERY=false`](../../../crates/azure-double/tests/cloud_register.rs) | The Azure CLI signs in with instance discovery turned off. | 🟡 | test setting | [Details](reference.yaml#L253) |
| MSAL for Python 1.40.0 (documented options), Azure Identity, MSAL.NET 4.93.0 | None can validate Azure Double's authority. | ❌ | client can't validate | [Details](reference.yaml#L258) |
| [Azure Identity for Python 1.27.1 with the printed settings](../../../crates/azure-double/tests/cloud_settings_python.rs) | The client can't validate the authority and lists nothing. | ❌ | client can't validate | [Details](reference.yaml#L264) |
| [Azure Identity for JavaScript 4.14.1 with the printed settings](../../../crates/azure-double/tests/cloud_settings_javascript.rs) | The client can't validate the authority and lists nothing. | ❌ | client can't validate | [Details](reference.yaml#L269) |
<!-- table:local-coverage:end -->

To run the [MSAL for Python](https://learn.microsoft.com/en-us/entra/msal/python/) scripts, run [`cargo xtask acceptance-suite entra`](../../xtask.md#cargo-xtask-acceptance-suite). It runs each script against a new Azure Double in a container with only the loopback interface.

The [certificate client cases](#certificate-client-credentials) check application sign-in separately from browser sign-in and authorization-code redemption.

### Status labels

Each row's details in [reference.yaml](reference.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| ✅ | Works, and was tested. |
| 🟡 | Works, with the limit that the note names. |
| ❌ | Doesn't work with Azure Double. |
| served | The authority serves the route. |
| open | Validation is open; its expected result isn't replaced with a guess. |
<!-- table:statuses:end -->

A note beside a status narrows it.

<!-- table:notes:start -->
| Note | Meaning |
| --- | --- |
| run by hand | A released-client run passed; CI doesn't run it. |
| client can't validate | The released client can't validate Azure Double's authority. |
| test setting | Passes only with a test-environment setting, outside the application's code. |
<!-- table:notes:end -->

### Not implemented

These scenarios retain open validation. Their expected results are not replaced with guessed behavior.

<!-- table:not-implemented:start -->
| Scenario | Summary | Status | Details |
| --- | --- | --- | --- |
| `common-and-organizations-issuer-validation` | No suite signs a member in at `common` or `organizations` with a released client. | open | [Details](reference.yaml#L277) |
| `native-client-certificate-compatibility` | Certificate authentication on refresh and RS256 acceptance are open. | open | [Details](reference.yaml#L281) |
| `refresh-id-token-format` | The refresh response and ID-token documentation conflict. | open | [Details](reference.yaml#L285) |
| `unknown-signing-key-refresh` | Recovery from an unknown signing key, and the rollover control, are open. | open | [Details](reference.yaml#L289) |
<!-- table:not-implemented:end -->

The shared directory has no `signInSessionsValidFromDateTime`, `wids`, or directory-role source, so refresh revocation through that timestamp is unsupported. The directory imports and checks an application's `federatedIdentityCredentials`, but the token endpoint doesn't accept a federated client assertion. Logout ends a browser session; it does not revoke refresh tokens. A `claims` parameter that only declares client capabilities, `{"access_token":{"xms_cc":{"values":[...]}}}`, is accepted on authorize and token requests, as the [claims challenge guide](https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge#client-capabilities) describes. MSAL sends that object whenever an application sets client capabilities, and Azure.Identity sets `CP1` when a caller enables continuous access evaluation. MSAL for Node.js adds an `id_token` member that requests `signin_state`, `login_hint` and `tenant_region_sub_scope` with `{"essential":false}`. The authority accepts an `id_token` member whose every claim is requested as `null`, `{}`, or `{"essential":false}`: [OpenID Connect Core section 5.5.1](https://openid.net/specs/openid-connect-core-1_0.html#IndividualClaimsRequests) calls those requests voluntary, with no value constraint, so the authority may leave the claims out. The ID token holds the claims it would hold without the request. An ID token claim requested as essential, or with a `value` or `values`, returns the same error as a claims challenge, and the error names the accepted forms. The authority doesn't issue the `xms_cc` optional claim or continuous access evaluation tokens, so the tokens are the same as without the declaration. Any other `claims` request, including a claims challenge, returns an unsupported-operation error. `/authorize` returns it as described in [Authorization errors](#authorization-errors); `/token` returns it directly. The shared directory holds no personal Microsoft accounts, so `consumers` returns an unsupported-operation error. The v1.0 tenant-independent metadata, keys, and endpoints are also unsupported.

See [Manage Azure Double](../../management.md) to change or remove imported test state.

## Seed and inspect data

A test seeds the directory with one [tenant document](../../management.md#tenants), and the authority signs in the users and applications that the document holds. Start a fresh instance with `azure-double start` in one terminal and leave it running. Run the commands in this section in a second terminal, in one Bash session. `ROOT` names the file that holds the installation root's certificate.

```text
azure-double certificate export > root.pem
export AUTHORITY=https://localhost:7402
export ROOT=root.pem
export TENANT=8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
export CLIENT=2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c
```

Save this document as `seed.json`. It holds the fictional Contoso tenant with one user, a client application with its secret, and the service principals of the client and of the API it calls:

```json
{
  "organization": {
    "id": "8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d",
    "displayName": "Contoso Test Tenant",
    "verifiedDomains": [
      { "name": "contoso.example", "isDefault": true, "isInitial": true, "type": "Managed" }
    ]
  },
  "users": [
    {
      "id": "6c59d957-25f0-4222-b959-c738fcc2598e",
      "accountEnabled": true,
      "displayName": "Avery Fox",
      "mailNickname": "avery",
      "userPrincipalName": "avery@contoso.example",
      "userType": "Member"
    }
  ],
  "applications": [
    {
      "id": "1b2c3d4e-5f60-4718-8a9b-0c1d2e3f4a5b",
      "appId": "2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c",
      "displayName": "Orders Client",
      "passwordCredentials": [
        {
          "keyId": "3d4e5f60-7182-4930-8c1d-2e3f4a5b6c7d",
          "secretText": "fictional-test-secret",
          "startDateTime": "2020-01-01T00:00:00Z",
          "endDateTime": "2099-01-01T00:00:00Z"
        }
      ]
    }
  ],
  "servicePrincipals": [
    {
      "id": "4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e",
      "appId": "2c3d4e5f-6071-4829-9b0c-1d2e3f4a5b6c",
      "displayName": "Orders Client"
    },
    {
      "id": "5f607182-93a4-4b52-8e3f-4a5b6c7d8e9f",
      "appId": "60718293-a4b5-4c63-9f4a-5b6c7d8e9fa0",
      "displayName": "Orders API",
      "servicePrincipalNames": ["api://orders.contoso.example"]
    }
  ]
}
```

Import it. The command sends `POST /api/management/tenants`.

```console
$ azure-double tenant import --document seed.json
tenant                  8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
displayName             Contoso Test Tenant
users                   1
groups                  0
applications            1
servicePrincipals       2
appRoleAssignments      0
oauth2PermissionGrants  0
subscriptions           0
etag                    "1"

changes:
  {
    "applications[0].passwordCredentials[0].hint": "added"
  }
```

Read the users back with `GET /api/management/tenants/{tenant}/{collection}`:

```console
$ azure-double tenant resource list --tenant "$TENANT" --collection users
ID                                    DISPLAY-NAME  ETAG
6c59d957-25f0-4222-b959-c738fcc2598e  Avery Fox     "2"
```

Read the tenant's issuer and token endpoint from its v2.0 discovery document:

```console
$ curl -sS --cacert "$ROOT" -X GET "$AUTHORITY/$TENANT/v2.0/.well-known/openid-configuration" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["issuer"]); print(d["token_endpoint"])'
https://localhost:7402/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/v2.0
https://localhost:7402/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/oauth2/v2.0/token
```

Request an application token with the client credentials grant, and print claims from it. The command reads the claims without checking the token's signature, which an API must check.

```console
$ curl -sS --cacert "$ROOT" -X POST "$AUTHORITY/$TENANT/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id="$CLIENT" -d client_secret=fictional-test-secret -d scope=api://orders.contoso.example/.default | python3 -c 'import base64,json,sys; c=json.loads(base64.urlsafe_b64decode(json.load(sys.stdin)["access_token"].split(".")[1]+"==")); [print(k,c[k]) for k in ("aud","iss","oid","tid")]'
aud api://orders.contoso.example
iss https://sts.windows.net/8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d/
oid 4e5f6071-8293-4a41-9d2e-3f4a5b6c7d8e
tid 8a1f2c3d-4e5f-4a6b-9c7d-0e1f2a3b4c5d
```

The token has the v1.0 issuer, not the one in the v2.0 discovery document, because the seed has no application object that asks for v2.0 tokens for the Orders API. [Tokens and claims](#tokens-and-claims) describes the choice.

Send a wrong secret. The `correlation_id`, `timestamp` and `trace_id` values differ on every run.

```console
$ curl -sS --cacert "$ROOT" -X POST "$AUTHORITY/$TENANT/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id="$CLIENT" -d client_secret=wrong -d scope=api://orders.contoso.example/.default -w '\nHTTP %{http_code}\n'
{"correlation_id":"[..]","error":"invalid_client","error_codes":[7000215],"error_description":"The client credential is invalid.","timestamp":"[..]","trace_id":"[..]"}
HTTP 401
```

In the portal, open [Directory](../../portal.md#directory). Choose **Contoso Test Tenant** under **Tenant** and **Applications** under **Collection** to see the client, or edit it with **Edit**. The next token request uses the change.

## Differences from Azure

- Some refused grants return other codes than Microsoft's [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) lists. It names `unsupported_grant_type` for a grant type that isn't supported, `50057` for a disabled account, and `65001` for missing consent. Azure Double returns `unsupported_operation` for the first. For the other two it returns `invalid_grant` with empty `error_codes`, so neither number appears. A sign-in without imported consent returns `unsupported_operation`, where the Microsoft identity platform ["prompts the user to consent to the required permissions"](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc#send-the-sign-in-request).
- Sign-out needs a live local session of the tenant in the address, or of any tenant at an alias, and a `post_logout_redirect_uri` that the session's application registers. Without the session it returns `unsupported_operation`, and without the registered address it returns `invalid_request` and keeps the session. It also returns `invalid_request` when the tenant no longer holds the application. Microsoft's [sign-out section](https://learn.microsoft.com/en-us/entra/identity-platform/v2-protocols-oidc#send-a-sign-out-request) only recommends the parameter: "If the parameter isn't included, the user is shown a generic message that's generated by the Microsoft identity platform."
- A client-credentials request for two resources, or for a resource that isn't imported, returns `invalid_scope` with code `70011`. The [error code reference](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes) lists `700022` for a scope with more than one resource and `500011` for a resource that isn't in the tenant.
- A refresh can ask only for scopes in the grant. Microsoft's [authorization code page](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow#refresh-the-access-token) says that the scopes "must be equivalent to or a subset of the scopes requested in the original `authorization_code` request leg", and also that "Refresh tokens are valid for all permissions that your client has already received consent for."
- No regional (`WithAzureRegion`) or national-cloud authorities.
- Azure CLI 2.94.1 signs in only with `AZURE_CORE_INSTANCE_DISCOVERY=false` set in the test environment, which turns off instance discovery and authority validation. That setting stays outside the application's code. [#389](https://github.com/Azure/double/issues/389) reviews the decision.
- MSAL for Python 1.40.0 can't validate the authority through its documented options. Its documented switch, `instance_discovery=False`, which only code can set, turns off instance discovery and authority validation, as its [description of `instance_discovery`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/application.py#L769-L795) states, so Azure Double doesn't ask for it, and this is a gap. MSAL for Python validates the authority when `instance_discovery` names the authority's discovery address, such as `https://localhost:7402/common/discovery/instance`, a form its source accepts and its documentation doesn't describe ([#358](https://github.com/Azure/double/issues/358)).
- Azure Identity for Python 1.27.1, Azure Identity for JavaScript 4.14.1, Azure Identity for .NET 1.21.0 and MSAL.NET 4.93.0 can't validate Azure Double's authority. Their instance discovery for a host they don't know goes to `login.microsoftonline.com`, which answers `invalid_instance` (AADSTS50049) for Azure Double's authority, and the client refuses to sign in. When that request fails instead, as with no network, Azure Identity for Python and for JavaScript refuse too, as their [settings tests](#coverage) show. Azure Identity for .NET 1.21.0, through MSAL.NET 4.83.1, which it [depends on](https://www.nuget.org/packages/Azure.Identity/1.21.0#dependencies-body-tab), and MSAL.NET 4.93.0 go on with the authority as given without validating it ([4.83.1](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.83.1/src/client/Microsoft.Identity.Client/Instance/Discovery/InstanceDiscoveryManager.cs#L186-L215) and [4.93.0](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/Instance/Discovery/InstanceDiscoveryManager.cs#L186-L224) `FetchNetworkMetadataOrFallbackAsync`). Azure Double doesn't support a sign-in made that way. Each client's only switch around instance discovery is set in the application's code and turns off authority validation too, so Azure Double doesn't ask for it, and each client is a gap. The switch each has:
  - Azure Identity for Python 1.27.1: `disable_instance_discovery=True` on the credential. "Setting this to true will completely disable both instance discovery and authority validation" ([`client_secret.py`](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_credentials/client_secret.py#L22-L28)). It passes MSAL only a boolean ([`msal_credentials.py`](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_internal/msal_credentials.py#L37)).
  - Azure Identity for JavaScript 4.14.1: a credential option whose [description](https://learn.microsoft.com/en-us/javascript/api/@azure/identity/clientsecretcredentialoptions) says that setting it "will completely disable both instance discovery and authority validation".
  - Azure Identity for .NET: `DisableInstanceDiscovery = true` in the credential options. Its description says the same ([`DisableInstanceDiscovery`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientsecretcredentialoptions.disableinstancediscovery?view=azure-dotnet)).
  - MSAL.NET 4.93.0: `.WithInstanceDiscovery(false)` on the application builder. "Setting this to false will completely disable instance discovery and authority validation" ([`AbstractApplicationBuilder.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/AppConfig/AbstractApplicationBuilder.cs#L384-L399)). Its `WithInstanceDiscoveryMetadata` takes discovery metadata or a discovery address, but it doesn't keep validation on: the builder refuses it unless the authority is added with `validateAuthority: false` ([`Validate`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/AppConfig/AbstractApplicationBuilder.cs#L413-L432)), and its description says that "Developers take responsibility for authority validation if they use this method" ([lines 129-150](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/AppConfig/AbstractApplicationBuilder.cs#L129-L150)).
