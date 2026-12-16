# Azure Monitor

The Azure Monitor emulation is a read-only [Activity Log](https://learn.microsoft.com/en-us/azure/azure-monitor/essentials/activity-log) that Azure Double builds from the [request log](../../management.md#request-log). It serves no Azure Monitor HTTP endpoint. A person, a script, or an agent reads it with `azure-double monitor activity-log list` or `GET /api/management/monitor/activity-log` on the Portal listener. Each projected write outcome is an `EventData` object in the Microsoft.Insights Activity Log format. The projection reads only the in-memory request log, which holds at most 1,000 requests.

## What it emulates

An event carries the fields that a recorded request can fill: its time, its resource ID and the subscription and resource group in it, its operation name and resource type, its status, a correlation ID, and the HTTP method and status. It has no caller, claims, authorization, tenant, or client address, because the request log never records them. Each event's `properties.requestSequence` is the sequence of its request in the in-memory log.

The time of an event is the [service time](../../management.md#service-time) at which the write ended. Its `correlationId` is the `x-ms-correlation-request-id` header of the response when that was a GUID, and a GUID built from the request's sequence otherwise.

Pages stop before any missing request that can still be recorded. An overwritten slot does not block a later page. Use the last event's `requestSequence` as `after` to poll again; if the page is empty, use the same `after`. A failed append to the optional request log file does not stop in-memory recording. After an instance restart, start again without a cursor: sequences restart at 1, and the instance does not replay the file into the Activity Log.

## Operation coverage

The Microsoft [Activity Logs List reference](https://learn.microsoft.com/en-us/rest/api/monitor/activity-logs/list) describes the event format. The crate tests below exercise the local projection; the server tests exercise local request recording, the CLI, or the raw management HTTP surface. Neither establishes acceptance with a released Azure Monitor client.

| Case | Status | Evidence |
|---|---|---|
| A write to a resource group | Implemented | Projection: `each_write_shape_names_its_operation_provider_type_and_scope` in `crates/azure-double-monitor/tests/activity_log.rs` |
| A write to a resource under a subscription or a resource group, and to a child resource | Implemented | Same projection test |
| A write to an extension resource, such as a lock or a policy assignment | Implemented | Same projection test |
| A role assignment write at subscription or resource group scope | Implemented | Projection: `a_role_assignment_write_is_an_event_in_its_scope` |
| A write that ended in an error status becomes a `Failed` event with its status | Implemented | Projection: `a_write_that_did_not_succeed_is_a_failed_event_with_its_status` |
| A write that returns `202 Accepted` | Recorded, not projected | Projection: `an_accepted_write_stays_in_the_request_log_without_a_terminal_event` |
| A write with an outcome that a provider route answered | Implemented | Recorder-to-projection test: `a_write_a_route_answered_is_an_activity_log_event_and_one_nothing_served_is_not` in `crates/azure-double/src/requests.rs` |
| A write that no route served, or that a `421` refused | Not an event | `a_write_that_no_provider_answered_is_not_an_event` in `crates/azure-double-monitor/tests/activity_log.rs`; `a_write_no_provider_served_is_in_the_request_log_and_not_in_the_activity_log` in `crates/azure-double/tests/monitor.rs` |
| A read | Not an event | `crates/azure-double-monitor/tests/activity_log.rs` |
| Filter by subscription, resource group, and time; page by request sequence | Implemented | Projection: `crates/azure-double-monitor/tests/activity_log.rs` |
| Invalid list input | Refused | Local CLI and raw management HTTP: `the_activity_log_refuses_an_input_it_cannot_read_and_names_it` in `crates/azure-double/tests/monitor.rs` |
| The correlation ID and the service time of the response | Implemented | `the_monitor_reads_the_service_time_and_the_correlation_id_of_an_answer` in `crates/azure-double/src/requests.rs` |
| Roles inherited from a management group | Unsupported | [Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need): the request log records no caller |
| Writes at tenant or management-group scope | Unsupported | The projection reads subscription paths only |
| Regional fields, and the `BeginRequest` event of a long-running write | Unsupported | The request log holds one entry for each answered request, with no region |
| `POST` actions | Unsupported | The projection reads `PUT`, `PATCH`, and `DELETE` |
| An exchange that never becomes an HTTP request, and a request whose client left before the answer | Unsupported | The request log never records them |
| `GET /subscriptions/{id}/providers/Microsoft.Insights/eventtypes/management/values` | Unsupported | No listener serves the Azure Monitor HTTP API |

## Differences from Azure

- The Activity Log shows the writes that this instance answered, not those of a subscription in Azure.
- For a projected answer, the event's `status` is `Succeeded` below 400 and `Failed` otherwise. A `202 Accepted` response is not a final result. It stays in the request log but produces no Activity Log event: the monitor neither emits a start event nor follows a long-running operation to its result. The [Azure Activity Log schema](https://learn.microsoft.com/en-us/azure/azure-monitor/fundamentals/activity-log-schema) describes separate start and final outcome events for Administrative operations.
- An event can appear as soon as the answer is in the request log and no unresolved earlier request blocks the page.
