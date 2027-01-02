# Coverage

[Microsoft Entra ID authority](README.md) / Coverage

Every endpoint and token grant of the Microsoft Entra ID authority, in the order of [Operations](operations.md). Microsoft Entra ID has no specification that the [service registry](../services.yaml) pins, so `cargo xtask pages` renders these tables from [coverage.yaml](coverage.yaml).

The tables are kept by hand from the linked Microsoft Learn pages. They hold every route Azure Double serves, every endpoint saved from Microsoft Entra ID's v2.0 discovery document in [discovery.json](discovery.json), and selected endpoints from those pages that Azure Double doesn't serve.

[`cargo xtask coverage --check`](../../xtask.md#cargo-xtask-coverage) compares them with the routes and with the saved endpoints. It can't tell whether another endpoint is missing. [Status labels](#status-labels) explains each status.

## Endpoints

Each `/organizations/` route in this table also answers with `common` in place of `organizations`. The `consumers` alias of a served tenant route returns `unsupported_operation`, because the directory holds no personal accounts.

<!-- table:routes:start -->
| Method and path | Summary | Status | Details |
| --- | --- | --- | --- |
| `GET /{tenant}/v2.0/.well-known/openid-configuration` | Returns the tenant's v2.0 issuer and local endpoints. | served | [Details](coverage.yaml#L27) |
| `GET /{tenant}/discovery/v2.0/keys` | Returns the tenant's active RSA public key. | served | [Details](coverage.yaml#L32) |
| `GET /organizations/v2.0/.well-known/openid-configuration` | Returns tenant-independent metadata with the `{tenantid}` issuer template. | served | [Details](coverage.yaml#L37) |
| `GET /organizations/discovery/v2.0/keys` | Returns every imported tenant's signing key with its issuer. | served | [Details](coverage.yaml#L42) |
| `GET /{tenant}/oauth2/v2.0/authorize` | Checks the request and shows sign-in controls unless a session exists. | served | [Details](coverage.yaml#L47) |
| `POST /{tenant}/oauth2/v2.0/authorize` | Signs in the member or guest and returns a code. | served | [Details](coverage.yaml#L52) |
| `POST /{tenant}/oauth2/v2.0/token` | Serves the authorization code, refresh token and client credentials grants. | served | [Details](coverage.yaml#L57) |
| `GET /{tenant}/oauth2/v2.0/logout` | Ends the local session and returns to a registered callback. | served | [Details](coverage.yaml#L62) |
| `GET` and `POST /organizations/oauth2/v2.0/authorize` | Signs the member in at the home tenant of the sign-in name's domain. | served | [Details](coverage.yaml#L67) |
| `POST /organizations/oauth2/v2.0/token` | Redeems a code or refresh token at the user's home tenant. | served | [Details](coverage.yaml#L72) |
| `GET /organizations/oauth2/v2.0/logout` | Ends the local session in whichever tenant it signed in. | served | [Details](coverage.yaml#L77) |
| `GET /common/discovery/instance` | Answers instance discovery for this authority or `login.microsoftonline.com`. | served | [Details](coverage.yaml#L82) |
| <a id="v1-discovery"></a>`GET /{tenant}/.well-known/openid-configuration` | Returns v1.0 metadata, issuer `https://sts.windows.net/{tenant-id}/` by default. | served | [Details](coverage.yaml#L87) |
| `GET /{tenant}/discovery/keys` | Returns the same RSA public key as the v2.0 keys route. | served | [Details](coverage.yaml#L93) |
| `GET` and `POST /{tenant}/oauth2/authorize`, `POST /{tenant}/oauth2/token` | Returns `unsupported_operation`; clients use the v2.0 endpoints. | ❌ | [Details](coverage.yaml#L98) |
| `POST /{tenant}/oauth2/v2.0/devicecode` | Starts the device code flow. | ❌ | [Details](coverage.yaml#L106) |
| `GET /{tenant}/v2.0/adminconsent`, `GET /{tenant}/adminconsent` | Asks an administrator to consent to an application's permissions. | ❌ | [Details](coverage.yaml#L112) |
| `GET /{tenant}/saml2` | Signs a user in or out with SAML 2.0. | ❌ | [Details](coverage.yaml#L121) |
| `GET /{tenant}/wsfed` | Signs a user in with WS-Federation. | ❌ | [Details](coverage.yaml#L127) |
| `GET /{tenant}/FederationMetadata/2007-06/FederationMetadata.xml` | Returns the tenant's SAML and WS-Federation metadata. | ❌ | [Details](coverage.yaml#L133) |
| `GET /oidc/userinfo`, `POST /oidc/userinfo` | Returns claims about the signed-in user, on the Microsoft Graph host. | ❌ | [Details](coverage.yaml#L139) |
| `POST /{tenant}/kerberos` | Carries Kerberos messages to Microsoft Entra Kerberos. | ❌ | [Details](coverage.yaml#L148) |
<!-- table:routes:end -->

## Token grants

This table lists the `grant_type` values that Microsoft Learn describes for `POST /{tenant}/oauth2/v2.0/token`.

<!-- table:grants:start -->
| Grant type | Summary | Status | Details |
| --- | --- | --- | --- |
| `authorization_code` | Redeems a code from the sign-in page. | ✅ | [Details](coverage.yaml#L157) |
| `refresh_token` | Returns new tokens for a signed-in user. | ✅ | [Details](coverage.yaml#L162) |
| `client_credentials` | Returns an application token, at a tenant-specific endpoint only. | ✅ | [Details](coverage.yaml#L167) |
| `urn:ietf:params:oauth:grant-type:jwt-bearer` | Exchanges a user's token for another API's token (on-behalf-of). | ❌ | [Details](coverage.yaml#L172) |
| `urn:ietf:params:oauth:grant-type:device_code` | Polls for the result of the device code flow. | ❌ | [Details](coverage.yaml#L177) |
| `urn:ietf:params:oauth:grant-type:saml2-bearer` | Exchanges a SAML assertion for a token. | ❌ | [Details](coverage.yaml#L182) |
| `password` | Signs a user in with the application's copy of the password. | ❌ | [Details](coverage.yaml#L187) |
<!-- table:grants:end -->

## Status labels

Each row's details in [coverage.yaml](coverage.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| served | The authority serves the route. |
| ✅ | Works, and was tested. |
| ❌ | Doesn't work with Azure Double. |
<!-- table:statuses:end -->
