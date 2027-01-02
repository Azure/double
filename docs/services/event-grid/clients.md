# Tested clients

[Azure Event Grid](README.md) / Tested clients

The released client tests of Azure Event Grid, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Messaging.EventGrid` 5.0.0<br>`Azure.Messaging.EventGrid.Namespaces` 1.1.0<br>`Azure.ResourceManager.EventGrid` 1.1.0<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/event-grid/suite.toml)<br>[pack.json](../../../tests/acceptance/event-grid/pack.json)<br>[EventGridAcceptance.csproj](../../../tests/acceptance/event-grid/EventGridAcceptance.csproj) | `cargo xtask acceptance-suite event-grid` |

`suite.toml` lists the required cases, and the project file pins the clients. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the clients on Linux with rootless Podman, offline, against the opt-in listener. Rust request tests in [event_grid.rs](../../../crates/azure-double/tests/event_grid.rs) also cover the limits, malformed requests, lock and event lifetimes, and the management operation.

- One run imports one tenant with new IDs and a random secret. The cases share its resources, so each builds on the ones before it.
- The test imports the tenant and lists accepted events with plain HTTP requests to the management API. Every Resource Manager and Event Grid request comes from a released client.
- The test turns off the credential's authority validation in its own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. It shows how the service treats a token, not that an unchanged application can sign in.

`EVENT_GRID_PORTAL`, `EVENT_GRID_AUTHORITY`, and `EVENT_GRID_RESOURCE_MANAGER` name another loopback address for the portal, the authority, and Resource Manager.

## Runs against Azure

No run has compared these cases with Azure Event Grid, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1423](https://github.com/Azure/double/issues/1423) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released clients, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `arm-topic-create-event-grid-schema` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-topic-create-cloudevents-schema` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-topic-get` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-topic-list-keys` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-event-grid-one-key` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-event-grid-batch-key` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-cloudevents-key` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-event-grid-sas-token` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-cloudevents-sas-token` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-event-grid-entra-token` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-cloudevents-entra-token` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-wrong-key` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-schema-mismatch-event-grid-to-cloudevents-topic` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-schema-mismatch-cloudevents-to-event-grid-topic` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid 5.0.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-namespace-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-namespace-topic-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `arm-namespace-event-subscription-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventGrid 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-publish-one-and-receive` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-publish-batch-and-receive` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-acknowledge` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-release` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-reject` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `namespace-acknowledge-unknown-lock-token` | Supported | Required. Acceptance: passed with Azure.Messaging.EventGrid.Namespaces 1.1.0 on runner dotnet-event-grid. [Details](#coverage-details) |
| `publish-wrong-key-error-text` | Unsupported | Microsoft's page gives 401 for a wrong key, not its code or message, so no scenario asserts them. Azure Double answers Unauthorized. Sources: https://learn.microsoft.com/en-us/azure/event-grid/post-to-custom-topic; https://github.com/Azure/double/issues/1423 |
| `publish-schema-mismatch-error-text` | Unsupported | Microsoft's page gives 400 for the wrong schema, not its code or message, so no scenario asserts them. Azure Double answers BadRequest. Sources: https://learn.microsoft.com/en-us/azure/event-grid/post-to-custom-topic; https://github.com/Azure/double/issues/1423 |
| `namespace-acknowledge-unknown-lock-token-error-text` | Unsupported | No recording shows Azure's answer for an unknown lock token, so no scenario asserts its code or message. Azure Double answers BadToken, as the specification's example does. Sources: https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/eventgrid/data-plane/EventGridNamespace/stable/2024-06-01/EventGrid.json#L562-L776; https://github.com/Azure/double/issues/1423 |
| `accepted-events-review-request` | Unsupported | The list of accepted events is Azure Double's own management operation, so no released client sends it. The publish scenarios read it, and a Rust request test covers it. Sources: crates/azure-double/tests/event_grid.rs |
| Signing in again after a claims challenge. | Unsupported | No source shows Event Grid answering a token with a claims challenge, so Azure Double never sends one. Sources: https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/eventgrid/data-plane/EventGridNamespace/stable/2024-06-01/EventGrid.json; docs/design/principles.md |
| Push delivery to event handlers, event subscriptions of custom topics, filters, and dead-letter destinations. | Unsupported | Azure Double pushes no event, and a namespace's subscriptions are queues. Sources: https://learn.microsoft.com/en-us/azure/event-grid/overview; docs/design/principles.md |
| Domains, system topics, partner topics, and the MQTT broker. | Unsupported | Resource Manager answers 501 for them, and the listener serves only custom topics and namespace topics. Sources: https://learn.microsoft.com/en-us/azure/event-grid/overview; docs/design/principles.md |
| Publishing to a namespace with its access key. | Unsupported | The namespace routes accept only Microsoft Entra tokens, and Resource Manager doesn't serve a namespace's keys. Sources: https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/eventgrid/data-plane/EventGridNamespace/stable/2024-06-01/EventGrid.json; docs/design/principles.md |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `instance discovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `arm-topic-create-event-grid-schema` | Topics_CreateOrUpdate | Microsoft Entra token |
| `arm-topic-create-cloudevents-schema` | Topics_CreateOrUpdate | Microsoft Entra token |
| `arm-topic-get` | Topics_Get | Microsoft Entra token |
| `arm-topic-list-keys` | Topics_ListSharedAccessKeys | Microsoft Entra token |
| `publish-event-grid-one-key` | PublishEventGridEvents | Key |
| `publish-event-grid-batch-key` | PublishEventGridEvents | Key |
| `publish-cloudevents-key` | PublishCloudEventEvents | Key |
| `publish-event-grid-sas-token` | PublishEventGridEvents | Shared access signature |
| `publish-cloudevents-sas-token` | PublishCloudEventEvents | Shared access signature |
| `publish-event-grid-entra-token` | PublishEventGridEvents | Microsoft Entra token |
| `publish-cloudevents-entra-token` | PublishCloudEventEvents | Microsoft Entra token |
| `publish-wrong-key` | PublishEventGridEvents | Wrong key |
| `publish-schema-mismatch-event-grid-to-cloudevents-topic` | PublishCloudEventEvents | Key |
| `publish-schema-mismatch-cloudevents-to-event-grid-topic` | PublishCloudEventEvents | Key |
| `arm-namespace-create` | Namespaces_CreateOrUpdate | Microsoft Entra token |
| `arm-namespace-topic-create` | NamespaceTopics_CreateOrUpdate | Microsoft Entra token |
| `arm-namespace-event-subscription-create` | NamespaceTopicEventSubscriptions_CreateOrUpdate | Microsoft Entra token |
| `namespace-publish-one-and-receive` | PublishCloudEvent<br>ReceiveCloudEvents | Microsoft Entra token |
| `namespace-publish-batch-and-receive` | PublishCloudEvents<br>ReceiveCloudEvents | Microsoft Entra token |
| `namespace-acknowledge` | AcknowledgeCloudEvents | Microsoft Entra token |
| `namespace-release` | ReleaseCloudEvents<br>ReceiveCloudEvents | Microsoft Entra token |
| `namespace-reject` | RejectCloudEvents | Microsoft Entra token |
| `namespace-acknowledge-unknown-lock-token` | AcknowledgeCloudEvents | Microsoft Entra token |
