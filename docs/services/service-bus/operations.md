# Operations

[Azure Service Bus](README.md) / Operations

Each section lists the requests of one Azure Service Bus interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of each interface.

## Resource Manager

Resource Manager serves namespaces, queues, topics, subscriptions, and rules at `api-version=2026-01-01`, the version that `Azure.ResourceManager.ServiceBus` 1.2.0 sends. The sign-in operations come from [Microsoft Entra ID](../entra/README.md), and the subscription list and the resource group create from [Azure Resource Manager](../arm/README.md).

| Operation a test also sends | Request | Served by |
|---|---|---|
| `token` | `POST /{tenant}/oauth2/v2.0/token` | [Microsoft Entra ID](../entra/README.md) |
| `openid-configuration` | `GET /{tenant}/v2.0/.well-known/openid-configuration` | [Microsoft Entra ID](../entra/README.md) |
| `Subscriptions_List` | `GET /subscriptions` at `2022-12-01` | [Azure Resource Manager](../arm/README.md) |
| `ResourceGroups_CreateOrUpdate` | `PUT .../resourcegroups/{name}` at `2024-11-01` | [Azure Resource Manager](../arm/README.md) |

| Resource | Create and update | Read, list, and delete |
|---|---|---|
| Namespace | `201`, already succeeded.<br>`Azure-AsyncOperation` answers the operation's name and status.<br>`Location` answers the namespace. | Lists by resource group.<br>Delete answers `202`, already succeeded, and deletes the queues and topics.<br>A later read gets `404` `NamespaceNotFound`. |
| Keys | Each namespace gets two keys of 32 random bytes in `RootManageSharedAccessKey`. | `Namespaces_ListKeys` returns the keys and connection strings. |
| Queue | Sets the [queue settings](#settings). | Missing queue: read gets `404`, delete gets `204`. |
| Topic | Sets the [topic settings](#settings).<br>A topic and a queue of one namespace can't share a name. | Missing topic: read gets `404` `EntityNotFound`, delete gets `204`. |
| Subscription | Gets the rule `$Default`, which selects every message.<br>An update replaces every setting. | A read answers the name as the request spelled it.<br>A list is ordered by name without regard to case.<br>Missing: `404` `SubscriptionNotFound`. |
| Rule | Replaces `$Default`.<br>Writing `$Default` answers `200` and leaves no rule of that name. | A read adds an empty `parameters` to a SQL filter.<br>Missing: `404` `SubscriptionNotFound`. |

Nothing exists at startup. A name in a path is read with its escapes decoded, as the client sends `$Default` as `%24Default`. Rules made through Resource Manager and through a client's rule manager show in both.

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Queue | `lockDuration` | `PT1M` | Up to `PT5M` |
| Queue | `maxDeliveryCount` | 10 | 1 or more |
| Queue | `deadLetteringOnMessageExpiration` | `false` | Fixed after create |
| Queue | `requiresDuplicateDetection` | `false` | Fixed after create<br>Not in a `Basic` namespace |
| Queue | `duplicateDetectionHistoryTimeWindow` | `PT10M` | 20 seconds to 7 days<br>Fixed after create |
| Topic | `maxSizeInMegabytes` | 1024 | 1024, 2048, 3072, 4096, or 5120 |
| Topic | `requiresDuplicateDetection` | `false` | Can't be turned on after create |
| Topic | `duplicateDetectionHistoryTimeWindow` | `PT10M` | 20 seconds to 7 days |
| Topic | `defaultMessageTimeToLive` | No limit | Any duration |
| Topic | `enableBatchedOperations`, `supportOrdering` | `true` | Any |
| Subscription | `lockDuration` | `PT1M` | Up to `PT5M` |
| Subscription | `maxDeliveryCount` | 10 | 1 or more |
| Subscription | `deadLetteringOnMessageExpiration` | `false` | Any |
| Subscription | `deadLetteringOnFilterEvaluationExceptions` | `true` | Any |
| Subscription | `defaultMessageTimeToLive` | No limit | Any duration, which shortens a message's |
| Rule | Filter | SQL `1=1` | SQL or correlation<br>With both and no `filterType`, SQL |
| Rule | SQL filter | None | Up to 1,024 characters, at `compatibilityLevel` 20 |
| Rule | SQL action | None | Up to 1,024 characters and 32 statements |
| Any | `autoDeleteOnIdle` | No limit | No limit |
| Any | Other settings | Azure's default | Azure's default only |

A topic also answers `maxMessageSizeInKilobytes` 256, no idle limit (`P10675199DT2H48M5.4775807S`), `accessedAt` `0001-01-01T00:00:00`, a `subscriptionCount`, and five zero counts. A request can always send a default value, `null`, or a read-only field as an earlier answer gave it.

### Read-only fields

| Field | Value |
|---|---|
| `createdAt`, `updatedAt` | The [service time](../../management.md#service-time) of the create and of the latest write, in UTC to the second |
| `metricId` | `<subscription ID>:<namespace name>` |
| `serviceBusEndpoint` | `https://<namespace>.service-bus.azure-double.localhost:443/` |

The fields come from [`SBNamespaceProperties`](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/servicebus/resource-manager/Microsoft.ServiceBus/ServiceBus/stable/2026-01-01/servicebus.json#L6348-L6390) in the pinned specification. A topic's counts and every `accessedAt` stay at their defaults.

### Refused requests

Each `501` names the setting that Azure Double doesn't implement. Each `400` carries Azure's error text.

| Request | Answer |
|---|---|
| A namespace SKU other than `Basic` or `Standard`<br>A tier that differs from the SKU<br>An identity or a capacity | `501` |
| A setting outside the [Settings](#settings) table with a value other than Azure's default<br>Examples: `requiresSession`, `forwardTo`, `disableLocalAuth`<br>A queue's `defaultMessageTimeToLive` | `501` |
| A queue name with characters other than letters, digits, `.`, `-`, and `_` | `501` |
| A new value for a queue setting that is fixed after create | `501` |
| A change to a subscription's settings while it's in use<br>In use: a receiver is open or a message is locked | `501`, see [Differences from Azure](differences.md#subscription-update) |
| A subscription with `requiresSession` or forwarding<br>A subscription with an `autoDeleteOnIdle` other than no limit | `501` |
| A SQL filter or action with parameters, or a `compatibilityLevel` other than 20 | `501` |
| A `lockDuration` over 5 minutes, or a `maxDeliveryCount` of 0<br>A topic size outside the table | `400` |
| `requiresDuplicateDetection` in a `Basic` namespace, or any topic in one | `400` |
| Turning on duplicate detection of an existing topic | `400` |
| An `autoDeleteOnIdle` under 5 minutes | `400` |
| A topic with `maxMessageSizeInKilobytes`, or with the status `ReceiveDisabled` | `400` |
| `isClientAffine`, or a change to `requiresSession`, on a subscription | `400` |
| An empty correlation filter<br>A SQL filter or action that doesn't parse or is too long | `400` |
| A queue and a topic with the same name | `400` `MessagingGatewayBadRequest` |
| A name that breaks the [naming rules](https://learn.microsoft.com/azure/azure-resource-manager/management/resource-name-rules#microsoftservicebus) | `400` |
| A subscription or rule name over 50 characters | `400` |
| A subscription in a topic that doesn't exist | `404` |
| Another location for an existing namespace | `409` |

`requiresPreprocessing` of a subscription has no effect. The Azure CLI sends it by default.

## AMQP

The listener speaks AMQP 1.0, as the [AMQP protocol guide](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-protocol-guide) describes it. A client signs in by putting a shared access signature, made with a key of the namespace, on the `$cbs` node. The listener takes the namespace from the first label of the host name, such as `orders` in `orders.service-bus.azure-double.localhost`.

A signature covers the resource that its `sr` field names: the namespace, one queue or topic with its nodes and subscriptions, or one node such as `<queue>/$management`. A signature that expired, or that no key of the namespace made, gets status `401`.

| Address | Entity |
|---|---|
| `<queue>` | A queue |
| `<queue>/$DeadLetterQueue` | A queue's dead-letter queue |
| `<topic>` | A topic, for senders only |
| `<topic>/Subscriptions/<subscription>` | A subscription, for receivers only |
| `<topic>/Subscriptions/<subscription>/$DeadLetterQueue` | A subscription's dead-letter queue |
| `<entity>/$management` | The management node of any entity above |

| Operation | Sent to | What the client does with it |
|---|---|---|
| `put-token` | `$cbs` | Signs in with a shared access signature |
| `attach`, `transfer` | Queue or topic | Sends a message, or a batch |
| `attach`, `flow`, `transfer` | Queue, subscription, or dead-letter queue | Receives in peek-lock or receive-and-delete mode |
| `disposition` | The receiver's link | Completes, abandons, defers, or dead-letters a message |
| `com.microsoft:renew-lock` | `$management` | Renews a message lock |
| `com.microsoft:peek-message` | `$management` | Peeks without locking |
| `com.microsoft:schedule-message` | Queue or topic `$management` | Schedules a message |
| `com.microsoft:cancel-scheduled-message` | Queue or topic `$management` | Cancels a scheduled message |
| `com.microsoft:receive-by-sequence-number` | `$management` | Receives deferred messages |
| `com.microsoft:update-disposition` | `$management` | Settles a deferred message, or one by its lock token |
| `com.microsoft:add-rule` | Subscription `$management` | Adds a rule, and keeps `$Default` |
| `com.microsoft:remove-rule` | Subscription `$management` | Removes a rule |
| `com.microsoft:enumerate-rules` | Subscription `$management` | Lists the rules |

The [request-response operations](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-amqp-request-response) describe each `$management` request. Each link states a `max-message-size` of 262,144 bytes, the 256 KB limit of the Standard tier in the [Service Bus quotas](https://learn.microsoft.com/azure/service-bus-messaging/service-bus-quotas), and the .NET client takes its send limit from it.

### Refused AMQP requests

The .NET client reports each answer as the `ServiceBusFailureReason` or the exception in the last column.

| Request | Answer | .NET client |
|---|---|---|
| A link to a queue, topic, or subscription that doesn't exist | `amqp:not-found` | `MessagingEntityNotFound` |
| A signature for a queue or topic that doesn't exist | Status `404` | `MessagingEntityNotFound` |
| A link to a node that no signature on the connection covers | `amqp:unauthorized-access` | `UnauthorizedAccessException` |
| A message over 256 KB | Refused by the client | `MessageSizeExceeded` |
| A settlement, or a lock renewal, whose lock is gone | `com.microsoft:message-lock-lost`, or status `410` | `MessageLockLost` |
| A receive or cancel of a sequence number that names no message it can take | Status `500` `com.microsoft:message-not-found` | `MessageNotFound` |
| A cancel that names a number of an earlier cancel that got `MessageNotFound` | Status `400` `amqp:not-allowed` | `InvalidOperationException` |
| A receiver with a session filter | `amqp:not-allowed` | `InvalidOperationException` |
| Dead-lettering a message of a dead-letter queue | `amqp:not-allowed` | `InvalidOperationException` |
| Adding a rule whose name exists, in any letter case | Status `409` `com.microsoft:entity-already-exists` | `MessagingEntityAlreadyExists` |
| Removing a rule that doesn't exist | Status `404` `amqp:not-found` | `MessagingEntityNotFound` |
| Adding a rule whose filter or action Resource Manager refuses | Status `500`, without the reason | `ServiceTimeout` or a retry |
| Scheduling or canceling on a subscription | Status `500` | `ServiceTimeout` or a retry |
| A send to a dead-letter queue | `amqp:not-implemented` | See [Differences from Azure](differences.md#send-to-a-dead-letter-queue) |
| A `$management` operation that Azure Double doesn't serve | Status `501` naming the operation | `ServiceBusException` |
| A transaction | The connection closes with `amqp:decode-error` | `ServiceBusException` |

Deleting a queue, topic, or subscription ends the links to it with `amqp:not-found`. Create a rule through Resource Manager to read why a filter or action is refused.
