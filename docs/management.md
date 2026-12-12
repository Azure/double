# Manage Azure Double

A running Azure Double holds data that a test needs to control: the tenants and users that sign in, and the faults that a client should run into. The *management API* is the one way to read and change that data. It's a set of HTTP routes on the portal listener under `/api/management`. The `azure-double` command line and the portal send the same requests to the same routes, so whatever a person does in the portal, a script or an agent can do from the command line or over HTTP, and the reverse.

Each management operation is declared once, in the provider that owns the data. That one declaration produces:

- the HTTP route, such as `PUT /api/management/faults/{name}`;
- the command, such as `azure-double fault set`, with one option for each input field;
- an entry in the listing at `GET /api/management`, from which the portal builds a form that sends the same request as the command;
- an entry in the [management reference](management-reference.md), which lists every operation with its route, command, and fields.

## Use the management API

Start Azure Double with `azure-double start`, or only the portal with `azure-double portal start`. Then run a management command from another terminal. Every command reads or changes the running instance at `http://127.0.0.1:7400/` unless `--portal <url>` names another loopback address.

```console
$ azure-double fault set --name users --path /v1.0/users --count 4 --retry-after 1
name        users
host        graph
path        /v1.0/users
count       4
remaining   4
retryAfter  1
etag        "1"
$ azure-double fault list
NAME   HOST   PATH         COUNT  REMAINING  RETRY-AFTER  ETAG
users  graph  /v1.0/users  4      4          1            "1"
```

`azure-double --help` lists every management command, and `azure-double <command> --help` lists a command's options and the request it sends. `azure-double management reference` prints the reference for this build, and `azure-double management reference --output json` prints the listing that `GET /api/management` returns.

Each command prints text for a person by default. With `--output json`, it prints the API's JSON response unchanged, so an agent reads the same data from the command as from the route. A command exits with status `0` when it succeeds, `1` when Azure Double refuses the request or isn't answering, and `2` when the command line is wrong.

The same change over HTTP:

```shell
curl -X PUT http://127.0.0.1:7400/api/management/faults/users \
  -H "Content-Type: application/json" \
  -d '{"path":"/v1.0/users","count":4,"retryAfter":1}'
```

A path field, such as `name`, goes in the path. Every other field goes in a JSON object in the body. A `DELETE` sends `{}` when it has no body fields.

### Versions and If-Match

Every item that a management operation returns has an *etag*: a version number in double quotes, such as `"3"`. The API sends it in the item's `etag` field and, for a single item, in the `ETag` response header. A change to an existing item must send the version it read, in an `If-Match: "3"` header or with `--if-match 3`. If the item changed after that read, the change fails with `412 PreconditionFailed` and changes nothing, so two people or two agents never overwrite each other's work without seeing it. The error names the current version; read the item again, check it, and retry with that version.

A create sends no `If-Match`. If the item already exists, the request fails with `428 VersionRequired`, which names the version to send. Azure Double takes no lock: each change is checked and applied in one step.

### Errors

Every error is JSON in the form `{"error":{"code":"...","message":"..."}}`, and the command prints it as `Code: message` on standard error. The message says what failed, why, and what to do, such as the command to run or the field to change:

```console
$ azure-double fault set --name x --path v1.0/users --count 1 --retry-after 1
InvalidInput: The path 'v1.0/users' must start with '/', such as /v1.0/users or /v1.0/users/*/memberOf.
```

### Who can call it

The management API changes data on this machine, and any web page open in a browser can send requests to a loopback port. So the server checks every request before it runs an operation:

- The request must be addressed to `127.0.0.1`, `localhost`, or `[::1]`. This refuses *DNS rebinding*, in which a page points its own host name at this machine.
- A change must come from the portal's own page or from a program that isn't a browser. Browsers name the sending page in the `Origin` and `Sec-Fetch-Site` headers, and the server refuses a change from any other page.
- A change must send its body as `Content-Type: application/json`. Before a page on another origin can send JSON, the browser asks the server for permission, a *CORS preflight*, and the server never grants it.

Every listener binds only `127.0.0.1`, so programs on other machines can't reach the API.

## Declare management operations in a provider

A provider declares its operations in `Provider::management` and runs them in `Provider::manage`, both in the [`azure-double-provider`](../crates/azure-double-provider/src/management.rs) crate. `management` returns one `Operation` for each operation:

