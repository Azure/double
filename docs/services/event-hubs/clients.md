# Tested clients

[Azure Event Hubs](README.md) / Tested clients

The released client tests of Azure Event Hubs, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Messaging.EventHubs` 5.12.2<br>`Azure.ResourceManager.EventHubs` 1.3.0<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/event-hubs/suite.toml)<br>[pack.json](../../../tests/acceptance/event-hubs/pack.json) | `cargo xtask acceptance-suite event-hubs` |
| Python | [`azure-eventhub` 5.15.1](https://pypi.org/project/azure-eventhub/5.15.1/) | [suite.toml](../../../tests/acceptance/event-hubs/python/suite.toml)<br>[pack.json](../../../tests/acceptance/event-hubs/python/pack.json) | `cargo xtask acceptance-suite event-hubs/python` |

Each `suite.toml` pins the client versions and lists the required cases: 39 for .NET and 6 for Python. The .NET suite excludes `operation-outside-slice-refused`, because no source shows Azure refusing idempotent publishing. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs a suite on Linux with Podman, and the [acceptance suite README](../../../tests/acceptance/event-hubs/README.md) describes its images.

Rust request tests in [`event_hubs.rs`](../../../crates/azure-double/tests/event_hubs.rs) and the unit tests of [azure-double-event-hubs](../../../crates/azure-double-event-hubs/README.md) cover the same behaviors without a client.

## Runs against Azure

Add `--azure <subscription> --test-tenant <tenant-id>` to run the .NET cases against Azure, as [Run suites against Azure](../../run-suites-against-azure.md) describes. The driver leaves out `CustomEndpointAddress` and waits 5 seconds instead of 2 for the next event. The Python suite doesn't run against Azure.

A recording of HTTP exchanges can't hold AMQP, so no recording or report is committed, as [Compared suites](../../run-suites-against-azure.md#compared-suites) says. [Differences from Azure](differences.md) gives the dates of the measurements it cites.

## Cases by client

The matrix lists each case of the .NET suite with its result, the work outside this slice, and the operations other services serve.

<!-- coverage-matrix:start -->
Over `amqp`:

| Behavior | Status | Evidence or reason |
|---|---|---|
| `amqp-native-listener-session` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `eventhub-properties-read` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `send-batch-read-partition-from-start` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `read-is-non-destructive` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `read-after-sequence-number` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `read-from-latest-position` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `send-by-partition-key` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `send-without-partition` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `partition-properties-after-send` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `partition-properties-empty` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `producer-missing-event-hub` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `consumer-missing-event-hub` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `consumer-missing-consumer-group` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `wrong-key-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `read-from-other-positions` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `events-spread-across-partitions` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `partition-properties-match-events` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `recreated-event-hub-is-empty` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `higher-owner-level-takes-over` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `reader-without-owner-level-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `signature-for-another-event-hub-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `expired-signature-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `event-too-large-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `event-hubs-take-turns-separately` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `sixth-reader-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `equal-owner-level-takes-over` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `signature-expires-on-open-links` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `basic-event-too-large-refused` | Supported | Required. Acceptance: passed with Azure.Messaging.EventHubs 5.12.2 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.ResourceManager 1.14.0, Azure.ResourceManager.EventHubs 1.3.0. [Details](#coverage-details) |
| `operation-outside-slice-refused` | Not implemented | The scenario's validation is open: Azure serves the operations that the use case sets aside, such as idempotent publishing, so no recorded source shows it refusing one, and no source gives the EventHubsException reason to expect. The listener refuses idempotent publishing with `amqp:not-implemented`, which the request tests check. |

Over `http`:

| Behavior | Status | Evidence or reason |
|---|---|---|
| `namespace-create-and-get` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `namespace-root-authorization-rule` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `namespace-list-keys` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `eventhub-create` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `eventhub-get` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `eventhub-list-by-namespace` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `eventhub-delete` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `consumer-group-create-and-list` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `basic-consumer-group-refused` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `consumer-group-limit` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `event-hub-limit` | Supported | Required. Acceptance: passed with Azure.ResourceManager.EventHubs 1.3.0 on runner dotnet-event-hubs; suite dependencies: Azure.Identity 1.21.0, Azure.Messaging.EventHubs 5.12.2, Azure.ResourceManager 1.14.0. [Details](#coverage-details) |
| `token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `openid-configuration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `Subscriptions_List` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |
| `ResourceGroups_CreateOrUpdate` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |

Not tied to one protocol:

| Behavior | Status | Evidence or reason |
|---|---|---|
| EventProcessorClient with Blob checkpoints, PartitionReceiver, idempotent and buffered publishing, retention expiry, Capture, schema registry, Kafka, HTTP data API, WebSockets, Entra ID data authorization, geo-replication, throttling, dedicated clusters, and other languages. | Unsupported | The use case puts these outside this slice. The listener refuses idempotent publishing with an AMQP error, and [Differences from Azure](differences.md#features-outside-the-emulation) describes the others. Applies Support only proven behavior (docs/design/principles.md#p3-support-only-proven-behavior). Sources: https://learn.microsoft.com/azure/event-hubs/event-hubs-features |
<!-- coverage-matrix:end -->

### Coverage details

The acceptance driver in [Program.cs](../../../tests/acceptance/event-hubs/Program.cs) runs one test for each scenario.

| Scenario | Driver test |
|---|---|
| `namespace-create-and-get` | `test_namespace_create_and_get` |
| `namespace-root-authorization-rule` | `test_namespace_root_authorization_rule` |
| `namespace-list-keys` | `test_namespace_list_keys` |
| `eventhub-create` | `test_eventhub_create` |
| `eventhub-get` | `test_eventhub_get` |
| `eventhub-list-by-namespace` | `test_eventhub_list_by_namespace` |
| `eventhub-delete` | `test_eventhub_delete` |
| `consumer-group-create-and-list` | `test_consumer_group_create_and_list` |
| `amqp-native-listener-session` | `test_amqp_native_listener_session` |
| `eventhub-properties-read` | `test_eventhub_properties_read` |
| `send-batch-read-partition-from-start` | `test_send_batch_read_partition_from_start` |
| `read-is-non-destructive` | `test_read_is_non_destructive` |
| `read-after-sequence-number` | `test_read_after_sequence_number` |
| `read-from-latest-position` | `test_read_from_latest_position` |
| `send-by-partition-key` | `test_send_by_partition_key` |
| `send-without-partition` | `test_send_without_partition` |
| `partition-properties-after-send` | `test_partition_properties_after_send` |
| `partition-properties-empty` | `test_partition_properties_empty` |
| `producer-missing-event-hub` | `test_producer_missing_event_hub` |
| `consumer-missing-event-hub` | `test_consumer_missing_event_hub` |
| `consumer-missing-consumer-group` | `test_consumer_missing_consumer_group` |
| `wrong-key-refused` | `test_wrong_key_refused` |
| `read-from-other-positions` | `test_read_from_other_positions` |
| `events-spread-across-partitions` | `test_events_spread_across_partitions` |
| `partition-properties-match-events` | `test_partition_properties_match_events` |
| `recreated-event-hub-is-empty` | `test_recreated_event_hub_is_empty` |
| `higher-owner-level-takes-over` | `test_higher_owner_level_takes_over` |
| `reader-without-owner-level-refused` | `test_reader_without_owner_level_refused` |
| `signature-for-another-event-hub-refused` | `test_signature_for_another_event_hub_refused` |
| `expired-signature-refused` | `test_expired_signature_refused` |
| `event-too-large-refused` | `test_event_too_large_refused` |
| `event-hubs-take-turns-separately` | `test_event_hubs_take_turns_separately` |
| `sixth-reader-refused` | `test_sixth_reader_refused` |
| `equal-owner-level-takes-over` | `test_equal_owner_level_takes_over` |
| `signature-expires-on-open-links` | `test_signature_expires_on_open_links` |
| `basic-event-too-large-refused` | `test_basic_event_too_large_refused` |
| `basic-consumer-group-refused` | `test_basic_consumer_group_refused` |
| `consumer-group-limit` | `test_consumer_group_limit` |
| `event-hub-limit` | `test_event_hub_limit` |

### Python cases

The Python tests are in [run.py](../../../tests/acceptance/event-hubs/python/run.py).

| Scenario | Behavior | Test |
|---|---|---|
| `python-send-and-read` | Sends two batches to a partition and reads the three events back in order. | `test_send_and_read` |
| `python-event-over-receiver-limit` | A receiver whose link states a limit of 1,000 bytes gets a 5,000-byte event. | `test_event_over_receiver_limit` |
| `python-wrong-key-refused` | A send with a wrong key raises `AuthenticationError`. | `test_wrong_key` |
| `python-missing-event-hub-refused` | A send to an event hub that doesn't exist raises `AuthenticationError`. | `test_missing_event_hub` |
| `python-refused-event-reported` | A refused event raises `EventDataSendError`, and the next send succeeds. | `test_refused_event` |
| `python-connection-error-reported` | A connection that closes with an error makes a send raise `ConnectError`. | `test_closed_connection` |
