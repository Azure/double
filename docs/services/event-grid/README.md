# Azure Event Grid

Test applications that publish events with [Azure Event Grid](https://learn.microsoft.com/en-us/azure/event-grid/overview) locally. Create custom topics and namespaces through Resource Manager, publish with a key, a shared access signature, or a [Microsoft Entra ID](https://learn.microsoft.com/en-us/entra/fundamentals/whatis) token, and receive from a namespace's queue. Azure Double pushes no event to a handler. A test reads what a custom topic accepted through the management API.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener, create a topic or a namespace, and connect a client. |
| [Seed test data](seed.md) | Create a custom topic, publish an event, and read it back. |

## Emulated scenarios

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Custom topics | A topic is created with its input schema.<br>It reads back with its endpoint and two keys. | [`test_arm_topic_create_event_grid_schema.cs`](../../../tests/acceptance/event-grid/Program.cs#L296)<br>[`test_arm_topic_create_cloudevents_schema.cs`](../../../tests/acceptance/event-grid/Program.cs#L299)<br>[`test_arm_topic_get.cs`](../../../tests/acceptance/event-grid/Program.cs#L302)<br>[`test_arm_topic_list_keys.cs`](../../../tests/acceptance/event-grid/Program.cs#L313) | [⚠️](differences.md#addresses) |
| Publishing with a key | One event or a batch is accepted in either schema.<br>A wrong key is refused, and nothing is stored. | [`test_publish_event_grid_one_key.cs`](../../../tests/acceptance/event-grid/Program.cs#L321)<br>[`test_publish_event_grid_batch_key.cs`](../../../tests/acceptance/event-grid/Program.cs#L327)<br>[`test_publish_cloudevents_key.cs`](../../../tests/acceptance/event-grid/Program.cs#L334)<br>[`test_publish_wrong_key.cs`](../../../tests/acceptance/event-grid/Program.cs#L367) | [⚠️](differences.md#push-delivery) |
| Publishing with a signature | A shared access signature publishes until it ends. | [`test_publish_event_grid_sas_token.cs`](../../../tests/acceptance/event-grid/Program.cs#L341)<br>[`test_publish_cloudevents_sas_token.cs`](../../../tests/acceptance/event-grid/Program.cs#L348) | |
| Publishing with a token | A Microsoft Entra token publishes in either schema. | [`test_publish_event_grid_entra_token.cs`](../../../tests/acceptance/event-grid/Program.cs#L355)<br>[`test_publish_cloudevents_entra_token.cs`](../../../tests/acceptance/event-grid/Program.cs#L361) | [⚠️](differences.md#permissions) |
| Schema mismatch | A topic refuses events in the other schema with `400`. | [`test_publish_schema_mismatch_event_grid_to_cloudevents_topic.cs`](../../../tests/acceptance/event-grid/Program.cs#L376)<br>[`test_publish_schema_mismatch_cloudevents_to_event_grid_topic.cs`](../../../tests/acceptance/event-grid/Program.cs#L383) | [⚠️](differences.md#refused-requests) |
| Namespaces | A namespace, its topic, and a queue subscription are created. | [`test_arm_namespace_create.cs`](../../../tests/acceptance/event-grid/Program.cs#L390)<br>[`test_arm_namespace_topic_create.cs`](../../../tests/acceptance/event-grid/Program.cs#L404)<br>[`test_arm_namespace_event_subscription_create.cs`](../../../tests/acceptance/event-grid/Program.cs#L416) | [⚠️](differences.md#settings) |
| Pull delivery | A subscription receives what its topic was sent, locked.<br>An acknowledged or rejected event is gone.<br>A released event comes back. | [`test_namespace_publish_one_and_receive.cs`](../../../tests/acceptance/event-grid/Program.cs#L450)<br>[`test_namespace_publish_batch_and_receive.cs`](../../../tests/acceptance/event-grid/Program.cs#L462)<br>[`test_namespace_acknowledge.cs`](../../../tests/acceptance/event-grid/Program.cs#L476)<br>[`test_namespace_release.cs`](../../../tests/acceptance/event-grid/Program.cs#L486)<br>[`test_namespace_reject.cs`](../../../tests/acceptance/event-grid/Program.cs#L499)<br>[`test_namespace_acknowledge_unknown_lock_token.cs`](../../../tests/acceptance/event-grid/Program.cs#L509) | [⚠️](differences.md#dropped-events) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of the Event Grid APIs does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
