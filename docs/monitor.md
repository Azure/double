# Monitor

The monitor is Azure Double's mock of Azure Monitor. It shows every HTTP request that enters Azure Double on any listener, and it presents the writes that reach the Resource Manager listener as Activity Log events. A person who runs a test that can't be hermetic, because it calls something outside Azure Double or a client that retries, uses the monitor to review which requests arrived and how each ended.

The monitor is a provider that serves no routes of its own and keeps no requests of its own. It reads the [request log](management.md#request-log) that the server keeps for every listener, so the request log, the file that `--request-log` writes, and the monitor are views of one record. You read the monitor with `azure-double monitor` commands or the matching management API routes under `/api/management/monitor`, which [Manage Azure Double](management.md) describes and the [management reference](management-reference.md) lists option by option.

## What the monitor shows

The monitor shows one entry for each HTTP request that a listener accepts. That includes a request that a provider answered, one that a [fault rule](management.md#fault-rules) answered, one for a path that no provider serves, one refused with `421 Misdirected Request`, and one whose connection ended before Azure Double produced a status. A connection that never forms a request, such as one that fails its TLS handshake, has no entry.

```mermaid
sequenceDiagram
    participant Client
    participant Listener
    participant Provider as Provider routes
    participant Log as Request log
    participant Monitor
    participant Reader as azure-double monitor
    Client->>Listener: HTTP request
    Listener->>Provider: Route the request
    alt Azure Double produces a status
        Provider-->>Listener: Response
        Listener->>Log: Record the answered request
        Listener-->>Client: Response
    else The connection ends before a status exists
        Listener->>Log: Record the aborted request
    end
    Reader->>Monitor: list, show, activity-log list
    Monitor->>Log: Read the entries
    Monitor-->>Reader: Requests and Activity Log events
```

Each entry has these fields.

| Field | What it holds |
|---|---|
| `sequence` | The request's place in the order requests ended, starting at 1. The number stays the same after the log drops older entries. |
| `time` | When the request ended, as the [service clock](management.md#service-time) reads it, in UTC to a tenth of a microsecond. A test that sets the clock sees entries dated in service time. |
| `host` | The listener that accepted the request: `portal`, `resourceManager`, `authority`, `graph`, `keyVault`, or `managedIdentity`. |
| `method` and `path` | The request's method and its path without the query string. |
| `outcome` | `status` when Azure Double produced a status, or `aborted` when the connection ended before it did. |
| `status` | The HTTP status Azure Double produced. An aborted request has none. A client that leaves while the response is on its way still has its status here, so the field says what Azure Double answered, not what the client received. |
| `answeredBy` | What answered the request, as `azure-double request list` shows it: `route:<id>`, `fault:<name>`, `unrouted`, and the others that [the request log](management.md#request-log) lists. An aborted request has none. |
| `durationMs` | Whole milliseconds from arrival to answer, read from the host's monotonic clock. An aborted request has none. |
| `correlationId` | The `x-ms-correlation-request-id` header that the response carried, when its value is a GUID. A response without the header, or with another value, has none. |

The monitor never shows a header, a credential, a query string, or a body, including the `Authorization` header and a token in a query. The request log keeps one value from a header: the GUID in `x-ms-correlation-request-id`, stored as a 16-byte number, and nothing else of the header. Any other value is dropped before it's stored. The log also keeps the query with only `api-version` readable for `azure-double request list`, and the monitor doesn't read it.

The `time` of a monitor entry is the service clock, and the `time` that `azure-double request list` shows is the host's clock to the millisecond. A test that stops the clock at `2030-01-02T03:04:05Z` sees that instant on every monitor entry and the real time on every request log entry, as the captures below show. The monitor prints a time to 100 nanoseconds and rounds a finer clock reading down, so a time that the monitor printed, passed as `--since` or `--until`, selects the entry it came from.

A call to the monitor is itself a request on the portal listener. It appears in the next listing, not in its own.

## Read the requests

`azure-double monitor list` lists the requests oldest first, and `azure-double monitor show` shows one by its `sequence`. Both take `--output json` to print the API's JSON response instead of a table. The table leaves out the columns that hold a document, so use `--output json` for a whole entry.

This listing follows a test that stopped the clock, then sent a `PUT`, a `GET`, a `PUT` that a fault rule answered, a `DELETE`, and a `GET` from a client that closed the connection before the answer. Sequences 1 and 2 are the portal requests that stopped and set the clock, 5 is the request that set the fault rule, and 7 is a Microsoft Graph request, so none of them is on the Resource Manager listener.

```console
$ azure-double monitor list --listener resourceManager
SEQUENCE  TIME                          HOST             METHOD  PATH                                                                                                                        OUTCOME  STATUS  ANSWERED-BY     DURATION-MS
3         2030-01-02T03:04:05.0000000Z  resourceManager  PUT     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     status   501     unrouted        0
4         2030-01-02T03:04:05.0000000Z  resourceManager  GET     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     status   501     unrouted        0
6         2030-01-02T03:04:05.0000000Z  resourceManager  PUT     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store1  status   503     fault:arm-busy  0
8         2030-01-02T03:04:05.0000000Z  resourceManager  DELETE  /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     status   501     unrouted        0
9         2030-01-02T03:04:05.0000000Z  resourceManager  GET     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store2  status   501     unrouted        0
10        2030-01-02T03:04:05.0000000Z  resourceManager  GET     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store2  aborted
```

Every `time` reads the stopped service clock. The Resource Manager provider isn't installed in this build, so each request that no fault rule answered gets `501` from `unrouted`. The request log lists the same requests, except the aborted one, with the host's clock.

```console
$ azure-double request list --host resourceManager
TIME                      HOST             METHOD  PATH                                                                                                                        QUERY                   STATUS  DURATION-MS  ANSWERED-BY
2026-12-13T22:21:20.149Z  resourceManager  PUT     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     api-version=2021-04-01  501     0            unrouted
2026-12-13T22:21:20.152Z  resourceManager  GET     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     api-version=2021-04-01  501     0            unrouted
2026-12-13T22:21:20.235Z  resourceManager  PUT     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store1  api-version=2023-01-01  503     0            fault:arm-busy
2026-12-13T22:21:20.244Z  resourceManager  DELETE  /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo                                                     api-version=2021-04-01  501     0            unrouted
2026-12-13T22:21:20.246Z  resourceManager  GET     /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store2  api-version=2023-01-01  501     0            unrouted
```

`monitor show` prints one entry as names and values.

```console
$ azure-double monitor show --sequence 6
sequence    6
time        2030-01-02T03:04:05.0000000Z
host        resourceManager
method      PUT
path        /subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store1
outcome     status
status      503
answeredBy  fault:arm-busy
durationMs  0
```

`monitor list` has options that narrow the list, and they combine.

- `--listener <name>` keeps the requests that one listener accepted.
- `--status-class <class>` keeps the requests that ended in `1xx`, `2xx`, `3xx`, `4xx`, or `5xx`, or `aborted` for the requests whose connection ended before a status existed.
- `--method <method>` keeps the requests with one HTTP method. The case of the letters doesn't matter.
- `--path-prefix <text>` keeps the requests whose path starts with the text, ignoring the case of letters.
- `--since <time>` and `--until <time>` keep the requests that ended at or after, or at or before, an RFC 3339 time from year 1601 to 9999, such as `2030-01-02T03:04:05Z`. A `time` that the command printed is also a valid value.

A page holds up to 1000 entries, or the number that `--limit` gives. To read the next page, pass the `sequence` of the last entry you read as `--after`.

An input that the monitor can't read is refused with `400 InvalidInput` through the API, or exit status 1 on the command line, and the message says which input and what to send instead.

```console
$ azure-double monitor list --listener nonesuch
InvalidInput: 'nonesuch' isn't a listener. Name one as azure-double start names its endpoint: portal, resourceManager, authority, graph, keyVault, or managedIdentity.
$ echo "exit $?"
exit 1
```

A sequence that the monitor doesn't hold, because no request has had it yet or the log dropped it, is a `404 NotFound`.

```console
$ azure-double monitor show --sequence 9999
NotFound: The monitor holds no request with the sequence 9999. It numbers requests from 1 in the order they end, and the request recorder keeps only the newest ones, so an older request is gone. Run 'azure-double monitor list' to see the sequences it holds.
$ echo "exit $?"
exit 1
```

## Aborted requests

A request is `aborted` when its connection ends before Azure Double produces a status for it. A client that closes its connection while a provider works, and a client that sends a request and then closes its sending side before the answer is ready, leave an aborted entry. Azure Double doesn't keep a connection open for a client that has closed its sending side, so such a client doesn't always receive an answer. When the answer is ready first, the entry holds that status instead, and in every case the entry follows what Azure Double produced. In the listing above, sequences 9 and 10 are the same request sent twice by a client that closes its sending side right after it writes the request: the first time the answer won, and the second time it didn't.

A client that leaves while Azure Double still reads its request body leaves one entry. The entry is `aborted` when the connection reports the end first, and it holds `400` when the server sees the body fail and answers first. It is never both.

An aborted request is visible only through the monitor. The request log's list, the `/api/management/requests` route, the Portal's request form, and the file that `--request-log` writes hold answered requests alone, with the fields, order, and clock they have always had. A request whose connection ended without a status writes no line to the file. Recording an aborted request does no file or network work and calls no provider, so a client that leaves can't slow a listener or change an answer.

## Review the side effects of a test

Use the monitor to check what a test caused beyond the call it meant to make.

1. Start Azure Double and run the test.
2. Run `azure-double monitor list --status-class 5xx` and `azure-double monitor list --status-class aborted` to find requests that failed or that a client abandoned.
3. Run `azure-double monitor list --path-prefix /subscriptions --method PUT` to see each Resource Manager write the test made, and which listener received it.
4. Run `azure-double monitor show --sequence <n>` for a row that needs a closer look, and `azure-double monitor list --after <n>` to read what followed it.

If the same request appears more than once, the client retried it. The `sequence` shows the order, and `time` shows the spacing in service time.

## Read the Activity Log

`azure-double monitor activity-log list` lists the writes that reached the Resource Manager listener as events in the structure of the `EventData` object that the [Activity Logs - List](https://learn.microsoft.com/rest/api/monitor/activity-logs/list?view=rest-monitor-2015-04-01) operation of the Microsoft.Insights `2015-04-01` API returns for `eventtypes/management/values`. The [Activity Log](https://learn.microsoft.com/azure/azure-monitor/fundamentals/activity-log) records management operations on Azure resources.

In Azure Double, the log is a projection of the Resource Manager writes in the request log, not a second record of requests and not an event that Azure produced. An event has the structure of an Azure event, but it shows only what Azure Double answered, so it proves that a client sent a write and what the answer was, and it doesn't prove that Azure would log the same event. The request view lists every request, so use it for a read, a data-plane call, or an aborted request, which have no event.

A write becomes an event when all of the following are true.

- The request is a `PUT`, `PATCH`, or `DELETE` on the Resource Manager listener.
- The path is a resource group, or a resource under a subscription, such as `/subscriptions/{subscriptionId}/resourceGroups/{name}` or a path with `providers/Microsoft.Storage/storageAccounts/{name}`.
- Azure Double produced a status. An aborted request has none.

A read, a `POST` action, a request on another listener, and a path that holds only a subscription have no event. A write that ended in an error status, including a `401` or a fault rule's answer, has an event with `level` `Error` and `status` `Failed`.

This event comes from sequence 6 in the listing above, the `PUT` that the fault rule answered with `503`.

```console
$ azure-double monitor activity-log list --after 5 --limit 1 --output json
[{"category":{"localizedValue":"Administrative","value":"Administrative"},"correlationId":"00000000-0000-4000-a000-000000000006","eventDataId":"00000000-0000-4000-8000-000000000006","eventName":{"localizedValue":"End request","value":"EndRequest"},"eventTimestamp":"2030-01-02T03:04:05.0000000Z","httpRequest":{"method":"PUT"},"id":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store1/events/00000000-0000-4000-8000-000000000006/ticks/640291502450000000","level":"Error","operationId":"00000000-0000-4000-a000-000000000006","operationName":{"localizedValue":"Microsoft.Storage/storageAccounts/write","value":"Microsoft.Storage/storageAccounts/write"},"properties":{"requestSequence":"6","statusCode":"ServiceUnavailable"},"resourceGroupName":"demo","resourceId":"/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/demo/providers/Microsoft.Storage/storageAccounts/store1","resourceProviderName":{"localizedValue":"Microsoft.Storage","value":"Microsoft.Storage"},"resourceType":{"localizedValue":"Microsoft.Storage/storageAccounts","value":"Microsoft.Storage/storageAccounts"},"status":{"localizedValue":"Failed","value":"Failed"},"subStatus":{"localizedValue":"Service Unavailable (HTTP Status Code: 503)","value":"ServiceUnavailable"},"submissionTimestamp":"2030-01-02T03:04:05.0000000Z","subscriptionId":"00000000-0000-0000-0000-000000000000"}]
```

Each event has these properties.

| Property | Value |
|---|---|
| `eventTimestamp` and `submissionTimestamp` | The time the write ended, in UTC to a tenth of a microsecond. |
| `level` | `Informational` for a status below 400, or `Error` for any other. |
| `status` | `Succeeded` or `Failed`, as a `value` and a `localizedValue`. |
| `subStatus` | The reason phrase of the HTTP status without spaces, such as `Created`, as a `value`, and the phrase with the status code as the `localizedValue`. |
| `operationName` | The resource type and the verb, such as `Microsoft.Storage/storageAccounts/write` for a `PUT` or `PATCH` and `.../delete` for a `DELETE`. |
| `resourceId`, `subscriptionId`, `resourceGroupName` | The resource the write changed, its subscription, and its resource group. A subscription-level resource has no `resourceGroupName`. |
| `resourceProviderName` and `resourceType` | The provider, such as `Microsoft.Storage`, and the type, such as `Microsoft.Storage/storageAccounts`. A resource group is `Microsoft.Resources/subscriptions/resourceGroups`. |
| `eventName` and `category` | `EndRequest` and `Administrative`. |
| `correlationId` and `operationId` | The `x-ms-correlation-request-id` header the response carried, when it was a GUID. Otherwise a GUID that the monitor builds from the request's sequence, as in the event above. `operationId` holds the same value. |
| `eventDataId` and `id` | An ID that's unique to the event, and the full ID that holds the resource ID, the event ID, and the time in ticks. |
| `httpRequest` | An object with the request's `method`. |
| `properties` | `statusCode`, the reason phrase of the status without spaces, and `requestSequence`, the request's `sequence` as a string. |

An event has no caller, claims, authorization, tenant ID, client address, or description, because the monitor doesn't keep the headers or bodies that hold them. The text table that `monitor activity-log list` prints shows the properties that hold text, and `--output json` prints each whole event.

`monitor activity-log list` narrows the events with `--subscription-id` and `--resource-group-name`, which ignore the case of letters, and with `--since`, `--until`, `--after`, and `--limit`, which work as they do for requests. To read the next page, pass the `properties.requestSequence` of the last event as `--after`. The same number is the `sequence` of its request, so `monitor show --sequence <n>` shows the request behind an event while the log still holds that request.

## How much the monitor keeps

The request log keeps its entries in memory in two rings of 1,000 entries each. The first ring holds the answered requests, which are the entries that `azure-double request list` and `--request-log` show, and the second holds the aborted requests, which only the monitor shows. A new entry replaces the oldest in its own ring, so a burst of aborted requests, such as a client that leaves thousands of times, never pushes an answered entry out of the first ring.

The two rings number their entries from one sequence, so each request has one entry, one sequence, and no repeat. A page of `monitor list` merges the rings in sequence order, and a reader that follows `--after` page by page reads each retained entry once.

An entry that a ring replaces is gone. The sequences of the newer entries don't change, so a reader sees a gap in the sequences where entries were dropped, never a repeat, and `monitor show` answers `NotFound` for a dropped sequence. The Activity Log reads the answered ring, so it holds at most the newest 1,000 answered requests, which include the reads and the portal requests, and it can hold fewer than 1,000 writes. An Activity Log event and its request leave together, so `monitor show` answers for the `requestSequence` of every event the log lists.

Every call to the monitor is a portal request that takes a slot in the answered ring, like any other request. A listing never shows itself, and each call can push the oldest answered entry out of a full ring.

Nothing is written to disk by the monitor. An instance starts with no entries, and stopping Azure Double discards them. The `--request-log` file is the request log's, and it holds answered requests alone.

## The five surfaces

Azure Double states what each feature covers on five surfaces. This is the monitor's position on each. The Azure REST API specifications that this page cites are the [`azure-rest-api-specs`](https://github.com/Azure/azure-rest-api-specs) repository, at commit `66d4f18b07af5a38c8841c9e9494e97573f928b2`.

### Control plane

Emulated: the read side of the Activity Log for Resource Manager writes. Each `PUT`, `PATCH`, or `DELETE` on a resource group or a resource becomes one event in the `2015-04-01` structure, with every property that the request path, the response status, and the service clock can fill. The event is a projection of Azure Double's answer, not a record of an Azure event.

Discovered, not covered: the [`ActivityLogs_List`](https://github.com/Azure/azure-rest-api-specs/blob/66d4f18b07af5a38c8841c9e9494e97573f928b2/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json) operation is a `GET` on `/subscriptions/{subscriptionId}/providers/Microsoft.Insights/eventtypes/management/values` with a required `$filter`, and the Resource Manager listener doesn't serve it, so `monitor activity-log list` and its management API route return the events instead. The operation defines `caller`, `claims`, `authorization`, `tenantId`, `description`, and the client address in `httpRequest`, and the monitor leaves them out because it keeps no header or credential. Metrics, diagnostic settings, alert rules, action groups, and the other Microsoft.Insights resources aren't emulated.

Observed: the `PUT` on a resource group that no provider serves ended in `501`, and the monitor listed it as an `Error` event whose `status` is `Failed` and whose `subStatus` is `Not Implemented (HTTP Status Code: 501)`. The `PUT` that a fault rule answered with `503` has the event above.

### Data plane

Emulated: none of the data plane of Azure Monitor. Discovered, not covered: ingesting and querying logs and metrics, which no listener serves. The request view does show the data-plane requests that clients send to every other listener, such as a Key Vault secret read or a Microsoft Graph read, so a test can review them.

Observed: a Microsoft Graph request without a token reached the `graph` listener, and the monitor listed it.

```console
$ azure-double monitor list --listener graph
SEQUENCE  TIME                          HOST   METHOD  PATH      OUTCOME  STATUS  ANSWERED-BY  DURATION-MS
7         2030-01-02T03:04:05.0000000Z  graph  GET     /v1.0/me  status   401     route:me     2
```

### Observable side effects

The monitor is the review surface for the side effects of a test. It shows every request that enters Azure Double, with its listener, method, path, outcome, and service time, including a refusal, a fault rule's answer, a path that no provider serves, and a request that the client abandoned. A request that a client sends to something other than Azure Double doesn't enter the system, so the monitor doesn't show it. The monitor has no side effects of its own: it reads only, makes no outbound call, and writes no file.

Observed: the listing above shows the same `GET` twice, as sequences 9 and 10, where the client closed its sending side after it wrote the request. The first has a status, and the second is `aborted`.

### Simulated external triggers

This surface doesn't apply to the monitor today. The monitor reacts to requests that arrive and starts nothing, because it has no alert rule, action group, webhook, or schedule that an outside event could fire, and no component reads its entries to start an action. A test that simulates a failure uses a [fault rule](management.md#fault-rules), and the monitor shows the answer.

Observed: the fault rule `arm-busy` answered one request, and the monitor listed it as sequence 6 with `answeredBy` `fault:arm-busy`.

### Cross-cutting interactions

The monitor is the cross-cutting surface. The request log records every request on every listener, so every provider appears in the monitor without any code of its own, and the Activity Log projects the writes of every Resource Manager provider into one list. Providers don't yet send metrics, logs, or traces to the monitor, so a provider's own signals aren't covered.

The monitor keeps no credential and no identity, so it doesn't show which principal sent a request or whether an access check passed across Resource Manager and Microsoft Entra ID. A request that fails authentication appears with its `401` status, and a write that fails it appears as a `Failed` event.

Observed: requests on the `portal`, `resourceManager`, and `graph` listeners share one sequence and one listing, and the portal requests that stopped and set the clock are sequences 1 and 2.

## Choose between the monitor and the request log

Azure Double has two views of one record. The [request log](management.md#request-log) lists how each answered request was handled. The monitor lists how every request ended.

| Question | Request log | Monitor |
|---|---|---|
| Does it show a request whose client left before the answer was ready? | No | Yes, as `aborted` |
| What does it add to the method and path? | The query with only `api-version` kept, the duration, and what answered it | The sequence, the correlation ID, the duration, what answered it, and the Activity Log event for a write |
| How does it order and page requests? | Oldest first, with `--limit` for the newest | Oldest first, by `sequence`, with `--after` and `--limit` |
| How does it filter? | By listener, status, and start time | By listener, status class, method, path prefix, and time range |
| Which clock does it read? | The host clock | The service clock |
| How many does it keep? | The newest 1,000 answered requests | The same answered requests, and the newest 1,000 aborted ones |

Use the request log to find out what answered a request, and the monitor to review what entered the system and how it ended.
