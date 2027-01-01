# Microsoft Entra ID authority

How the authority keeps its state, generates signing keys, and reads the directory, and which answers no run has compared with Azure. Users read [Microsoft Entra ID authority](../../docs/services/entra/README.md); this page is for changing the code.

## State and signing keys

- Signing keys, codes, refresh records, and browser sessions stay in provider memory, isolated by tenant. Restarting discards them.
- Each tenant gets its own 2,048-bit RSA signing key the first time a request signs a token or publishes the tenant's keys. Generating a key takes tens of milliseconds.
- The authority generates one key ahead on a background thread and gives it to the next tenant that needs one. Each tenant that takes the waiting key starts the next one. A request never waits for that thread: a tenant whose first request comes before a key is ready generates its own key during that request.
- `azure-double start` starts generating the first key when it brings up the authority's listener. A command that serves no authority, such as `azure-double --help` or `azure-double portal start`, generates no key. In an embedded host that calls the provider itself, `Entra::prepare_signing_key` starts generating the first key.
- Dropping the authority waits for a spare key that is still being generated, and for each key-generating thread to exit, so none outlives the authority.
- An embedded host drops the authority when it drops its `Entra`. `azure-double start` drops it when it stops, unless a provider call still holds the authority when the one-second shutdown limit expires: the process then exits without dropping the authority or waiting for the key.

## Time

Credential dates, grant expiry, token times, and error timestamps follow the instance's [service time](../../docs/management.md#service-time), the one clock Microsoft Graph and the other providers read. `Entra::with_clock` takes that shared `ServiceClock`. `Entra::new` gives the authority its own clock that follows host time.

## Directory reads

The provider reads one immutable tenant snapshot per request through `DirectoryRead` and `TenantRead`. Directory updates affect the next request without a restart. Tenant IDs, verified domains, and principal names use the shared store's case-insensitive lookups.

## Client internals behind the design

- MSAL for Python 1.40.0 validates an authority whose host isn't on its [list of well-known hosts](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L21-L35) by sending instance discovery ([`Authority._initialize_entra_authority`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L150-L195)). It builds the request's `authorization_endpoint` without the port, such as `https://localhost/{tenant}/oauth2/v2.0/authorize`, so instance discovery accepts the host with or without its port. Azure CLI 2.94.1 uses MSAL for Python 1.39.0, which builds the address the same way.
- The Azure CLI reads `core.instance_discovery` as a boolean and passes it to MSAL for Python. Azure Identity for Python passes MSAL only a boolean too ([`msal_credentials.py`](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_internal/msal_credentials.py#L37)).
- `client_info` carries the home account identifiers that MSAL.NET's [`ClientInfo`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/Internal/ClientInfo.cs) parses and its [`AccountId`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/c34d5b49f88808479661267d142ae3ff02d6027f/src/client/Microsoft.Identity.Client/AccountId.cs) describes. [Microsoft.Identity.Web reads it](https://github.com/AzureAD/microsoft-identity-web/blob/9c5066ed6c05c352295afbcf45d9c45472f82d5a/src/Microsoft.Identity.Web.TokenAcquisition/AspNetCore/TokenAcquisition-AspnetCore.cs#L171) from a form_post before it redeems the code.
- Refused response types that contain `token` or `id_token` default to the fragment under [OAuth 2.0 Multiple Response Types](https://openid.net/specs/oauth-v2-multiple-response-types-1_0.html#ResponseModes), which the authority doesn't implement, so they stay on its origin outside `form_post`. Another refused value, such as `none`, returns in the query.
- MSAL for Python 1.40.0's `acquire_token_by_auth_code_flow` checks a refusal's `state` and returns its `error` and `error_description` to the application ([`obtain_token_by_auth_code_flow`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/oauth2cli/oauth2.py#L609-L638)).
- MSAL.NET takes the account username from `preferred_username`, and Microsoft.Identity.Web names the signed-in user from it.
- MSAL.NET 4.90 signs RS256 with the SHA-1 `x5t` for a generic OpenID Connect authority or when the key can't sign with PSS, and writes `nbf` and `exp` as strings of digits. MSAL for Python 1.39.0 sends no `nbf`, writes fractional `iat` and `exp`, and pads thumbprints with `=`.
- MSAL sends a client capabilities `claims` object whenever an application sets client capabilities, and Azure.Identity sets `CP1` when a caller enables continuous access evaluation. MSAL for Node.js adds an `id_token` member that requests `signin_state`, `login_hint`, and `tenant_region_sub_scope` with `{"essential":false}`.
- Microsoft.IdentityModel's `AadIssuerValidator` [reads the token version from its issuer](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L477-L488) and [drops `/v2.0` from the authority](https://github.com/AzureAD/azure-activedirectory-identitymodel-extensions-for-dotnet/blob/5441bd5b2272182129a4c8cce0faf8771ae5ac3f/src/Microsoft.IdentityModel.Validators/AadIssuerValidator/AadIssuerValidator.cs#L362-L368) to read the v1.0 metadata.

## Answers not checked against Azure

No run has compared these answers with Azure. Each is inferred from Microsoft's documentation or a client's source.

- Which refusals return to the redirect URI, such as a refused claims challenge or a missing grant.
- The link from a guest object to its home account through `mail`.
- `client_info` naming a guest's home account, from [MSAL's multi-tenant account model](https://github.com/AzureAD/microsoft-authentication-library-for-js/blob/dev/lib/msal-common/docs/multi-tenant-accounts.md).
- How the authorize endpoint delivers code `50020`.
- Code `50059` for client credentials at an alias.
- Acceptance of RS256 assertions.

The open validations under [Not implemented](../../docs/services/entra/clients.md#not-implemented) track the rest.