| Field | Meaning |
|---|---|
| `id` | Names the operation. `manage` receives it as `call.operation`. |
| `summary` | One sentence for the help, the reference, and the portal. |
| `noun`, `verb` | The command, such as `fault` and `set` for `azure-double fault set`. A noun may have two words, such as `tenant resource`. |
| `method`, `path` | The request. The path is relative to `/api/management`, such as `/faults/{name}`. A `{name}` segment takes the input field of that name. |
| `input` | The input fields. Each `Field` has a name, a kind, whether it's required, and a summary. |
| `output` | `Output::Item(fields)`, `Output::List(fields)`, or `Output::Nothing`. |

A field's kind is `Kind::Text`, `Kind::Integer`, `Kind::Boolean`, `Kind::Document`, or `Kind::Pairs`. A document is a JSON object, such as a whole tenant. The command reads it from a file, from inline JSON when the option's value starts with `{`, or from standard input when the value is `-`. *Pairs* are names with text values, such as HTTP headers. The API takes them as a JSON object whose values are strings, and the command takes each one as `name=value` and lets the option repeat, as in `--header x-ms-a=1 --header x-ms-b=2`. The listing at `GET /api/management` names these kinds `string`, `integer`, `boolean`, `object`, and `object`, the JSON types they accept.

Before `manage` runs, the server checks the input against the declaration: it refuses a missing required field, a field of the wrong kind, and a field the operation doesn't declare. `manage` returns a `Reply` or a `ManagementError`. `ManagementError::invalid_input`, `not_found`, and `stale` build the common errors; `stale` writes the `412` and `428` messages from the version the caller sent and the current one. A provider keeps its data in an `azure-double-state` `Store`, whose conditional writes give each item its version.

Azure Double reads every declaration when it starts. It refuses to start, and names the operation and the problem, when a declaration breaks one of these rules:

- No two operations share a command or a request, and no command starts with another one.
- A noun doesn't start with a built-in command, such as `start` or `portal`.
- Each `{name}` in a path is a required `Kind::Text` input field.
- A `GET` sends no body, so every input field of a `GET` operation is in its path.
- No input field takes the option of a common one, such as `--portal` or `--if-match`, and no output field is named `etag`, which Azure Double adds itself.
- No provider declares a portal route under `/api/management`. The [example provider](../crates/azure-double-provider-example/src/manage.rs) declares five operations, and its [tests](../crates/azure-double-provider-example/tests/management.rs) check every operation through both the API and the command line.

