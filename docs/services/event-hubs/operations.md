# Operations

[Azure Event Hubs](README.md) / Operations

Each section lists the requests of one Azure Event Hubs interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Resource Manager

Azure Resource Manager serves namespaces, event hubs, and consumer groups at `api-version=2026-01-01`, the version that `Azure.ResourceManager.EventHubs` 1.3.0 sends. It serves the resource group create at `2024-11-01`, as [Azure Resource Manager](../arm/README.md) describes.

Before those requests, the clients sign in through [Microsoft Entra ID](../entra/README.md): `GET /{tenant}/v2.0/.well-known/openid-configuration`, then `POST /{tenant}/oauth2/v2.0/token`. [Azure Resource Manager](../arm/README.md) serves `GET /subscriptions` and the resource group create, `PUT /subscriptions/{subscriptionId}/resourcegroups/{resourceGroupName}`.

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Namespace | `200` with `provisioningState` `Succeeded`.<br>The long-running operation ends with the first answer. | Read only.<br>A namespace stays until Azure Double stops. |
| Keys | Each namespace gets two keys of 32 random bytes.<br>`RootManageSharedAccessKey` is the only rule. | `listKeys` returns connection strings that name the namespace's host.<br>Another rule: `404`. |
| Event hub | Takes the [settings](#settings) below. | Delete: `200`, or `204` when missing.<br>Delete removes its consumer groups and events and ends its open links. |
| Consumer group | `$Default` always exists. | The list returns `$Default` and each created group.<br>A group stays until its event hub is deleted. |

Nothing exists at startup. Names ignore case: a write with another case updates the resource and keeps the name and ID of the first write. An event hub created again with the same name starts empty.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Namespace | `sku.name` | | `Basic` or `Standard` |
| Namespace | Event hubs | | Up to 10 |
| Event hub | `partitionCount` | 4 | 1 to 32, set at create.<br>An update without a count asks for 4. |
| Event hub | `retentionDescription.retentionTimeInHours` | 168 | 1 to 168, or 1 to 24 in Basic.<br>A request in Basic must name its retention. |
| Event hub | `messageRetentionInDays` | 7 | Whole days.<br>The hours win when a request has both. |
| Event hub | `retentionDescription.cleanupPolicy` | `Delete` | `Delete` |
| Event hub | Consumer groups besides `$Default` | | Up to 20, or none in Basic |

The limits are those of the Basic and Standard tiers in the [Event Hubs quotas](https://learn.microsoft.com/azure/event-hubs/event-hubs-quotas). Days are the hours divided by 24 and rounded up. A create or an update without a retention sets 7 days. Azure Double stores the retention and removes no event when it ends.

### Read-only fields

| Field | Value |
|---|---|
| `serviceBusEndpoint` | `https://<namespace>.event-hubs.azure-double.localhost:443/` |
| `partitionIds` | `0` up to the partition count |
| `provisioningState` | `Succeeded` |

A property that the specification marks as read-only is ignored in a request.

### Refused requests

| Request | Answer |
|---|---|
| A namespace SKU other than `Basic` or `Standard` | `501` naming the setting |
| A property with no behavior, such as `captureDescription` or `identity` | `501` naming the setting |
| A `cleanupPolicy` other than `Delete` | `501` naming the setting |
| `kafkaEnabled` or `zoneRedundant` set to `true`, or a `sku.capacity` | `501` naming the setting |
| A retention that isn't a whole number | `501` |
| `messageRetentionInDays` with a `retentionDescription` that has no hours | `501` |
| A changed partition count, or a retention outside the tier | `400` `MessagingGatewayBadRequest` |
| A consumer group in the Basic tier | `400` `MessagingGatewayBadRequest` |
| A partition count outside 1 to 32 | `400` |
| The eleventh event hub, or the consumer group after the twentieth | `409` `MessagingGatewayForbidden` |
| A body that isn't a JSON object, or `tags` with a value that isn't a string | `400` |

## AMQP messaging

The listener speaks [AMQP 1.0](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide) and takes the namespace from the first label of the host name. A client signs in with SASL `MSSBCBS` or `ANONYMOUS`, then puts a [shared access signature](https://learn.microsoft.com/azure/event-hubs/authenticate-shared-access-signature) made with a key of the namespace on `$cbs`.

| Operation | Sent to | What the client does with it |
|---|---|---|
| `put-token` | `$cbs` | Signs in for the resources under the signature's URI |
| `attach`, `transfer` | `{event hub}` or `{event hub}/Partitions/{id}` | Sends an event or a batch |
| `attach`, `flow` | `{event hub}/ConsumerGroups/{group}/Partitions/{id}` | Reads a partition from a position |
| `READ` of `com.microsoft:eventhub` | `$management` | Reads the event hub's name, creation time, and partition IDs |
| `READ` of `com.microsoft:partition` | `$management` | Reads a partition's sequence numbers, offset, and last enqueued time |

- Events with the same partition key go to one partition. Events with neither a key nor a partition go to the partitions in turn, as [mapping of events to partitions](https://learn.microsoft.com/azure/event-hubs/event-hubs-features#mapping-of-events-to-partitions) describes.
- A reader starts at an offset, `-1` for the start or `@latest` for new events, a sequence number, or an enqueued time. Reading removes no event.
- Each event carries its sequence number, offset, enqueued time, and partition key. Sequence numbers start at 0, and offsets are byte positions.
- A reader with an owner level takes the partition in its consumer group from readers with a lower, equal, or no level, as the [client's troubleshooting guide](https://github.com/Azure/azure-sdk-for-net/blob/11598634ace84b3bfdbed33231cf048dac70eb8b/sdk/eventhub/Azure.Messaging.EventHubs/TROUBLESHOOTING.md#frequent-errors-for-current-receiver--receiver_name--with-epoch-0-is-getting-disconnected) shows.
- A reader of a consumer group that doesn't exist gets the partition's events, and the group isn't created.
- A partition read reports whether it's empty. An empty partition reports -1 for its sequence numbers and offset.

The [crate notes](../../../crates/azure-double-event-hubs/README.md) describe the frames, filters, and annotations.

### Limits

| Limit | Value |
|---|---|
| Publication size | 1,048,576 bytes, or 262,144 bytes in Basic |
| Readers without an owner level on a partition in one consumer group | 5 |
| `$management` answers waiting for credit on one link | 1,000 |

A reader gets an event larger than the `max-message-size` it states.

### Refused requests

| Request | Answer | `Azure.Messaging.EventHubs` reports |
|---|---|---|
| A signature that expired or doesn't match a key | `$cbs` status `401` | `UnauthorizedAccessException` |
| A signature for a missing event hub | `$cbs` status `404` | |
| A link after its signature expires with no newer one | `amqp:unauthorized-access` | |
| A link to a missing or deleted event hub or partition | `amqp:not-found` | `ResourceNotFound` |
| A reader displaced by an equal or higher owner level | `amqp:link:stolen` | `ConsumerDisconnected` |
| A reader with a lower or no owner level while an owner reads | `amqp:link:stolen` | `ConsumerDisconnected` |
| A sixth reader without an owner level | `amqp:resource-limit-exceeded` | `QuotaExceeded` |
| A publication over the size limit | `amqp:link:message-size-exceeded` | `MessageSizeExceeded` |
| A batch without a data section | `amqp:decode-error` | |
| Another node, another filter, or idempotent publishing | `amqp:not-implemented` | |
| An event part that no reader would get, such as a custom annotation | `amqp:not-implemented` | |
| A `$management` operation other than `READ` | `501` | |

The Python client `azure-eventhub` reports a wrong key and a missing event hub as `AuthenticationError`, a refused event as `EventDataSendError`, and a connection that closes with an error as `ConnectError`.
