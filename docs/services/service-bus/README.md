# Azure Service Bus

Test applications that send and receive [Azure Service Bus](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-messaging-overview) messages locally. Create a namespace and a queue or topic through [Azure Resource Manager](https://learn.microsoft.com/azure/azure-resource-manager/management/overview), then use a released client to send to a queue or topic and receive from a queue or subscription.

## How-to guides

| Guide | Task |
|---|---|
| [Connect a client](connect.md) | Start the listener and connect the released .NET and Python clients. |
| [Seed test data](seed.md) | Create a namespace and a queue, and read back their settings. |

## Emulated scenarios

Each scenario links to the released-client tests that run it, each named with its file extension, `.cs` or `.py`. A ⚠️ links to a difference from Azure.

| Scenario | What your test sees | Tests | |
|---|---|---|---|
| Connections | A client connects with a namespace connection string.<br>A wrong key, or a queue that doesn't exist, is refused. | [`test_wrong_key_refused.cs`](../../../tests/acceptance/service-bus/Program.cs#L586)<br>[`test_send_missing_queue.cs`](../../../tests/acceptance/service-bus/Program.cs#L570)<br>[`test_wrong_key.py`](../../../tests/acceptance/service-bus/python/run.py#L75)<br>[`test_missing_queue.py`](../../../tests/acceptance/service-bus/python/run.py#L80) | [⚠️](differences.md#recreated-namespace) |
| Sending | Each message gets the next sequence number.<br>A batch is stored whole or not at all.<br>A message over 256 KB is refused. | [`test_send_batch.cs`](../../../tests/acceptance/service-bus/Program.cs#L1079)<br>[`test_message_too_large.cs`](../../../tests/acceptance/service-bus/Program.cs#L1096) | [⚠️](differences.md#send-to-a-dead-letter-queue) |
| Receiving and settling | Peek-lock holds each message from other receivers for the lock duration.<br>Complete, abandon, defer, and dead-letter work while the lock is held.<br>Receive-and-delete removes each message it receives. | [`test_send_receive_peek_lock.cs`](../../../tests/acceptance/service-bus/Program.cs#L386)<br>[`test_complete_message.cs`](../../../tests/acceptance/service-bus/Program.cs#L407)<br>[`test_lock_exclusive.cs`](../../../tests/acceptance/service-bus/Program.cs#L424)<br>[`test_lock_expiry.cs`](../../../tests/acceptance/service-bus/Program.cs#L439)<br>[`test_receive_and_delete.cs`](../../../tests/acceptance/service-bus/Program.cs#L1063)<br>[`test_send_and_settle.py`](../../../tests/acceptance/service-bus/python/run.py#L29) |  |
| Redelivery and dead-lettering | An abandon or an expired lock counts a delivery.<br>At the maximum delivery count the message moves to the dead-letter queue.<br>A client can dead-letter a message with a reason. | [`test_abandon_redelivers.cs`](../../../tests/acceptance/service-bus/Program.cs#L696)<br>[`test_max_delivery_count_dead_letters.cs`](../../../tests/acceptance/service-bus/Program.cs#L749)<br>[`test_dead_letter_explicit.cs`](../../../tests/acceptance/service-bus/Program.cs#L842)<br>[`test_send_and_settle.py`](../../../tests/acceptance/service-bus/python/run.py#L29) | [⚠️](differences.md#lowered-delivery-count) |
| Time to live | An expired message isn't received.<br>It's dropped, or dead-lettered when the queue asks for that.<br>A locked message expires only after its lock ends. | [`test_expiry_without_dead_lettering.cs`](../../../tests/acceptance/service-bus/Program.cs#L941)<br>[`test_expiry_with_dead_lettering.cs`](../../../tests/acceptance/service-bus/Program.cs#L958)<br>[`test_expiry_while_locked.cs`](../../../tests/acceptance/service-bus/Program.cs#L980) |  |
| Duplicate detection | A repeated message ID within the window is dropped, whatever its letter case.<br>The send still succeeds. | [`test_duplicate_detection.cs`](../../../tests/acceptance/service-bus/Program.cs#L1000)<br>[`test_duplicate_detection_ignores_case.cs`](../../../tests/acceptance/service-bus/Program.cs#L1023) |  |
| Scheduling | A scheduled message isn't received before its time.<br>A cancel stops it, and a cancel of an unknown number fails. | [`test_schedule_due.cs`](../../../tests/acceptance/service-bus/Program.cs#L1150)<br>[`test_schedule_order.cs`](../../../tests/acceptance/service-bus/Program.cs#L1190)<br>[`test_cancel_scheduled.cs`](../../../tests/acceptance/service-bus/Program.cs#L1273)<br>[`test_missing_scheduled.py`](../../../tests/acceptance/service-bus/python/run.py#L106) | [⚠️](differences.md#canceled-message) |
| Peeking and deferral | A peek reads messages without locking them.<br>A deferred message is received only by its sequence number. | [`test_peek.cs`](../../../tests/acceptance/service-bus/Program.cs#L1035)<br>[`test_defer.cs`](../../../tests/acceptance/service-bus/Program.cs#L1475)<br>[`test_receive_deferred_several.cs`](../../../tests/acceptance/service-bus/Program.cs#L1529)<br>[`test_missing_deferred.py`](../../../tests/acceptance/service-bus/python/run.py#L99) | [⚠️](differences.md#peek-size) |
| Topics and rules | Each subscription gets a copy of each message its rules select.<br>SQL and correlation filters and SQL actions work.<br>The client's rule manager adds, removes, and lists rules. | [`test_fan_out.cs`](../../../tests/acceptance/service-bus/Program.cs#L2134)<br>[`test_correlation_filter.cs`](../../../tests/acceptance/service-bus/Program.cs#L2376)<br>[`test_sql_logic.cs`](../../../tests/acceptance/service-bus/Program.cs#L2576)<br>[`test_rule_actions.cs`](../../../tests/acceptance/service-bus/Program.cs#L2663)<br>[`test_rule_manager.cs`](../../../tests/acceptance/service-bus/Program.cs#L2775)<br>[`test_topic.py`](../../../tests/acceptance/service-bus/python/run.py#L54) | [⚠️](differences.md#sql-actions) |
| Changing entities | Changing a queue's lock settings ends its locks and receivers.<br>Deleting a queue, topic, or subscription ends its links. | [`test_queue_update_ends_locks.cs`](../../../tests/acceptance/service-bus/Program.cs#L820)<br>[`test_queue_recreate.cs`](../../../tests/acceptance/service-bus/Program.cs#L468)<br>[`test_entity_recreate_old_links.cs`](../../../tests/acceptance/service-bus/Program.cs#L503)<br>[`test_namespace_recreate.cs`](../../../tests/acceptance/service-bus/Program.cs#L1980) | [⚠️](differences.md#recreated-entities) |

## Reference

| Page | Answers |
|---|---|
| [Operations](operations.md) | What can my test call, and what exactly does each request do? |
| [Coverage](coverage.md) | Which operations of each interface does Azure Double implement? |
| [Differences from Azure](differences.md) | Where can a test that passes locally fail in Azure? |
| [Tested clients](clients.md) | Which clients are tested, and how do I check again? |
