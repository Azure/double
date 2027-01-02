# Operations

[Azure Communication Services](README.md) / Operations

Each section lists the requests of one interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of the email API.

## Management API

| Request | What it does |
|---|---|
| `POST /api/management/communication-services/resources/{name}`<br>`azure-double communication resource create` | Creates a resource with its sender addresses and two access keys.<br>Returns `endpoint`, the keys, and the connection strings. |
| `POST /api/management/communication-services/resources/{name}/grants/{principal}`<br>`azure-double communication resource grant` | Lets a user or service principal send with a Microsoft Entra token.<br>Repeating a grant changes nothing. |

The [management reference](../../management-reference.md#azure-double-communication-resource-create) lists the fields. A second `create` with the same name gets `409 ResourceExists`, a grant on a resource that doesn't exist gets `404`, and a `create` gets `409 ListenerNotRunning` when the email listener is off.

## Data plane

The listener serves each resource under the path `/{resource}`.

| Request | What it does |
|---|---|
| `POST /{resource}/emails:send` | Delivers the message.<br>Answers `202` with the operation's ID and the status `Running`.<br>`Operation-Location` holds the address of the status. |
| `GET /{resource}/emails/operations/{operationId}` | Answers `200` with the ID and the status `Succeeded`.<br>The status is `Running` while the send is still delivering. |

The [mailbox](../../mail.md) has every copy before the send answers. Each To, Cc, and Bcc recipient gets one, as [Hidden recipients](../../mail.md#hidden-recipients) describes. A reply-to address gets none.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Resource | Name | | 1 to 63 lowercase letters, digits, and hyphens,<br>without a hyphen at the start or end |
| Resource | Sender addresses | | One or more email addresses |
| Request | `api-version` | | `2025-09-01` only |
| Request | `Operation-Id` header | A new GUID | One GUID, in any letter case |
| Request | Size | | Up to 10 MB with attachments, counted as 10 × 1,024 × 1,024 bytes |
| Message | `senderAddress` | | A sender address of the resource |
| Message | `content` | | `subject`, and optionally `plainText` and `html` |
| Message | `recipients` | | `to`, and optionally `cc` and `bcc`, with 1 to 50 addresses together.<br>`to` can be an empty array. |
| Message | `replyTo`, `headers`, `attachments` | None | Kept with each copy |
| Message | `displayName`, `contentId`, `userEngagementTrackingDisabled` | | Accepted but not kept |

The recipient and size limits are the [size limits for email](https://learn.microsoft.com/en-us/azure/communication-services/concepts/service-limits#size-limits-for-email).

### Authentication

| Scheme | Accepted | Refused |
|---|---|---|
| Access key | A request signed with either of the resource's keys. | `501` for another key, or a body or URL that doesn't match the signature |
| Microsoft Entra token | A token from the local authority for a caller with a grant.<br>Audience `https://communication.azure.com` or the listener's origin. | `501` for a token that doesn't verify, or a caller without a grant |
| Neither | | `501` |

- The [authentication reference](https://learn.microsoft.com/en-us/rest/api/communication/authentication) describes the signature: HMAC-SHA256 over the method, the path and query, the date, the host, and the hash of the body.
- A token fails when its signature, issuer, audience, or lifetime on the [service clock](../../management.md#service-time) doesn't check out.
- Microsoft's [common error codes](https://learn.microsoft.com/en-us/rest/api/communication/errorcodes) give `401` and `403` for Communication Services in general, but no source gives the email service's error codes. So these refusals get `501`, as [Differences from Azure](differences.md#refused-requests) says.

### Refused requests

Each of these gets `501` with the code `NotImplemented` and a message that says what to change. None delivers anything.

| Request | Why it's refused |
|---|---|
| A sender address that the resource doesn't have | The error code isn't documented |
| A recipient that isn't an email address, or no recipient | The error code isn't documented |
| More than 50 recipients, or more than 10 MB | The limits are documented, but not the answer |
| A missing required field, such as `recipients.to`, or a field of the wrong type | The error code isn't documented |
| A property that the specification doesn't define | So that a test never passes because it was ignored |
| An `Operation-Id` that was already sent, or that isn't one GUID | The error code isn't documented |
| A status read for an unknown operation ID | The error code isn't documented |
| A resource that doesn't exist | It has no address in Azure |
| No `api-version`, or another version | Only `2025-09-01` is served |

## Microsoft Entra sign-in

The instance's [Microsoft Entra ID](../entra/README.md) authority serves these requests, outside the email listener.

| Operation | Request | What the client does with it |
|---|---|---|
| [`token`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) | `POST /{tenant}/oauth2/v2.0/token` | Gets a token for the resource |
| [`instance discovery`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientsecretcredentialoptions.disableinstancediscovery) | `GET /common/discovery/instance` | Validates the authority |
