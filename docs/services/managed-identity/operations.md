# Operations

[Managed Identities for Azure Resources](README.md) / Operations

What the managed identity listener answers on each token endpoint, its settings, and the requests and startup options it refuses.

## Token endpoints

| Endpoint | Path | Answer to a request that passes the checks |
|---|---|---|
| Azure Instance Metadata Service (IMDS) | `/metadata/identity/oauth2/token` | `501` with the JSON error code `NotImplemented` |
| App Service | `/MSI/token` | `501` with the JSON error code `NotImplemented` |

The listener serves plain HTTP at its origin. [Fault rules](../../management.md#fault-rules) and the [request log](../../management.md#request-log) name it `managedIdentity`. Every other path on the listener also gets `501`.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Listener | `--managed-identity-origin` | None; no listener runs | `http://<address>` or `http://<address>:<port>`, with no path |
| Listener | Address | None | An IPv4 loopback address, such as `127.0.0.1`<br>`169.254.169.254`, when a local interface has it |
| Listener | Port | `80` | Any; `0` lets the operating system choose |
| App Service | `--managed-identity-header` | 32 random hexadecimal digits, new at each start | Printable ASCII without spaces |

### Refused requests

| Request | Answer | Request log `answeredBy` |
|---|---|---|
| IMDS request whose `Metadata` header isn't `true`, in lowercase | `400` with the error `bad_request_102` | `metadata-header` |
| App Service request with a missing or wrong `X-IDENTITY-HEADER` | `403` with an empty body | `identity-header` |
| Request that matches a fault rule | The rule's answer, before the secret check | `fault:<rule name>` |

The `400` is the answer the [IMDS HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) documents. The [App Service REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) gives no error response, and App Service on Linux in West US 3 answered `403` with an empty body.

### Refused startup options

| Option | Exit status |
|---|---|
| An origin that isn't `http://` with a loopback address or `169.254.169.254` | `2` |
| `--managed-identity-header` with an empty value, a space, a tab, or non-ASCII | `2` |
| `--managed-identity-header` without `--managed-identity-origin` | `2` |
| An origin port that another listener's port option also chooses | `2` |
| `169.254.169.254` when no local network interface has it | `1` |
| An origin port that another program uses | `1` |

## Resource Manager

Azure Double serves no `Microsoft.ManagedIdentity` operation through Azure Resource Manager. [Coverage](coverage.md) lists them.
