# Microsoft Entra ID authority

The Microsoft Entra ID authority provider serves the v2.0 OpenID Connect discovery, authorization, token, signing-key, and sign-out endpoints on the local authority listener. It supports the authorization-code, refresh-token, and client-credentials response envelopes needed by the locked authority scenarios.

Discovery is available at `/{tenant}/v2.0/.well-known/openid-configuration`. The document advertises only local endpoints, including `jwks_uri` at `/{tenant}/discovery/v2.0/keys`.

The authorization endpoint accepts the documented OAuth 2.0 query parameters and redirects to the callback with `code` and the caller's `state`. The token endpoint accepts authorization-code and refresh-token form requests. Authorization codes bind to the client, callback, and RFC 7636 S256 code challenge; redemption rejects a different verifier before issuing tokens.
