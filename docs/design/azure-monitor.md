# Azure Monitor

This intended design describes how Azure Double emulates [Azure Monitor](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/overview) so that released monitor clients work against it. Every service reports into one monitor. The design decides five surfaces: the Activity Log over Azure Resource Manager (ARM), diagnostic settings, platform metrics, Log Analytics workspaces with a query subset, and the portal views over them. Alerts stay out. The page ends with the layers that build it and the decisions a maintainer makes before it merges.

The design builds on these parts of main:

- The request recorder: `Entry` in [requests.rs](../../crates/azure-double/src/requests.rs) (L215-L232) holds the sequence, arrival time, service time, host, method, path, redacted query, status, duration, answering route and correlation ID of each answered request, in a ring of `RING_SIZE` = 1,000 slots (L46). It holds no caller, token claims, client, body or size. [Request log](../management.md#request-log) documents it.
- The Activity Log projection in [activity_log.rs](../../crates/azure-double-monitor/src/activity_log.rs). `list` (L180-L221) turns each settled ARM write in the ring into one `EndRequest` event (L248-L293) and skips an accepted `202` write (L195-L207), because the ring holds no final result for it. The `Monitor` provider serves no route (`routes` at [lib.rs](../../crates/azure-double-monitor/src/lib.rs) L105-L107), so the events reach a reader only through [`azure-double monitor activity-log list`](../management.md#read-the-activity-log). The [Activity Log coverage](../providers/monitor/README.md) lists the missing Microsoft.Insights endpoint, caller and `BeginRequest` as unsupported.
- The [service time](../management.md#service-time), which every timestamp below reads, so a test that stops or sets the clock gets the same events, buckets and rows on each run ([Tests control every input](principles.md#p7-tests-control-every-input)).
- The [provider dispatch design](arm-provider-dispatch.md), which checks access once at ARM and defines long-running operations and error bodies, and the [state store](state-store.md), which holds ARM resources.
- The role-based access design in draft pull request [#729](https://github.com/Azure/double/pull/729), which records the allowed caller in the request log (its layer 5) and serves the built-in roles this page names.

## Evidence

Each behavior carries one of these labels, as [Support only proven behavior](principles.md#p3-support-only-proven-behavior) and [Evidence decides](principles.md#p13-evidence-decides) require. Evidence decides says: "Finding expected code or text in source, configuration, workflow, test, or documentation files does not establish that behavior."

| Label | Meaning |
|---|---|
| Recorded | A released client's recorded session shows the request and the answer. The recordings are Azure CLI tests at [azure-cli@4e50574c](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings), the commit of the 2.94.1 release. |
| Specified | The REST API specification at [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor) defines it. |
| Published | A Microsoft Learn page states it. Learn pages aren't version-pinned. |
| Inferred | It follows from the sources above, and the text gives the reasoning. |
| Unknown | No inspected public source shows it. |

| Recording | Client | Recorded |
|---|---|---|
| [test_activity_log_list_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_activity_log_list_scenario.yaml) | Azure CLI 2.53.0 | 24 September 2023 |
| [test_monitor_metrics_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml) | Azure CLI 2.51.0 | 22 August 2023 |
| [test_monitor_diagnostic_settings_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml) | Azure CLI 2.72.0 | 16 May 2025 |

An Unknown answer is Azure Double's `501 NotImplemented`, whose message names the case, as the [dispatch design](arm-provider-dispatch.md#errors) does for outcomes without a published answer. When a recording and the specification differ, the recording decides, and the page names both.

## What released clients send

Each column is the default api-version of a released client, read from its source at the release commit.

| Operation | Azure CLI 2.94.1 | `azure-mgmt-monitor` 7.0.0 | `@azure/arm-monitor` 8.0.0 | `Azure.ResourceManager.Monitor` 1.3.1 |
|---|---|---|---|---|
| `ActivityLogs_List` | `2015-04-01` | `2015-04-01` | `2015-04-01` | `2015-04-01` |
| `DiagnosticSettings_*` | `2021-05-01-preview` | Not shipped | `2021-05-01-preview` | `2021-05-01-preview` |
| `DiagnosticSettingsCategory_*` | `2017-05-01-preview` | Not shipped | `2021-05-01-preview` | `2021-05-01-preview` |
| `MetricDefinitions_List` | `2018-01-01` | `2024-02-01` | `2024-02-01` | `2018-01-01` |
| `MetricNamespaces_List` | `2017-12-01-preview` | `2024-02-01` | `2024-02-01` | `2017-12-01-preview` |
| `Metrics_List` | `2018-01-01` | `2024-02-01` | `2024-02-01` | `2021-05-01` |

Sources:

- Azure CLI 2.94.1: the aaz commands [activity_log/_list.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/activity_log/_list.py#L31), [diagnostic_settings/_create.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/diagnostic_settings/_create.py#L25), [diagnostic_settings/categories/_list.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/diagnostic_settings/categories/_list.py#L28), [metrics/_list.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/metrics/_list.py#L19), [metrics/_list_definitions.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/metrics/_list_definitions.py#L113) and [metrics/_list_namespaces.py](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/metrics/_list_namespaces.py#L113).
- `azure-mgmt-monitor` 7.0.0 at [azure-sdk-for-python@0d79413b](https://github.com/Azure/azure-sdk-for-python/tree/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/azure/mgmt/monitor/operations): [activity logs](https://github.com/Azure/azure-sdk-for-python/blob/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/azure/mgmt/monitor/operations/_activity_logs_operations.py#L44), [metric definitions](https://github.com/Azure/azure-sdk-for-python/blob/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/azure/mgmt/monitor/operations/_metric_definitions_operations.py#L71), [metric namespaces](https://github.com/Azure/azure-sdk-for-python/blob/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/azure/mgmt/monitor/operations/_metric_namespaces_operations.py#L42) and [metrics](https://github.com/Azure/azure-sdk-for-python/blob/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/azure/mgmt/monitor/operations/_metrics_operations.py#L193). Its operation group list has no diagnostic settings, and its [changelog](https://github.com/Azure/azure-sdk-for-python/blob/0d79413bb9310fef29ca3cde41a83c4280b2d840/sdk/monitor/azure-mgmt-monitor/CHANGELOG.md#L310-L312) says the release keeps only the latest api-version of each API.
- `@azure/arm-monitor` 8.0.0 at [azure-sdk-for-js@219bc0f2](https://github.com/Azure/azure-sdk-for-js/tree/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api): [activityLogs](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/activityLogs/operations.ts#L24), [diagnosticSettings](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/diagnosticSettings/operations.ts#L36), [diagnosticSettingsCategory](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/diagnosticSettingsCategory/operations.ts#L33), [metricDefinitions](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/metricDefinitions/operations.ts#L38), [metricNamespaces](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/metricNamespaces/operations.ts#L27) and [metrics](https://github.com/Azure/azure-sdk-for-js/blob/219bc0f2ff62d35475f1352204951cabd063d27f/sdk/monitor/arm-monitor/src/api/metrics/operations.ts#L32).
- `Azure.ResourceManager.Monitor` 1.3.1, the latest stable release, at [azure-sdk-for-net@757013e6](https://github.com/Azure/azure-sdk-for-net/tree/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations): line 35 of [ActivityLogsRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/ActivityLogsRestOperations.cs#L35), [DiagnosticSettingsRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/DiagnosticSettingsRestOperations.cs#L35), [DiagnosticSettingsCategoryRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/DiagnosticSettingsCategoryRestOperations.cs#L35), [MetricDefinitionsRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/MetricDefinitionsRestOperations.cs#L35), [MetricNamespacesRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/MetricNamespacesRestOperations.cs#L35) and [MetricsRestOperations.cs](https://github.com/Azure/azure-sdk-for-net/blob/757013e6575a0bfac1b7901a0aa9bf83636036e3/sdk/monitor/Azure.ResourceManager.Monitor/src/Generated/RestOperations/MetricsRestOperations.cs#L35).

The query clients:

| Client | Calls | Default host and token scope |
|---|---|---|
| `azure-monitor-query` 1.4.1 `MetricsQueryClient` | `MetricDefinitions_List`, `Metrics_List` and `MetricNamespaces_List` at `2024-02-01` on ARM ([_operations.py L47-L143](https://github.com/Azure/azure-sdk-for-python/blob/11c694663d80b98becf431fac86a74eca306da18/sdk/monitor/azure-monitor-query/azure/monitor/query/_generated/metrics/operations/_operations.py#L47-L143)) | `https://management.azure.com`, audience defaulting to the endpoint ([L52-L58](https://github.com/Azure/azure-sdk-for-python/blob/11c694663d80b98becf431fac86a74eca306da18/sdk/monitor/azure-monitor-query/azure/monitor/query/_metrics_query_client.py#L52-L58)) |
| `azure-monitor-query` 2.0.0 `LogsQueryClient` | `POST /v1/workspaces/{workspaceId}/query` and `POST /v1/{resourceId}/query` ([_operations.py L53-L79](https://github.com/Azure/azure-sdk-for-python/blob/b49e9baf2a4f6b5523e9ab2d642b753658f7dfc3/sdk/monitor/azure-monitor-query/azure/monitor/query/_operations/_operations.py#L53-L79)) | `https://api.loganalytics.io`, scope `<audience>/.default` with the audience defaulting to the endpoint ([_patch.py L86-L102](https://github.com/Azure/azure-sdk-for-python/blob/b49e9baf2a4f6b5523e9ab2d642b753658f7dfc3/sdk/monitor/azure-monitor-query/azure/monitor/query/_patch.py#L86-L102)) |
| `az monitor log-analytics query`, the `log-analytics` extension 1.0.0b3 | `POST /v1/workspaces/{workspaceId}/query` ([_query.py L102-L110](https://github.com/Azure/azure-cli-extensions/blob/7bb478d62a14e980c55282cdd3fc3f20879262a8/src/log-analytics/azext_loganalytics/aaz/latest/monitor/log_analytics/_query.py#L102-L110)) | The cloud's `logAnalyticsResourceId`, scope `<endpoint>/.default` for a cloud the extension doesn't name ([_clients.py L16-L45](https://github.com/Azure/azure-cli-extensions/blob/7bb478d62a14e980c55282cdd3fc3f20879262a8/src/log-analytics/azext_loganalytics/aaz/latest/_clients.py#L16-L45)) |

`azure-monitor-query` 2.0.0 removes `MetricsQueryClient` ([changelog](https://github.com/Azure/azure-sdk-for-python/blob/b49e9baf2a4f6b5523e9ab2d642b753658f7dfc3/sdk/monitor/azure-monitor-query/CHANGELOG.md#L7-L11)) and points to `azure-mgmt-monitor` for the same calls, so 1.4.1 is the last release with it. The `azure-monitor-querymetrics` `MetricsClient` calls a regional data-plane batch host instead, which this design leaves out (decision 8).

The Azure CLI writes the `log_analytics_resource_id` endpoint from the cloud metadata key `logAnalyticsResourceId` ([cloud.py L71 and L281](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L281)). Azure Double's `GET /metadata/endpoints` publishes no such key ([lib.rs L152-L169](../../crates/azure-double-arm/src/lib.rs)), so the query command has no host to call under Azure Double's cloud until layer 6 adds it.

ARM serves each type at the union of the versions above. Any other version gets the route's unsupported-version answer before the handler runs, as the [dispatch design](arm-provider-dispatch.md#check-access-once-at-arm) defines.

## Activity Log over Resource Manager

ARM serves `ActivityLogs_List`, `GET /subscriptions/{subscriptionId}/providers/Microsoft.Insights/eventtypes/management/values` at `2015-04-01` ([Specified, L39-L79](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L39-L79); [Published](https://learn.microsoft.com/en-us/rest/api/monitor/activity-logs/list)). The handler reads the same projection the management command reads, so both show the same events ([Don't repeat yourself](principles.md#p14-dont-repeat-yourself-dry)).

### Filter grammar

The specification allows `eventTimestamp ge '<start>' and eventTimestamp le '<end>'`, optionally followed by one of `resourceGroupName eq`, `resourceUri eq`, `resourceProvider eq` or `correlationId eq`, and says "No other syntax is allowed" ([Specified, L51-L58](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L51-L58)). The Azure CLI sends more than that grammar ([custom.py L34-L64](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/custom.py#L34-L64)):

| Term | Specification | Azure CLI 2.94.1 | Azure Double |
|---|---|---|---|
| `eventTimestamp ge` and `le` | Required, quoted | Unquoted ISO 8601, with `+00:00` when the caller gives an offset and none when the CLI computes `utcnow()` | Accepts quoted and unquoted. A time without an offset is UTC (Inferred: `utcnow()` returns UTC). |
| `resourceGroupName eq` | Allowed | Sent for `--resource-group` | Matches case-insensitively, as the projection does |
| `resourceUri eq` | Allowed | Not sent | Matches the event's `resourceId` |
| `resourceId eq` | Not listed | Sent for `--resource-id` | Same as `resourceUri` (decision 6) |
| `resourceProvider eq` | Allowed | Sent for `--namespace` | Matches the provider namespace |
| `correlationId eq` | Allowed | Sent for `--correlation-id` | Matches `correlationId` |
| `caller eq`, `status eq` | Not listed | Appended after the terms above, quoted | Matches `caller` and `status.value` (decision 6). The matching is Inferred, because no recording shows Azure's answer. |
| Anything else | Not allowed | Not sent | `501`, naming the term |

A start more than 90 days before the service time gets the recorded answer, `400` with the flat body `{"code":"BadRequest","message":"The start time cannot be more than 90 days in the past."}` ([Recorded, L18-L22 and L43](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_activity_log_list_scenario.yaml#L18-L43)). The body has no `error` wrapper, matching the specification's `ErrorResponse` of `code` and `message`. The 90-day retention is [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/activity-log). The answers for a missing `$filter` and for other malformed filters are Unknown, so they are `501`.

`$select` takes a comma-separated list of top-level `EventData` names ([Specified, L339-L344](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L339-L344)). The CLI joins names with `' , '` ([custom.py L67-L71](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/custom.py#L67-L71)), so the parser trims spaces around each name. An unknown name is `501`.

Paging uses `nextLink` ([Specified, L78-L79](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L78-L79)). The link carries the original filter and the last sequence the page returned, which the projection's `Page { after }` already takes, so a page never repeats or skips an event while new writes arrive.

### What the request record adds

The `EventData` definition ([Specified, L148-L303](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L148-L303)) and the [Activity Log event schema](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/activity-log-schema) need fields the record lacks:

| Event field | Source | Record addition | Bound |
|---|---|---|---|
| `caller` | "Email address of the user who has performed the operation, UPN claim, or SPN claim based on availability" (Published, event schema). The token's `upn` for a user is Published. `unique_name` for a user token without `upn`, and `appid` as an application's SPN claim, are Inferred from that sentence. | Caller name, which role-based access layer 5 records | 256 bytes, cut like `PATH_LIMIT` in [entry.rs](../../crates/azure-double-monitor/src/entry.rs) |
| `claims` | The decoded token's claims, never the token | A fixed claim subset: `aud`, `iss`, `iat`, `nbf`, `exp`, `appid`, `oid`, `tid`, `idtyp`, `name`, `upn`, `ipaddr` | 1 KiB |
| `tenantId` | The token's `tid` | Tenant ID | 36 bytes |
| `authorization` | The action and scope the [authorization point](../providers.md#ask-the-authorization-point) checked | Action and scope, which role-based access layer 5 records | 512 bytes |
| `httpRequest.clientRequestId`, `clientIpAddress`, `method` | The `x-ms-client-request-id` header, the peer address and the method | Client request ID | 64 bytes |
| Not an event field | The `User-Agent` product token, such as `AZURECLI/2.94.1` | Client | 128 bytes |
| Not an event field | Request and response body sizes, for metrics | Byte counts | 16 bytes |

Role-based access layer 5 in [#729](https://github.com/Azure/double/pull/729) owns `caller` and `authorization`: it records the allowed principal and the checked action and scope, and fills both fields. This design reads them and adds the other rows. `Principal` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs) (L54-L63) carries an object ID and an optional tenant only, so the caller name and claims come from the token check ARM makes in the [dispatch design](arm-provider-dispatch.md#present-the-callers-identity). The record grows by at most about 2 KiB per request, about 2 MiB for the 1,000-slot ring. The [request-log file](../management.md#how-much-it-keeps) writes the same fields, so a JSONL log on disk then holds local test identities' names. It never holds a token, and nothing leaves the machine ([No telemetry leaves the machine](principles.md#p2-no-telemetry-leaves-the-machine)).

### Long-running writes

The specification lists `Started`, `In progress`, `Succeeded`, `Failed` and `Resolved` as status values ([Specified, L272](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2015-04-01/activityLogs_API.json#L272)). The [event schema](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/activity-log-schema) names `BeginRequest` only for Policy events, for delayed `auditIfNotExists` and `deployIfNotExists` evaluations, and its Administrative example is an `EndRequest` (Published). No inspected recording shows an event for an ARM write that has started and not ended. Whether Azure writes a `BeginRequest` with status `Started` for an ARM write is therefore Unknown, and Azure Double writes none (Open questions).

A `201` or `202` write that starts a [long-running operation](arm-provider-dispatch.md#long-running-operations) makes no event when it's accepted, as the projection on main does for a `202` write. When the operation reaches a terminal state, the operation store adds an outcome record with the same correlation ID, the operation ID, the terminal status and the service time of completion. The outcome record makes one `EndRequest` event with status `Succeeded` or `Failed`. The outcome record isn't an HTTP request, so `azure-double request list` doesn't show it.

### Where events live

The 1,000-slot ring drops an ARM write after 1,000 later requests of any kind, so a test that reads secrets in a loop loses its writes. Events therefore live in their own bounded ring of 10,000 events, appended once when the request record or outcome record is written, under the same lock-free publication as the request ring ([No locks](principles.md#p9-no-locks)). Each event is at most about 4 KiB, so the ring holds at most about 40 MiB (decision 3). The events stay a projection of records, and the existing `monitor activity-log list` reads the event ring too.

### Clients this makes work

`az monitor activity-log list` with `--resource-group`, `--resource-id`, `--namespace`, `--correlation-id`, `--caller`, `--status`, `--start-time`, `--offset` and `--max-events` (the CLI defaults to `offset='6h'` and 50 events, [custom.py L14-L16](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/custom.py#L14-L16)); `activity_logs.list` in `azure-mgmt-monitor` 7.0.0; `activityLogs.list` in `@azure/arm-monitor` 8.0.0; and `GetActivityLogs` on the subscription in `Azure.ResourceManager.Monitor` 1.3.1. Tenant scope (`TenantActivityLogs_List`), management group events, event categories other than `Administrative`, and POST actions stay unsupported and keep their rows in the coverage matrix.

## Diagnostic settings

`Microsoft.Insights/diagnosticSettings` is an extension resource under any resource ID: `/{resourceUri}/providers/Microsoft.Insights/diagnosticSettings/{name}` with get, create or update, delete and list ([Specified, L39-L197](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2021-05-01-preview/diagnosticsSettings_API.json#L39-L197)). No stable version exists, so `2021-05-01-preview` is the version clients send. ARM routes a `/providers/Microsoft.Insights/...` suffix on any resource ID it holds to the monitor provider, after it checks that the parent resource exists. The [dispatch design](arm-provider-dispatch.md#learn-which-provider-owns-a-type) learns owners by type and has no extension-resource rule, so layer 7 adds one.

The subscription form, `/subscriptions/{subscriptionId}/providers/Microsoft.Insights/diagnosticSettings/{name}` ([Specified](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2021-05-01-preview/subscriptionDiagnosticsSettings_API.json#L39)), sends the Activity Log to a destination ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings)).

| Behavior | Evidence | Azure Double |
|---|---|---|
| `PUT` answers `200` with the stored setting, also on create. The `id` lowercases the parent resource path and the provider namespace (`.../providers/microsoft.insights/`) and keeps `diagnosticSettings` and the setting name as sent; `type` is `Microsoft.Insights/diagnosticSettings` | [Recorded, L858-L889](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L858-L889): the workspace setting `test02`, answer body at L862 and status `200` at L889 | Same |
| `DELETE` answers `200` with an empty body | [Recorded, L756-L785](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L756-L785) | Same |
| The destination exists before the setting | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings#destinations) | Checked; the error is Unknown, so `501` |
| At most one destination of each type per setting, at most five settings per resource | Published, same page | Checked; the errors are Unknown, so `501` |
| Each `logs[].category` or `categoryGroup` names one the resource declares | Inferred from the categories list | Checked; the error is Unknown, so `501` |
| Category groups `allLogs` and `audit` | Published, same page | A service declares which of its categories belong to `audit` |
| A metric category other than `AllMetrics` | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings#metric-category-isnt-supported): a message like "Metric category 'xxxx' is not supported", with no status or code | Refused; the status and code are Unknown, so `501` naming the category |

### Categories

`DiagnosticSettingsCategory_List` and `Get` live at `/{resourceUri}/providers/Microsoft.Insights/diagnosticSettingsCategories` ([Specified at 2017-05-01-preview, L39-L83](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2017-05-01-preview/diagnosticsSettingsCategories_API.json#L39-L83); [at 2021-05-01-preview, L252-L296](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2021-05-01-preview/openapi.json#L252-L296)). Each item has `type` `microsoft.insights/diagnosticSettingsCategories` and `properties.categoryType` `Logs` ([Recorded, L506](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L506)).

Each provider declares its monitoring in its [service declaration](../registry.md): its log categories with their category groups and the Log Analytics table each writes in each collection mode, and its metrics (see [Metrics](#metrics)). The categories list is that declaration, plus `AllMetrics` with `categoryType` `Metrics` when the service declares a metric ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings): "For Metrics, select AllMetrics if you want to collect platform metrics"). Each category and its table come from the service's Learn page in the [resource log reference](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/logs-index), such as Key Vault's `AuditEvent` ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings)). A resource whose service declares nothing lists no categories, and a setting on it has nothing to collect.

### Destinations

| Destination | Field | Azure Double |
|---|---|---|
| Log Analytics workspace | `workspaceId` | Delivered: each record lands in the workspace's table |
| Storage account | `storageAccountId` | `501`, naming the field (decision 5) |
| Event Hubs | `eventHubAuthorizationRuleId`, `eventHubName` | `501`, naming the field (decision 5) |
| Service Bus | `serviceBusRuleId` | `501`, naming the field (decision 5) |
| Partner solution | `marketplacePartnerId` | `501`, naming the field (decision 5) |

([Specified, L285-L325](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2021-05-01-preview/diagnosticsSettings_API.json#L285-L325); `serviceBusRuleId` at L289.) A setting that names any field other than `workspaceId` is refused whole, so a client never gets a success for delivery Azure Double doesn't do ([Support only proven behavior](principles.md#p3-support-only-proven-behavior)). The coverage matrix lists each refused field. Azure's rule that a Storage or Event Hubs destination is in the resource's region ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings#destinations)) has no case to check while those fields are refused.

`logAnalyticsDestinationType` is `null` for `AzureDiagnostics` or `Dedicated` for a table named `<service>_<category>` ([Specified, L323-L325](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2021-05-01-preview/diagnosticsSettings_API.json#L323-L325)). Most services write one mode without a choice ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/resource-logs#select-the-collection-mode)), so the declaration says which modes each category supports. What Azure does with `Dedicated` for a category without a resource-specific table is Unknown (decision 7).

### What a setting changes

| Data | Without a setting | With a setting |
|---|---|---|
| Resource logs | Not collected ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/resource-logs#collecting-resource-logs)) | Each enabled category's records go to each destination |
| Platform metrics | Collected and served by the metrics API ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings#sources)) | `AllMetrics` also writes one `AzureMetrics` row per metric, minute and resource, flattened across dimensions, for each metric the service declares exportable ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/data-collection/diagnostic-settings#metrics-limitations): "Not all metrics can be sent to a Log Analytics workspace with diagnostic settings"). A metric whose supported-metrics page says `No` under DS Export, such as Storage's `UsedCapacity`, writes no row. |
| Activity Log | Collected and served | A subscription setting writes each event to `AzureActivity` |

A service emits a log record through one call on the monitor, which reads the settings on the resource from the state snapshot and appends to each workspace. The settings index is keyed by resource ID and read without a lock, so a request on a resource without settings pays one map lookup.

## Metrics

ARM serves three operations on any resource that declares metrics ([Specified, 2024-02-01 L53-L299](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2024-02-01/metrics.json#L53-L299); [2018-01-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2018-01-01/metrics_API.json#L36); [2017-12-01-preview namespaces](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/preview/2017-12-01-preview/metricNamespaces_API.json#L36)):

| Operation | Path | Recorded answer |
|---|---|---|
| `MetricNamespaces_List` | `/{resourceUri}/providers/microsoft.insights/metricNamespaces` | One `Platform` namespace such as `microsoft.storage/storageaccounts` ([L21](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L21)) |
| `MetricDefinitions_List` | `/{resourceUri}/providers/Microsoft.Insights/metricDefinitions` | Name, unit, primary and supported aggregations, dimensions, and `metricAvailabilities` of time grain and retention ([L69](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L69)) |
| `Metrics_List` | `/{resourceUri}/providers/Microsoft.Insights/metrics` | `cost`, `timespan`, `interval`, `namespace`, `resourceregion` and one `value` entry per metric with its `timeseries` ([L152](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L152)) |

`Metrics_List` parameters ([Specified, L45-L250](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2018-01-01/metrics_API.json#L45-L250)):

| Parameter | Meaning | Azure Double |
|---|---|---|
| `timespan` | `start/end` in ISO 8601 | As recorded: the answer keeps the requested end, even a future one, and starts one calendar month before it when the request starts earlier. Requests at `PT1M` for 2018-01-01 to 2999-01-01, 2018-01-01 to 2031-09-10 and 2011-04-25 to 2025-01-01 answered `2998-12-01/2999-01-01`, `2031-08-10/2031-09-10` and `2024-12-01/2025-01-01` ([Recorded, L152, L205 and L258](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L152)). A metric without data in the window answers `"timeseries":[]` with `"errorCode":"Success"` ([Recorded, L152-L157, L205-L210 and L258-L263](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L152-L157), at L154 and L157 of the first answer). Minutes outside the 24-hour store hold no data. The narrowing at grains other than `PT1M` is Unknown, so a window longer than one month at another grain is `501`. The CLI encodes `timespan` twice ([custom.py L106-L140](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/custom.py#L106-L140)), so the handler decodes until no `%` escape remains. |
| `interval` | Time grain, default `PT1M`, or `FULL` | The grains the metric declares from `PT1M`, `PT5M`, `PT15M`, `PT30M`, `PT1H`, `PT6H`, `PT12H`, `P1D`, plus `FULL`, computed from minute buckets. Any other grain is `501`, because Azure's answer is Unknown. |
| `metricnames` | Comma-separated, at most 20 | A name the resource doesn't declare is `501`, because Azure's answer is Unknown |
| `aggregation` | `Average`, `Count`, `Minimum`, `Maximum`, `Total` | Computed from each bucket's count, sum, minimum and maximum |
| `$filter` | Dimension terms `D eq 'v'`, `or` within one dimension, `and` across, `'*'` to split | All of it, with the `%2528` escape rule |
| `top`, `orderby` | Series limit and order, valid with `$filter` | Applied to split series |
| `resultType=Metadata` | Dimension values only | Returns series without data |
| `rollupby`, `autoadjusttimegrain`, `validatedimensions` (2024-02-01) | Later additions | `501` when set to a non-default value |

Errors use the flat `{"code","message"}` body the specification defines ([Specified, L151-L164](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/resource-manager/Microsoft.Insights/Insights/stable/2018-01-01/metrics_API.json#L151-L164)).

### Which metrics each service emits

Azure publishes no service-independent request metric. Each resource type has its own names and dimensions ([Key Vault](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/supported-metrics/microsoft-keyvault-vaults-metrics) and [Storage](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/supported-metrics/microsoft-storage-storageaccounts-metrics), Published):

| Metric | Unit, aggregation | Dimensions | Time grains |
|---|---|---|---|
| Key Vault `ServiceApiHit` | Count, Count | `ActivityType`, `ActivityName` | `PT1M` |
| Key Vault `ServiceApiLatency` | Milliseconds, Average | `ActivityType`, `ActivityName`, `StatusCode`, `StatusCodeClass` | `PT1M` |
| Key Vault `ServiceApiResult` | Count, Count | `ActivityType`, `ActivityName`, `StatusCode`, `StatusCodeClass` | `PT1M` |
| Storage `Transactions` | Count, Total | `ResponseType`, `GeoType`, `ApiName`, `Authentication`, `TransactionType` | `PT1M` |
| Storage `UsedCapacity` | Bytes, Average | None | `PT1H`, `PT6H`, `PT12H`, `P1D` |

A generic `Requests` metric would be a name no Azure client or dashboard asks for ([Least astonishment](principles.md#p15-least-astonishment)).

So the request record derives four measures for each data-plane or ARM request on a resource: one request, its latency, whether it failed, and its request and response sizes, with the operation name and status. Each service's declaration maps those measures to its published metrics, dimensions and grains. Key Vault maps one request to `ServiceApiHit`, its duration to `ServiceApiLatency`, and its result to `ServiceApiResult`, each with only the dimensions the table gives it: `ActivityName` from the operation, and `StatusCode` and `StatusCodeClass` from the status. A service that declares no mapping emits no metric.

A service can also declare a metric no request carries, such as Storage's `UsedCapacity`, and emit values through one call on the monitor (decision 2). An emitted value is a gauge: the store writes it into the minute bucket of the service time it's emitted at, replacing that bucket's value, so the bucket holds the last value of the minute with a count of 1. A query at a declared grain averages or totals those minute values over each grain, by the metric's aggregation, and `metricAvailabilities` lists only the declared grains.

Azure's published dimensions have no client, so the client from `User-Agent` stays out of metrics. It appears in log records whose published schema has a client column.

### Granularity and retention

The store keeps one bucket per series and service-time minute. A bucket is 32 bytes: a 4-byte minute index, a 4-byte count, and an 8-byte sum, minimum and maximum. It keeps 24 hours of service time, so `metricAvailabilities` lists each declared grain with retention `P1D`, which tells a client what it keeps instead of Azure's 93 days ([Recorded, L69](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_metrics_scenario.yaml#L69)). A series is one resource, metric and dimension combination, and the store holds at most 2,000 series: 2,000 × 1,440 minutes × 32 bytes, about 88 MiB at its fullest (decision 3).

A measure that would open a series beyond the limit adds nothing, and the store marks its resource and metric as refused from that minute. A `Metrics_List` whose metric and window include a refused minute answers `501` in the metrics error body, with a message naming the 2,000-series limit, instead of a total that silently misses requests. The management API reports the drop count. Setting the service time back leaves buckets after the new time in place, and a query reads the buckets inside its window.

### Clients this makes work

`az monitor metrics list`, `list-definitions` and `list-namespaces`; `MetricsQueryClient.query_resource`, `list_metric_definitions` and `list_metric_namespaces` in `azure-monitor-query` 1.4.1, with `endpoint` and `audience` set to the cloud's ARM origin and audience; `metrics.list` in `azure-mgmt-monitor` 7.0.0; `metrics.list` in `@azure/arm-monitor` 8.0.0; and `GetMonitorMetrics` in `Azure.ResourceManager.Monitor` 1.3.1. Subscription-scope metrics (`Metrics_ListAtSubscriptionScope`) stay unsupported.

## Logs

### Workspaces

`Microsoft.OperationalInsights/workspaces` is an ARM resource type at `2025-02-01` ([Specified, L118-L304](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/operationalinsights/resource-manager/Microsoft.OperationalInsights/OperationalInsights/stable/2025-02-01/Workspaces.json#L118-L304)), the version the Azure CLI's [workspace commands](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/aaz/latest/monitor/log_analytics/workspace/_create.py#L25) send. Create answers `201` with `provisioningState` `Creating`, a generated `customerId`, sku `PerGB2018` and `retentionInDays` 30, and an `azure-asyncoperation` header at `/subscriptions/{id}/providers/Microsoft.OperationalInsights/locations/{location}/operationstatuses/{id}?api-version=2015-11-01-preview` ([Recorded, L287-L331](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L287-L331)). The status route serves that version for the workspace's operations only. `customerId` comes from the environment's randomness, so a seeded test reproduces it ([Ambient conditions](ambient-conditions.md#randomness)). Get, list, update and delete follow the specification. Tables, saved searches, linked services, data exports and the other child types stay `501`.

### Query API

Two operations from the Log Analytics data-plane specification, version `v1` ([Specified](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/OperationalInsights.json#L77-L346)):

| Operation | Request | Scope of rows |
|---|---|---|
| `Query_Get`, `Query_Execute` | `GET` or `POST /v1/workspaces/{workspaceId}/query`, where `workspaceId` is the workspace's `customerId` | The workspace, plus each workspace in the body's `workspaces` |
| `Query_GetWithResourceId`, `Query_ExecuteWithResourceId` | `GET` or `POST /v1/{resourceId}/query` | Rows whose `_ResourceId` is the resource, from every workspace its settings send to ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/azure-resource-queries)) |

`POST` takes `{"query", "timespan", "workspaces"}` (`QueryBody`, [L1535-L1557](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/OperationalInsights.json#L1535-L1557)). `timespan` is applied in addition to any time filter in the query. The answer is `{"tables":[{"name":"PrimaryResult","columns":[{"name","type"}],"rows":[[...]]}]}` (`QueryResults`, [L1559-L1620](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/OperationalInsights.json#L1559-L1620); the table name from the [example](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/examples/la-get-example.json#L14)). `$batch` and `metadata` stay `501`. The `Prefer: wait=` timeout is accepted and has no effect, because every supported query answers within it.

### Query language subset

KQL is large. The subset is what a test writes to check that records arrived, and what Learn's query API pages use:

| Part | Supported |
|---|---|
| Source | One table name, or `union` of named tables |
| Tabular operators | `where`, `project`, `extend` with a column or literal, `summarize` with `count()`, `sum()`, `avg()`, `min()`, `max()` and `dcount()` `by` columns and `bin(TimeGenerated, <timespan>)`, `count`, `take` and `limit`, `top N by`, `order by` and `sort by` with `asc` or `desc` |
| Predicates | `==`, `!=`, `<`, `<=`, `>`, `>=`, `and`, `or`, `not()`, `has`, `contains`, `startswith`, `in`, `isnotempty()` |
| Scalars | String, number, `bool`, `datetime()` and `timespan` literals such as `1h`, `ago()`, `now()` |

`ago()` and `now()` read the service time. Each column has one of the data types the specification lists ([ColumnDataType, L533-L547](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/OperationalInsights.json#L533-L547)).

Errors use the `ErrorResponse` envelope `{"error":{"code","message","innererror"}}` ([Specified, L605-L690](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/monitor/data-plane/OperationalInsights/stable/v1/OperationalInsights.json#L605-L690)), which `LogsQueryClient` raises as `HttpResponseError` with the code and message:

| Query | Answer | Evidence |
|---|---|---|
| Malformed KQL | `400` `{"error":{"message":"The request had some invalid properties","code":"BadArgumentError","innererror":{"code":"SyntaxError","message":"Syntax Error"}}}` | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#query-syntax-error) |
| A table name with no checked-in schema record | `501` in the same envelope, code `NotImplemented`, naming the table | Unknown: the same page lists `BadArgumentError` for invalid queries, but no inspected source shows the inner code for this case |
| Valid KQL outside the subset, such as `join` or `parse` | `501` in the same envelope, code `NotImplemented`, message naming the operator or function | Azure accepts the query, so no Azure error applies ([Support only proven behavior](principles.md#p3-support-only-proven-behavior): "An unsupported operation fails with an error that names the operation.") |
| An unknown workspace ID on a valid path | `501` in the same envelope, naming the workspace ID | Unknown: [path not found](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#path-not-found) covers a misspelled path or an unsupported verb, not an unknown workspace |
| An unknown resource ID | `404` `ResourceNotFoundError` | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/azure-resource-queries#azure-resource-doesnt-exist) |
| A resource query by a caller without access to the resource | `403` `{"error":{"message":"The provided credentials have insufficient access to perform the requested operation","code":"InsufficientAccessError","innererror":{"code":"AuthorizationFailedError","message":...}}}` | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/azure-resource-queries#no-access-to-resource) |
| A `POST` without a JSON body or without `Content-Type: application/json` | `200` with an empty body | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#missing-json-or-content-type) |
| A workspace without rows | `204` with no body | [Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#no-data-in-workspace) |

### Tables

| Table | Written by | Schema source |
|---|---|---|
| `AzureActivity` | A subscription diagnostic setting | [AzureActivity reference](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/tables/azureactivity) |
| `AzureDiagnostics` | A resource setting with `logAnalyticsDestinationType` `null`, for a category in that mode | [AzureDiagnostics reference](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/tables/azurediagnostics) |
| `AzureMetrics` | A resource setting with `AllMetrics` | [AzureMetrics reference](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/tables/azuremetrics) |
| A resource-specific table | A resource setting with `Dedicated`, for a category in that mode, as the service declares | That table's page in the [table reference](https://learn.microsoft.com/en-us/azure/azure-monitor/reference/tables-index) |

Each table's columns are a checked-in record taken from its Learn page, holding each column's name and type, and a test compares the columns a query returns with the record. A row fills the columns its source knows and leaves the rest empty, as `AzureDiagnostics` does in Azure for columns another service writes. Every table has `TimeGenerated`, `_ResourceId` and `Type`. A workspace holds at most 50,000 rows across its tables and drops the oldest first, and all workspaces hold at most 200,000 rows, about 195 MiB at 1 KiB a row (decision 3). `retentionInDays` is stored and shown as set, but it doesn't govern what Azure Double keeps: the row limit does, whatever a row's age, and the portal shows the row limit beside the field.

### Clients this makes work

`az monitor log-analytics workspace create`, `show`, `list` and `delete`; `az monitor log-analytics query` from the `log-analytics` extension; and `LogsQueryClient.query_workspace` and `query_resource` in `azure-monitor-query` 2.0.0.

## Alerts

Alerts stay out of this design. Metric, log and Activity Log alert rules and action groups need a scheduled evaluator over service time and notification delivery by mail, SMS or webhook. [Scheduled evaluations](ambient-conditions.md#scheduled-evaluations) defines how service time drives scheduled work, and the metric and log stores here are the inputs an evaluator reads, so alerts are a separate design once those stores land. Their resource types stay unregistered, and ARM answers them as any unregistered type, as the coverage matrix records.

## Host names, authentication and clouds

| Surface | `--addressing localhost` | `--addressing named` | Token audience accepted |
|---|---|---|---|
| Activity Log, diagnostic settings, metrics, workspaces | The ARM listener | `https://management.<suffix>:7401/` | The cloud profile's ARM audiences, as for every ARM route |
| Log Analytics query | A `loganalytics` listener on its own port | `https://loganalytics.<suffix>:<port>/` | The listener's origin, the cloud's `logAnalyticsResourceId`, and `https://api.loganalytics.io` under the public profile |

[Choose the addressing](../start-azure-double.md#choose-the-addressing) defines `<suffix>`, `azure-double.localhost` by default. The `loganalytics` listener is opt-in, like Blob, Queue and App Configuration, and its name joins the [listener names](../management.md#listener-names). The cloud profile in [crates/azure-double-cloud](../../crates/azure-double-cloud/src/lib.rs) gains a Log Analytics resource ID: `https://loganalytics.<suffix>` under Azure Double's cloud and `https://api.loganalytics.io` under the public profile. `GET /metadata/endpoints` publishes it as `logAnalyticsResourceId`, so `az cloud register` gives the query command its host and scope.

Each accepted audience follows from a client: `LogsQueryClient` asks for `<endpoint origin>/.default` unless the test passes `audience`, the CLI extension asks for `<logAnalyticsResourceId>/.default` under a cloud it doesn't name, and a test under the public profile may pass `audience="https://api.loganalytics.io"`. A missing token gets the published `401` `{"error":{"code":"AuthenticationFailed","message":"Authentication failed. The 'Authorization' header is missing."}}` ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#no-authentication-provided)). A token for another audience, such as ARM's, is never accepted on the query host. The published [invalid token audience](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#invalid-token-audience) answer is the reverse case, a Log Analytics token sent to ARM, so the status and body for this case are Unknown. Security requires a refusal, so Azure Double answers `401` with code `AuthenticationFailed` in the same envelope and a message naming the audience it expected. That answer is Inferred: it's the published refusal for a request the host can't authenticate, and a token for another audience authenticates nothing on this host.

### Built-in roles

Azure RBAC governs every surface here once the role-based access design enforces it. The three Monitor roles come from that design's built-in role record:

| Role | ID | Grants here |
|---|---|---|
| Monitoring Reader | `43d0d8ad-25c7-4714-9337-8ba259a9fe05` | `*/read` and `Microsoft.OperationalInsights/workspaces/search/action`: the Activity Log, settings, categories, metrics and workspaces, and queries through `*/read` as below |
| Monitoring Contributor | `749f88d5-cbae-40b8-bcfc-e573ddc772fa` | Adds `Microsoft.Insights/DiagnosticSettings/*`, `eventtypes/*`, `MetricDefinitions/*`, `Metrics/*` and `Microsoft.OperationalInsights/workspaces/write` |
| Log Analytics Reader | `73c42c96-874c-492b-b04d-ab87d138a893` | `*/read`, `Microsoft.OperationalInsights/workspaces/analytics/query/action` and `workspaces/search/action` |

The IDs and actions are [Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/monitor). A workspace query checks `Microsoft.OperationalInsights/workspaces/query/read` on the workspace, and `workspaces/query/<table>/read` is the legacy per-table method ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/manage-access#workspace-permissions)). Monitoring Reader can query: "Users with Reader, Monitoring Reader, or other read roles can query this table" for a table at the default `General` protection level ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/manage-access#protected-tables-preview)), and every Azure Double table is at that level. A resource query skips the workspaces the caller can't read and returns `200` with the rest, as Azure does ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/azure-resource-queries#partial-access)). A refused workspace query gets `403 InsufficientAccessError` ([Published](https://learn.microsoft.com/en-us/azure/azure-monitor/logs/api/timeouts#insufficient-permissions)).

## Portal

The portal shows entities, not JSON, following the [portal extensions design](portal-extensions.md#what-a-provider-adds), the [resource panel](portal-extension-host.md#the-resource-panel), and [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface):

- **Activity Log.** A page and a tab on each subscription, resource group and resource. Rows show time, operation, status, caller and resource, filtered by time range, status and caller. A long-running write shows one row, at its outcome. Selecting a row opens its fields as labeled rows: claims, authorization, correlation ID and the request it came from.
- **Diagnostic settings.** A tab on each resource whose service declares categories: the settings, and a form with a checkbox per category and category group, `AllMetrics`, a workspace picker and the collection mode where the category offers both. The form offers a workspace as the only destination, and a note names the refused destination types and links their coverage rows.
- **Metrics.** A tab on each resource that declares metrics: a line chart of one metric with aggregation, grain and a dimension split, and the same data as a table under the chart for keyboard and screen-reader use.
- **Logs.** A tab on each workspace and each resource with settings: a query box, the time range, and the result as a grid with typed columns. A refused query shows its code, message and the operator named. The workspace's details show `retentionInDays` beside the row limit that governs what's kept.

Each part reads the same management operations as the command line, so the portal, `azure-double monitor` and automation see the same state ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)).

## Layers

Each layer has one purpose, merges on its own, and comes with tests that send real HTTP from the released clients this page names: the Azure CLI 2.94.1 image with the `log-analytics` extension 1.0.0b3, `azure-mgmt-monitor` 7.0.0, `azure-monitor-query` 1.4.1 and 2.0.0, `@azure/arm-monitor` 8.0.0 and `Azure.ResourceManager.Monitor` 1.3.1. No test checks text in source or a document.

1. **Activity Log endpoint.** Serve `ActivityLogs_List` at `2015-04-01` over the existing projection, with the filter grammar except `caller` and `status`, `$select`, `nextLink` and the recorded 90-day answer. A `caller` or `status` term answers `501` naming the term until layer 2. Tests: `az monitor activity-log list` after `az group create`, with `--resource-group`, `--resource-id`, `--namespace` and `--correlation-id`; `--start-time` 91 days before a set service time gets the recorded `400` body; `activity_logs.list` in Python, `activityLogs.list` in JavaScript and `GetActivityLogs` in .NET page through more events than one page holds and return each once.
2. **Caller, claims and the CLI's extra terms.** Depends on role-based access layer 5 in [#729](https://github.com/Azure/double/pull/729), which records the allowed principal and fills `caller` and `authorization`. Add the tenant, claim subset, client request ID and client to the request record, fill `claims` and `tenantId`, and match the `caller eq` and `status eq` terms. Tests: `az group create` signed in as a user and as a service principal, then `az monitor activity-log list --caller <name>` returns the event with that caller; `--status Succeeded` returns it and `--status Failed` doesn't; `azure-double request list` shows the client `AZURECLI/2.94.1`; the request-log file holds no token.
3. **Long-running writes and the event ring.** Add the outcome record, the `EndRequest` event it makes, and the 10,000-event ring. Tests: `az group delete` without `--no-wait` gives exactly one event for the delete's correlation ID, an `EndRequest` with status `Succeeded`, and `--status Started` returns no event for it; the write still lists after 1,500 secret reads.
4. **Metric store and Key Vault metrics.** Add the minute-bucket store, the request measures, the declaration's metric mapping, the series limit, and the three metric operations at every version in the table. Tests: after a stopped service time and five `az keyvault secret set` calls, `az monitor metrics list --metric ServiceApiHit --interval PT1M` returns a total of 5 in one bucket; `MetricsQueryClient.query_resource` with `filter="ActivityName eq '*'"` splits by operation; `list-definitions` and `list-namespaces` match the recorded forms; .NET at `2021-05-01` and Python at `2024-02-01` read the same values; with the series limit set to 2 at startup, a third series makes `az monitor metrics list` for that metric fail with `501` naming the limit, and the management API reports the drop.
5. **Metrics for each emulated service.** One small change per service adds its published metric mapping and any emitted gauge. Tests: each service's mapped metric through `az monitor metrics list` and `@azure/arm-monitor`; an emitted gauge read at `PT1H` gives the average of its minute values, and at `PT1M` gives `501` naming the grain when the metric doesn't publish it.
6. **Log Analytics workspaces.** Add the workspace type, its operation status route and the Log Analytics resource ID in the cloud profile and metadata. Tests: `az monitor log-analytics workspace create` polls to `Succeeded` and shows a `customerId` that a seeded run reproduces; `show`, `list` and `delete`; `az cloud show` after `az cloud register` lists the endpoint.
7. **Diagnostic settings.** Add the extension-resource routing at ARM, the setting and category operations, category declarations and destination checks. Tests: `az monitor diagnostic-settings create` on a vault with a workspace, then `list`, `show` and `delete` with the recorded statuses and `id` casing; `categories list` names `AuditEvent`; a missing workspace, a sixth setting, an undeclared category and a metric category other than `AllMetrics` each give `501` naming the case; `--storage-account`, `--event-hub-rule` and a body with `serviceBusRuleId` or `marketplacePartnerId` each give `501` naming the field, and `list` afterwards shows no setting; .NET `GetDiagnosticSettings(scope)` and JavaScript `diagnosticSettings.createOrUpdate` round-trip a setting.
8. **Query API.** Add the `loganalytics` listener, the audiences, the row store, the subset parser and evaluator, and delivery to `AzureDiagnostics` and declared resource-specific tables. Tests: after a vault setting and two secret reads, `az monitor log-analytics query --workspace <customerId> --analytics-query "AzureDiagnostics | where Category == 'AuditEvent' | summarize count() by OperationName"` returns the counts; `LogsQueryClient.query_workspace` and `query_resource` return the same rows; a `join` raises `HttpResponseError` with `NotImplemented` and `join` in the message; a malformed query gives the published `SyntaxError` body; an unknown table and an unknown workspace ID each give `501` naming them; a request without a token gets the published `401` body; a token for ARM's audience gets `401 AuthenticationFailed` naming the expected audience, and no rows.
9. **Activity Log and metrics to workspaces.** Add subscription settings, `AzureActivity` and `AzureMetrics`. Tests: `az monitor diagnostic-settings subscription create` with a workspace, then `az group create` and a query on `AzureActivity` returns the write with its caller; `AllMetrics` on a vault gives `AzureMetrics` rows for `ServiceApiHit`.
10. **Portal.** Add the Activity Log page and tabs, the diagnostic settings, metrics and logs tabs, with browser tests for each, keyboard use, and the accessibility checks the portal runs.

Each layer updates the [Activity Log coverage](../providers/monitor/README.md) and its service's coverage page with what it serves and what stays unsupported, including each refused destination field.

## Decisions for review

Each choice below follows from the sources and principles above, and each has a cost a reviewer weighs before the design merges.

1. **KQL subset depth.** Options: (a) the subset above; (b) a wider subset with `join`, `parse`, `mv-expand` and string functions; (c) embed an existing KQL engine. Recommendation: (a). It covers the queries a test writes to check arrival and counts, and anything else fails naming the operator. Its cost: a test that copies a production query with `join` fails until the subset grows, one operator per change with its own test. (c) brings a large dependency and a second source of semantics.
2. **Metrics derived and emitted.** Options: (a) derived from the request record only; (b) derived, plus values a service emits through the monitor. Recommendation: (b), with derivation as the default. Request metrics need no service code beyond a mapping, and capacity metrics such as `UsedCapacity` have no request to derive from, so a service emits them as gauges at their published grains. Its cost: one more call in the provider contract.
3. **Where the data lives and its limits.** Options: (a) in process memory with fixed limits, lock-free like the request ring; (b) in the state store. Recommendation: (a), with 10,000 events, 2,000 metric series over 24 hours of service time, and 50,000 rows per workspace and 200,000 in all. At the fullest that's about 39 MiB of events (10,000 × 4 KiB), 88 MiB of metric buckets (2,000 × 1,440 × 32 bytes), 195 MiB of rows (200,000 × 1 KiB) and 2 MiB of request-record growth: about 325 MiB in all. The state store holds resources with versions and preconditions, which telemetry appends don't need. Its cost: a long-running instance drops the oldest events and rows, and the management API reports each drop count so a test can tell. A metrics query that would read a refused series fails naming the limit instead of returning a short total. The limits are startup settings with these defaults, so a test can lower them.
4. **Persistence across restart.** Options: (a) workspaces and settings persist with other ARM resources in a saved environment, and events, metrics and rows don't; (b) everything persists in the snapshot. Recommendation: (a). [State store limits](state-store.md#limits) say state lives in the process, and [Save and restore an environment](arm-control-plane.md#save-and-restore-an-environment) restores resources. A test that needs data after a restart makes it again under a set service time. Its cost: the portal's charts and logs are empty after a restart.
5. **Storage, Event Hubs, Service Bus and partner destinations.** Options: (a) refuse `storageAccountId`, `eventHubAuthorizationRuleId` and `eventHubName`, `serviceBusRuleId` and `marketplacePartnerId` with `501` naming the field; (b) store and check Storage and Event Hubs destinations but deliver nothing; (c) deliver to Storage blobs and Event Hubs. Recommendation: (a). Option (b) conflicts with [Support only proven behavior](principles.md#p3-support-only-proven-behavior), whose test asks: "Could a client get a success response for something Azure Double doesn't actually do?" Under (b) a `PUT` with a storage account answers `200` and nothing arrives. Its cost: a template or command that sends a storage account, alone or beside a workspace, is refused until Storage delivery exists, as the recorded setting `test01` would be: its request sends only `storageAccountId` ([Recorded, L587-L590](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L587-L590)). The recorded workspace setting `test02` sends only `workspaceId` ([Recorded, L836-L839 and L858](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L836-L858)), and Azure answers it `200` ([Recorded, L889](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/monitor/tests/latest/recordings/test_monitor_diagnostic_settings_scenario.yaml#L889)). An event hub is refused the same way until Event Hubs delivery exists. (c) waits until those services' data planes exist, and each destination then moves from refused to delivered with its own layer.
6. **Activity Log filter terms outside the specification.** Options: (a) only the specified grammar; (b) also the terms the Azure CLI sends: `resourceId`, `caller` and `status`. Recommendation: (b). [Work with the clients customers ship](principles.md#p4-work-with-the-clients-customers-ship), and the CLI's `--resource-id`, `--caller` and `--status` options send them. Its cost: Azure's answer to those terms is unrecorded, so their matching is Inferred and may differ from Azure's in a case a recording later shows.
7. **`Dedicated` for a category without a resource-specific table.** Options: (a) write to `AzureDiagnostics`; (b) `501`. Recommendation: (b), naming the category, until a recording shows Azure's behavior.
8. **The metrics batch client.** Options: (a) leave `azure-monitor-querymetrics` `MetricsClient` and its regional batch host out; (b) add a regional metrics listener. Recommendation: (a). `azure-mgmt-monitor` 7.0.0 is the documented replacement for `MetricsQueryClient` and uses ARM. Its cost: a test written against `MetricsClient` doesn't run, and the coverage matrix says so.

## Open questions

Each item below is Unknown. Azure Double answers it as stated until a public source shows Azure's answer:

- Whether Azure writes a `BeginRequest` event with status `Started` when an ARM write starts. Azure Double writes none, and a long-running write makes one `EndRequest` at its outcome.
- The Activity Log's answer to a missing `$filter`, a malformed filter, and an unknown `$select` name: `501` naming the case.
- Azure's answer to the `resourceId`, `caller` and `status` terms the CLI sends. Azure Double matches them, and the matching is Inferred (decision 6).
- The diagnostic settings errors for a missing destination, a sixth setting, two destinations of one type, an undeclared category, and the status and code of "Metric category 'xxxx' is not supported": `501` naming the case.
- The metrics error for an undeclared metric name, an undeclared grain, and a window longer than one month at a grain other than `PT1M`: `501` naming the case.
- The query answer for a table name without a schema record and for an unknown workspace ID: `501` naming the case.
- Azure's handling of `Dedicated` for a category without a resource-specific table: `501` naming the category (decision 7).
- The status and body for a token of another audience on the query host. Security requires a refusal, so Azure Double answers `401 AuthenticationFailed`, Inferred, and never `501`.
