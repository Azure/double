# App Configuration data plane

How the App Configuration store handles requests, and its answers that no run has compared with Azure. Users read [Azure App Configuration](../../docs/services/app-configuration/README.md); this page is for changing the code.

## How the store reads requests

- A connection-string request signs `METHOD`, its path and query, and the values of its signed headers with the store's secret. The signed headers must include `host`, `x-ms-content-sha256`, and `date` or `x-ms-date`, and `x-ms-content-sha256` must hold the base64 SHA-256 of the body.
- A failed signature answers `401` with `WWW-Authenticate: HMAC-SHA256 error="invalid_token" error_description="<reason>", Bearer`. The reason is one that [HMAC authentication](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-hmac) gives: a missing parameter, `Invalid Credential` for a key that isn't the store's, a required header that isn't signed, a signed header that isn't sent, `Invalid access token date`, or `Invalid Signature` for a wrong secret or body hash.
- A failed bearer token answers `401` with `WWW-Authenticate: HMAC-SHA256, Bearer error="invalid_token", error_description="Authorization token failed validation"`.
- The bearer check is the one that Resource Manager, Microsoft Graph, and Azure DevOps share. It checks the signature, issuer, audience, and lifetime on the service clock.
- `Azure.Data.AppConfiguration` 1.11.2 asks for `https://appconfig.azure.com/.default` on a host outside `azconfig.io` and `appconfig.io`, such as `localhost`.
- The access key's `Id` and 32-byte `Secret` come from the operating system's random source when the store is created.
- `ConfigurationClient` appends each operation's path and each page's next link to the path-style store endpoint, so the released client reaches the store unchanged.
- An `after` token holds the store and the place in the list where the page before it ended. The next page starts after that item, even when it has since been deleted. The store doesn't check that it gave the token out, and a token used with other filters continues from the same place. A token from the other of `GET /kv` and `GET /revisions` answers `400`.
- Some clients, such as the .NET one, turn a `.` or `..` key into another path before they send the request, so the store never sees the key and answers for that other path.

## Answers not checked against Azure

No scenario has run against an Azure store. These answers follow Microsoft's documentation where it says something, and are otherwise Azure Double's own choice. [#1117](https://github.com/Azure/double/issues/1117) tracks checking them, and each is a candidate for a case in [pack.json](../../tests/acceptance/app-configuration/pack.json).

- **Token audience.** Microsoft documents [`https://appconfig.azure.com`](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-enable-rbac#app-configuration-audience) for the global cloud. The store also accepts the listener's own origin as the audience, and no documentation says that Azure accepts a store's endpoint.
- **Empty `404` and `412` answers.** The [key-value](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value) and [lock](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-locks) pages show only the status line of each. The store sends no body, and Azure might send one.
- **Empty `403` answer.** The [authorization page](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authorization-azure-ad) shows only the status line. The store sends no body and no `WWW-Authenticate` header.
- **Token of a deleted caller.** No page says what the store answers to an unexpired token whose user or service principal has been deleted. The store answers `401`, as Azure Double's Key Vault does.
- **Paging token of another store.** No page says what Azure answers. The store answers `400`.
- **Weak ETags.** The key-value page refers to HTTP for `If-Match` and `If-None-Match`, so the store compares weak ETags as [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110#section-13.1.1) says.
- **Quoted wildcard.** Microsoft's page sends the wildcard in quotes, as [`If-Match: "*"` and `If-None-Match: "*"`](https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-key-value#set-key-conditionally). RFC 9110 has the wildcard bare, and reads `"*"` as an ordinary ETag. The store follows Microsoft's page: `"*"` alone means the same as `*`, for reads, writes, deletes, and locks.
- **Malformed conditions.** No page says what Azure answers to an `If-Match` or `If-None-Match` that is neither the wildcard nor a list of quoted ETags, such as an ETag without quotes or one with a space, a tab, or a control character between them. The store answers `400`, because [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110.html#name-etag) allows none of those characters in an ETag.
- **Failed condition on a locked key-value.** The key-value page refers to [RFC 2616](https://www.w3.org/Protocols/rfc2616/rfc2616-sec14.html) for both headers, which says to ignore them when the request would fail anyway. So the store answers a write or delete of a locked key-value with `409`, where a failed condition alone gets `412`.
- **Key names.** [Keys and values](https://learn.microsoft.com/en-us/azure/azure-app-configuration/concept-key-value#keys) says that a key can't contain `%` and can't be `.` or `..`, and doesn't say what Azure answers. The store answers `400`.
- **Repeated locks.** No page says what a lock of a locked key-value, or an unlock of an unlocked one, changes. The store treats each as a change: the key-value gets a new ETag, a new last-modified time, and a new revision.
- **Empty key filter.** No page says what `key=` with no text matches. The store lists nothing.
- **Request bodies.** No page says what Azure answers to a tag whose value is `null`, or to a write whose `Content-Type` isn't JSON. The store keeps the `null`, and doesn't check the `Content-Type`.
