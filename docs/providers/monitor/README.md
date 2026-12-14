# Azure Monitor

The Azure Monitor emulation is a read-only [Activity Log](https://learn.microsoft.com/en-us/azure/azure-monitor/essentials/activity-log) that Azure Double builds from the [request log](../../management.md#request-log). It serves no Azure Monitor HTTP endpoint. A person, a script, or an agent reads it with `azure-double monitor activity-log list`, or with `GET /api/management/monitor/activity-log` on the Portal listener, and sees each Resource Manager write as an `EventData` object in the shape of the Microsoft.Insights Activity Log. Nothing is stored beyond the request log, so the Activity Log holds the newest 1,000 requests at most.

## What it emulates

An event carries the fields that a recorded request can fill: its time, its resource ID and the subscription and resource group in it, its operation name and resource type, its status, a correlation ID, and the HTTP method and status. It has no caller, claims, authorization, tenant, or client address, because the request log never records them. Each event's `properties.requestSequence` is the sequence of its request, which `azure-double request list` shows.

The time of an event is the [service time](../../management.md#service-time) at which the write ended. Its `correlationId` is the `x-ms-correlation-request-id` header of the response when that was a GUID, and a GUID built from the request's sequence otherwise.

## Operation coverage

| Case | Status | Evidence |
|---|---|---|
| A `PUT`, `PATCH`, or `DELETE` on a resource group, or on a resource at any depth under a subscription, answered by a provider | Implemented | `crates/azure-double-monitor/tests/activity_log.rs`; `a_write_a_route_answered_is_an_activity_log_event_and_one_nothing_served_is_not` in `crates/azure-double/src/requests.rs` |
| A write that no route served, or that a `421` refused | Not an event | `a_write_that_no_provider_answered_is_not_an_event` in `crates/azure-double-monitor/tests/activity_log.rs`; `a_write_no_provider_served_is_in_the_request_log_and_not_in_the_activity_log` in `crates/azure-double/tests/monitor.rs` |
| A read | Not an event | `crates/azure-double-monitor/tests/activity_log.rs` |
| Filter by subscription, resource group, and time; page by request sequence | Implemented | `crates/azure-double-monitor/tests/activity_log.rs` |
| The correlation ID and the service time of the response | Implemented | `the_monitor_reads_the_service_time_and_the_correlation_id_of_an_answer` in `crates/azure-double/src/requests.rs` |
| Roles inherited from a management group | Unsupported | [Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need): the request log records no caller |
| Writes at tenant or management-group scope | Unsupported | The projection reads subscription paths only |
| Regional fields, and the `BeginRequest` event of a long-running write | Unsupported | The request log holds one entry for each answered request, with no region |
| `POST` actions | Unsupported | The projection reads `PUT`, `PATCH`, and `DELETE` |
| An exchange that never becomes an HTTP request, and a request whose client left before the answer | Unsupported | The request log never records them |
| `GET /subscriptions/{id}/providers/Microsoft.Insights/eventtypes/management/values` | Unsupported | No listener serves the Azure Monitor HTTP API |

## Differences from Azure

- The Activity Log shows the writes that this instance answered, not those of a subscription in Azure.
- Azure takes minutes to show an event. An event here is listed as soon as the answer is recorded.
