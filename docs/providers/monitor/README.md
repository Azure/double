# Azure Monitor

The Azure Monitor emulation is a read-only [Activity Log](https://learn.microsoft.com/en-us/azure/azure-monitor/essentials/activity-log) that Azure Double builds from the [request log](../../management.md#request-log). It serves no Azure Monitor HTTP endpoint. A person, a script, or an agent reads it with `azure-double monitor activity-log list`, or with `GET /api/management/monitor/activity-log` on the Portal listener, and sees each Resource Manager write as an `EventData` object in the shape of the Microsoft.Insights Activity Log. Nothing is stored beyond the request log, so the Activity Log holds the newest 1,000 requests at most.

## What it emulates

An event carries the fields that a recorded request can fill: its time, its resource ID and the subscription and resource group in it, its operation name and resource type, its status, a correlation ID, and the HTTP method and status. It has no caller, claims, authorization, tenant, or client address, because the request log never records them. Each event's `properties.requestSequence` is the sequence of its request, which `azure-double request list` shows.

The time of an event is the [service time](../../management.md#service-time) at which the write ended. Its `correlationId` is the `x-ms-correlation-request-id` header of the response when that was a GUID, and a GUID built from the request's sequence otherwise.

## Operation coverage

| Case | Status | Evidence |
|---|---|---|
| A write to a resource group | Implemented, tested | [Activity Log event schema](https://learn.microsoft.com/en-us/rest/api/monitor/activity-logs/list); test `each_write_shape_names_its_operation_provider_type_and_scope` in `crates/azure-double-monitor/tests/activity_log.rs` |
| A write to a resource under a subscription or a resource group, and to a child resource | Implemented, tested | Same source and test |
| A write to an extension resource, such as a lock or a policy assignment | Implemented, tested | Same source and test |
| A role assignment write at subscription or resource group scope | Implemented, tested | Same source; test `a_role_assignment_write_is_an_event_in_its_scope` |
| A write that ended in an error status becomes a `Failed` event with its status | Implemented, tested | Same source; test `a_write_that_did_not_succeed_is_a_failed_event_with_its_status` |
| A write a provider's route answered | Implemented, tested | `a_write_a_route_answered_is_an_activity_log_event_and_one_nothing_served_is_not` in `crates/azure-double/src/requests.rs` |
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
- An event's `status` is `Succeeded` for any answer below 400 and `Failed` for any other. A write that a provider answers with `202 Accepted` reads `Succeeded` as soon as the answer is recorded, because the monitor doesn't follow a long-running operation to its result. Azure shows a start event and later a result event for such a write: the [Activity Log schema](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/activity-log-schema) says the Administrative category records both the start and the final success or failure of a write, delete, or action that starts processing.
- Azure takes minutes to show an event. An event here is listed as soon as the answer is recorded.
