# Communication Services email data plane

How the Communication Services email service handles requests, and its answers that no run has compared with Azure. Users read [Azure Communication Services](../../docs/services/communication-services/README.md); this page is for changing the code.

## How the service reads requests

- The crate declares its own opt-in listener, `communicationEmail`. Each resource is a path on it, and the management API creates resources. Their keys come from the operating system's random source.
- The service finds the resource first, then checks the credential, then the `api-version`, and then the message. `authentication.rs` checks the signature with both keys, and otherwise hands a bearer token to the check that other services share.
- A token's caller needs a grant on the resource for the object ID in its `oid` claim.
- `email.rs` refuses every property that the specification doesn't define, by name, so that a test never passes because the service ignored something. A property that's `null` counts as not set.
- A send records its operation ID before it delivers, so two sends with one ID can't both deliver. Until the mailbox has the message, a status read answers `Running`. When the mailbox refuses the message, the record is removed and the ID can be sent again.
- The mailbox keeps no display name, `contentId`, or engagement tracking setting, so the service checks their types and drops them.

## Answers not checked against Azure

No scenario has run against an Azure Communication Services resource. Microsoft's [common error codes](https://learn.microsoft.com/en-us/rest/api/communication/errorcodes) give a status for Communication Services in general: `400` or `422` for a bad request, `401` for a credential that fails, `403` for a missing permission, and `404` for something that doesn't exist. They don't name the email service or its error codes, and the specification gives only the form of an error. So the service answers `501 NotImplemented`, or makes its own choice where the list says so. [#1404](https://github.com/Azure/double/issues/1404) tracks checking them, and each is a candidate for a case in [pack.json](../../tests/acceptance/communication-services/pack.json).

- **Refused credentials.** The general statuses are `401` and `403`. A wrong key, a missing credential, a token that doesn't verify, and a caller without a grant all get `501`.
- **Token audience.** The service accepts `https://communication.azure.com`, with or without a final `/`, and the listener's own origin.
- **Signed date.** The service checks that `x-ms-date` is signed, not how old it is.
- **Unknown sender address, bad recipient, or no recipient.** Each gets `501`, and nothing is delivered.
- **Malformed messages.** A missing required field, which includes `recipients.to`, a field of the wrong type, or an unknown property gets `501` with the field to fix.
- **Size limits.** More than 50 recipients or 10 MB gets `501`. The service counts the bytes of the request, and takes 10 MB as 10 × 1,024 × 1,024 bytes. Microsoft's [service limits](https://learn.microsoft.com/en-us/azure/communication-services/concepts/service-limits#size-limits-for-email) don't say which megabyte they mean.
- **Repeated operation ID.** The second send gets `501` and delivers nothing. The letter case of the ID doesn't matter.
- **Bad operation ID.** An `Operation-Id` that isn't one GUID gets `501`, and so does a status read for an unknown one.
- **Statuses.** The send answers `Running`, and each read after it answers `Succeeded`. No answer has a `retry-after` header, which the specification declares on both answers.
- **Unsupported `api-version`.** Another version, or none, gets `501`.