After you add or change an operation, regenerate the reference with `UPDATE_REFERENCE=1 cargo test --locked -p azure-double --test management reference_page`, and commit [management-reference.md](management-reference.md). The [contribution guide](../CONTRIBUTING.md#build-and-check-the-rust-workspace) also lists the command for the example provider's reference.

## Tenants

The Microsoft Entra directory, the tenants with their users, groups, applications, and service principals, lives in the `azure-double-directory` crate. One `Directory` serves every provider that reads it: [main.rs](../crates/azure-double/src/main.rs) creates it once and gives each such provider an `Arc<Directory>` clone. A provider takes one `Arc<Tenant>` per request with `Directory::tenant(id)` or `Directory::tenant_by_domain(name)`, so the request sees one consistent version of the tenant.

`azure-double tenant import --document tenant.json` creates a tenant from a *tenant document*, and `POST /api/management/tenants` with the body `{"document": {...}}` does the same. When the command exits with status `0`, or the request returns `200`, the tenant is stored, and every later read of the directory sees it. To replace a tenant, send the version you read with `--if-match`.

A tenant document is a JSON object with up to seven keys. Each holds resources in the shape that Microsoft Graph v1.0 publishes for that resource type, with the IDs you choose:

| Key | Holds |
|---|---|
| `organization` | One [organization](https://learn.microsoft.com/en-us/graph/api/resources/organization). Its `id` is the tenant ID, and its `verifiedDomains` are the domains users sign in with. Required. |
| `users` | [Users](https://learn.microsoft.com/en-us/graph/api/resources/user), members and guests. |
| `groups` | [Groups](https://learn.microsoft.com/en-us/graph/api/resources/group). |
| `applications` | [Applications](https://learn.microsoft.com/en-us/graph/api/resources/application), the app registrations. |
| `servicePrincipals` | [Service principals](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal), each application's identity in the tenant. |
| `appRoleAssignments` | [App role assignments](https://learn.microsoft.com/en-us/graph/api/resources/approleassignment), which give a user, group, or service principal an app role. |
| `oauth2PermissionGrants` | [Delegated permission grants](https://learn.microsoft.com/en-us/graph/api/resources/oauth2permissiongrant), the consent for a client to call an API for users. |

A document also holds a few values that Microsoft Graph accepts when it creates a resource but never returns:

- A user's `passwordProfile.password` and an application's `passwordCredentials[].secretText`. Azure Double keeps them to check a sign-in.
- A group's `members@odata.bind`: a list of `https://graph.microsoft.com/v1.0/directoryObjects/<id>` addresses of its users, groups, and service principals. A group may contain another group.
- A guest's home tenant, in the annotation `@azureDouble.homeTenantId`, because no Microsoft Graph v1.0 user property holds it.

An application's `keyCredentials[].key` takes a public certificate, as PEM text or as base64 of its DER bytes. Azure Double stores base64 DER, and fills `customKeyIdentifier` with the certificate's SHA-1 thumbprint when the document leaves it out. It refuses a private key. Each credential needs its own `keyId`. Azure Double never chooses an ID, so the same document always makes the same directory. An application keeps its `web.redirectUris`, `spa.redirectUris`, and `publicClient.redirectUris` as the document gives them.

An application's `federatedIdentityCredentials` hold up to 20 [federated identity credentials](https://learn.microsoft.com/en-us/graph/api/resources/federatedidentitycredential), following the [limits Microsoft Entra publishes](https://learn.microsoft.com/en-us/entra/workload-id/workload-identity-federation-considerations):

- `id`: a GUID, required, because Azure Double never chooses one.
- `name`: 3 to 120 characters, starting with a letter or a digit, then only letters, digits, hyphens, and underscores. Each name is unique within the application.
- `issuer` and `subject`: required, at most 600 characters each. Each issuer and subject pair is unique within the application.
- `audiences`: exactly one audience of at most 600 characters, normally `api://AzureADTokenExchange`.
- `description`: optional, at most 600 characters.

A document that breaks one of these rules is refused with `400 InvalidInput` and a message that names the field. Microsoft Graph v1.0 reads federated identity credentials from the application's [relationship of that name](https://learn.microsoft.com/en-us/graph/api/resources/application), `/applications/{id}/federatedIdentityCredentials`, not from the application itself, so an application's `resource` form leaves them out and its `document` form keeps them. Azure Double stores the credentials; the token endpoint doesn't yet accept a federated `client_assertion`, so a workload identity federation sign-in still fails.

Each resource reads back in two forms. `resource` is the resource as Microsoft Graph returns it, without the values in the list above. `document` is the resource as a tenant document holds it, with those values, so a document read back with `tenant show` or edited from `document` imports the same tenant. Tenant documents hold test credentials only: never put a real password or secret in one.

`azure-double tenant resource list --tenant <id> --collection <key>` lists one kind of resource, such as `users`. `tenant resource show`, `set`, and `delete` also take `--id <id>` and read or change one resource at a time. `azure-double tenant show --tenant <id>` prints the whole tenant as a tenant document. A resource that another resource refers to, such as a user in a group, can't be deleted until the reference is removed.

## Fault rules

A *fault rule* makes Azure Double answer chosen requests with an error before any provider sees them, so a test can check how a client copes. Every instance has fault rules; no provider declares them. A rule names:

- the listener whose requests it answers, with `--host`: `portal`, `resourceManager`, `authority`, `graph`, or `keyVault`, the names `azure-double start` prints for its endpoints. Without `--host`, the rule answers Microsoft Graph.
- the requests it answers, with `--path`, and optionally `--method` and `--principal`;
- the answer, with `--status`, `--body`, `--header`, and `--retry-after`;
- how many matching requests it answers, with `--count`.

A rule matches the listener a request arrives on, not how it arrives, so it answers over plain HTTP and over HTTPS alike. On the portal listener, a rule never answers the management API under `/api/management`, so a rule can always be changed or deleted; `fault set` refuses such a path.

### Throttle Microsoft Graph

Without `--status` and `--body`, a rule answers with `429 Too Many Requests`, the status Microsoft Graph sends when it [throttles](https://learn.microsoft.com/en-us/graph/throttling) a client:

```console
$ azure-double fault set --name users --path /v1.0/users --count 4 --retry-after 1
```

The next 4 requests to `/v1.0/users` on the Microsoft Graph listener get the throttling response. Then requests reach the Microsoft Graph routes again. The response has `Retry-After: 1` and the body from the [sample response](https://learn.microsoft.com/en-us/graph/throttling#sample-response) in Microsoft Graph's throttling guidance, with the time of the response in `date` and a new `request-id`:

```json
{"error":{"code":"TooManyRequests","innerError":{"code":"429","date":"2026-12-12T03:38:40","message":"Please retry after","request-id":"ff4f5eab-a09e-42b4-83c7-2489bca01337","status":"429"},"message":"Please retry again later."}}
```

Without `--retry-after`, the response has no `Retry-After` header. The same guidance tells a client what to do then: "If no `Retry-After` header is provided by the response, we recommend implementing an exponential backoff retry policy."

A released client retries a throttled request on its own. The Microsoft Graph SDK for .NET builds on Kiota's HTTP library, whose retry handler in [version 1.17.1](https://github.com/microsoft/kiota-dotnet/blob/273e23072904ded60e22a434013475975d80049a/src/http/httpClient/Middleware/Options/RetryHandlerOption.cs#L17) retries a `429` up to 3 times and waits for the `Retry-After` time between tries. A rule with `--count 3` therefore tests that the client absorbs throttling, and `--count 4` tests what the caller sees when it doesn't.

### Answer with any error

`--status` takes any error status from 400 to 599, and `--body` the JSON object to answer with: a file, inline JSON that starts with `{`, or `-` for standard input. `--header name=value` adds a header and repeats for more than one:

```console
$ azure-double fault set --name arm-busy --host resourceManager --path '/subscriptions/*/resourceGroups' --status 503 --body '{"error":{"code":"ServiceUnavailable","message":"The service is unavailable."}}' --header x-ms-failurecause=client:rate-limiting --retry-after 5 --count 2
```

The next 2 requests for the resource groups of any subscription on the Resource Manager listener get this answer, whatever their query string:

```http
HTTP/1.1 503 Service Unavailable
content-type: application/json
retry-after: 5
x-ms-failurecause: client:rate-limiting

{"error":{"code":"ServiceUnavailable","message":"The service is unavailable."}}
```

Azure Resource Manager's [resource provider contract](https://github.com/Azure/azure-resource-manager-rpc/blob/8231d7df51aec87e6ccb5bcc04478136758b0a4c/v1.0/common-api-details.md#error-response-content) requires an error's `code` and `message` under `error`, and describes the [`x-ms-failurecause` header](https://github.com/Azure/azure-resource-manager-rpc/blob/8231d7df51aec87e6ccb5bcc04478136758b0a4c/v1.0/common-api-details.md#x-ms-failurecause-header) that Microsoft.Storage sends with a `503` when it limits a client's rate. The code and message in this example are made up, because Microsoft publishes no `503` body for it.

Microsoft publishes few complete error bodies, and Azure Double never makes one up. So it answers without `--body` only where it knows a documented one: today, Microsoft Graph's `429`. For any other status or listener, a rule must name its body, and `fault set` refuses one that doesn't:

```console
$ azure-double fault set --name vault --host keyVault --path '/secrets/*' --status 503 --count 1
InvalidInput: Azure Double knows no error body that Microsoft documents for status 503 on keyVault. Give the JSON object to answer with in --body.
```

The answer carries the body as the same JSON value, but not always the same text, because Azure Double writes the JSON again: its spacing and the order of its keys can differ. Every answer has `Content-Type: application/json` unless `--header content-type=...` replaces it. A rule can't set `Retry-After` with `--header`, because `--retry-after` sets it, or a header that the server sets for each connection and body, such as `Content-Length` or `Transfer-Encoding`.

### Choose the requests

A rule matches the request path one segment at a time, ignoring the letter case and the query string. A `*` segment matches any one segment, so `/v1.0/users/*/memberOf` matches the groups of every user. `--method GET` limits the rule to one method. `--principal <object ID>` limits it to one caller: the user or service principal whose ID is in the `oid` claim of the request's bearer token. The [access token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) describes `oid` as the requestor's immutable identifier, which Microsoft Graph returns as the user's `id`. A request without a token doesn't match a rule with a principal. When several rules match, the one whose name sorts first answers.

A rule answers a matching path even when no provider serves it, so a test can fake an error on a route that Azure Double doesn't emulate yet.

### Watch and change rules

`azure-double fault show` and `fault list` show each rule's `remaining` count. Each answered request lowers it, which also changes the rule's etag, so read a rule again before you change or delete it. When requests race for a rule's last answers, exactly `count` of them get the error. Changing a rule with `fault set --if-match` starts its count again.

```console
$ azure-double fault list
NAME      HOST             PATH                             STATUS  HEADER                                        COUNT  REMAINING  RETRY-AFTER  ETAG
arm-busy  resourceManager  /subscriptions/*/resourceGroups  503     {"x-ms-failurecause":"client:rate-limiting"}  2      2          5            "2"
users     graph            /v1.0/users                                                                            4      4          1            "1"
```
