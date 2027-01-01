# Azure Event Hubs messaging

How the Event Hubs listener handles AMQP (Advanced Message Queuing Protocol) frames, filters, annotations, and `$management` requests. Users read [Azure Event Hubs](../../docs/services/event-hubs/README.md). This page is for changing the code.

## Connections and authentication on the wire

The listener speaks AMQP 1.0 through the shared [AMQP crate](../azure-double-amqp/src/lib.rs). `--event-hubs-origin` with an `amqps` origin serves it over TLS (Transport Layer Security) on the origin's port, and `--event-hubs-port` serves it without TLS.

A client signs in with SASL (Simple Authentication and Security Layer) `MSSBCBS`, or `ANONYMOUS` as the Python package `azure-eventhub` does. It then puts a [shared access signature](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature) made with a key of the namespace on the `$cbs` node, which answers status `200`.

A signature that expired or doesn't match a key gets `401`, and one for an event hub that doesn't exist gets `404`. A signature covers [the resources prefixed with its URI](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature), so one made for an event hub opens no link to another.

When a signature expires and the client puts no newer one, the listener ends its links with `amqp:unauthorized-access`. The listener takes the namespace from the first label of the host name. It reads the addresses, filters, and annotations that `Azure.Messaging.EventHubs` 5.12.2 builds.

## Sending on the wire

- A sender link to `{event hub}` or `{event hub}/Partitions/{id}` stores each event it transfers, one message or a batch in the format `0x80013700`.
- The link's attach states a `max-message-size` of 1,048,576 bytes, the [publication size](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas) of the Standard tier, or 262,144 bytes in a Basic namespace. `Azure.Messaging.EventHubs` refuses a larger publication itself.
- The listener ends the link of a client that sends a larger publication with `amqp:link:message-size-exceeded`. It measures the publication without its header and delivery annotations.
- A batch without a data section gets `amqp:decode-error`.
- Events with the same `x-opt-partition-key` go to one partition. Events with neither a partition key nor a partition go to the partitions of their event hub in turn, as [mapping of events to partitions](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#mapping-of-events-to-partitions) describes.
- A batch on a link to an event hub with an event whose partition key differs from the batch's own gets `amqp:not-implemented`. When a send has a partition key, `Azure.Messaging.EventHubs` [writes it on the batch and on each event](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/src/Amqp/AmqpMessageConverter.cs#L357-L391).
- An event or a batch with a message annotation other than its partition key, a footer, or a header field for durability, priority, or time to live gets `amqp:not-implemented`, because Azure Double wouldn't deliver that part.
- A sequence number, an offset, and an enqueued time are accepted and replaced. Delivery annotations and the header's delivery count and first acquirer are ignored, because they describe one delivery.
- The client [works out a time to live](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/core/Azure.Core.Amqp/src/Shared/AmqpAnnotatedMessageConverter.cs#L335-L346) for a received event that has both a creation time and an absolute expiry time, so sending that event on is refused.

## Receiving on the wire

- A receiver link to `{event hub}/ConsumerGroups/{group}/Partitions/{id}` reads the partition from the position its `apache.org:selector-filter:string` filter names: an offset (`-1` for the start, `@latest` for events sent after the link opened), a sequence number, or an enqueued time.
- Each event carries `x-opt-sequence-number`, `x-opt-offset`, `x-opt-enqueued-time`, and `x-opt-partition-key` when it was sent with one. It carries no `x-opt-sequence-number-epoch`.
- Reading removes no event, so every reader and every consumer group gets the same events. A receiver gets an event that is larger than the `max-message-size` in its attach, as Azure did in a run on 2026-12-27 with `azure-eventhub` 5.15.1.
- A receiver link with the property `com.microsoft:epoch`, which carries `ReadEventOptions.OwnerLevel`, takes the partition for itself in its consumer group. It [disconnects the receivers with a lower owner level or none](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#number-of-partitions), and a receiver with a lower level or none can't open the partition while it reads.
- A receiver with an equal owner level takes over too, as the [client's troubleshooting guide](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/TROUBLESHOOTING.md#frequent-errors-for-current-receiver--receiver_name--with-epoch-0-is-getting-disconnected) shows. The receiver that loses its place or can't open gets `amqp:link:stolen`.
- Without an owner level, [five receivers](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#number-of-partitions) can read a partition in one consumer group, and the sixth gets `amqp:resource-limit-exceeded`.
- A receiver of a consumer group that doesn't exist gets the partition's events, earlier and later ones, and the consumer group isn't created, as Azure did when measured on 2026-12-26 with `Azure.Messaging.EventHubs` 5.12.2.
- The `Identifier` of a link, and the timeout, entity type, and geo-replication request that the client puts on the links of [consumers](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/src/Amqp/AmqpConnectionScope.cs#L696-L714) and [producers](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/src/Amqp/AmqpConnectionScope.cs#L813-L817), are ignored.

Sequence numbers in each partition start at 0, and offsets are the byte positions of the events' bare messages. An empty partition reports -1 for its sequence numbers and offset, and 1970-01-01 as its last enqueued time.

## Properties requests on the wire

A request to `$management` with `operation` `READ` returns an event hub's `name`, `created_at`, and `partition_ids` for the type `com.microsoft:eventhub`. For the type `com.microsoft:partition` it returns a partition's sequence numbers, offset, last enqueued time, and `is_partition_empty`. Another operation gets status `501`.

Its `security_token` is checked like a signature on `$cbs`. The request carries everything in its application properties, so it needs no body, and the client may send it settled.

The answer gives its status as `status-code` and `status-description`, as [a logged answer of an IoT hub's Event Hubs-compatible endpoint](https://github.com/Azure/azure-event-hubs-node/issues/174#issuecomment-447021027) does, and not as the `statusCode` of Service Bus. It leaves out the `operation` property that the logged answer has. Up to 1,000 answers wait for credit on each link that receives them.

## Refusals on the wire

- A link to an event hub or partition that doesn't exist gets `amqp:not-found` with the description `The messaging entity '...' could not be found.` Deleting an event hub ends its open links with the same error.
- A link to another node, a filter other than the selector filter, or a sender that asks for idempotent publishing with `com.microsoft:idempotent-producer` gets `amqp:not-implemented`.

## Answers not checked against Azure

- A signature on `$cbs` for an event hub that doesn't exist gets status `404`, as the Service Bus listener answers for a missing queue.
- Idempotent publishing gets `amqp:not-implemented`, and the acceptance suite excludes the case `operation-outside-slice-refused`.
- A publication is measured without its header and delivery annotations when it is compared with the link's `max-message-size`.
- Azure may send `x-opt-sequence-number-epoch` on each event. No committed record shows whether it does or what value it carries.
- A partition key on a link to `{event hub}/Partitions/{id}` is stored with the event and doesn't change its partition, and a key has no length limit.
