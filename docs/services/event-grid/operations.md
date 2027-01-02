# Operations

[Azure Event Grid](README.md) / Operations

Each section lists the requests of one interface, what each one answers, and the requests it refuses. [Coverage](coverage.md) lists every operation of the Event Grid APIs.

## Management API

| Request | What it does |
|---|---|
| `GET /api/management/event-grid/subscriptions/{subscription}/groups/{group}/topics/{topic}/events`<br>`azure-double event-grid event list` | Lists the events that a custom topic accepted, oldest first.<br>Each entry has `id`, `type`, `acceptedAt`, and the whole `event`. |

The [management reference](../../management-reference.md#azure-double-event-grid-event-list) lists the fields. A topic that doesn't exist gets `404`. The list doesn't hold a namespace's events, which a test receives from a subscription.

## Resource Manager

Requests use `api-version=2025-02-15` and start with `/subscriptions/{subscription}/resourceGroups/{group}/providers/Microsoft.EventGrid`. The resource group must exist.

| Request | What it does |
|---|---|
| `PUT …/topics/{topic}` | Creates or updates a custom topic, and answers `201`.<br>An update keeps the topic's keys and events. |
| `GET …/topics/{topic}` | Returns the topic with its `endpoint`. |
| `POST …/topics/{topic}/listKeys` | Returns `key1` and `key2`. |
| `PUT …/namespaces/{namespace}` | Creates a namespace with `201`, or updates it with `200`.<br>`topicsConfiguration.hostname` holds its address. |
| `PUT …/namespaces/{namespace}/topics/{topic}` | Creates or updates a namespace topic. |
| `PUT …/topics/{topic}/eventSubscriptions/{subscription}` | Creates or updates a queue subscription of a namespace topic.<br>It receives the events published after it exists. |

### Settings

| Entity | Setting | Default | Accepted |
|---|---|---|---|
| Any resource | Name | | 3 to 50 letters, digits, and hyphens |
| Custom topic | `location` | | Required. An update can't change it. |
| Custom topic | `inputSchema` | `EventGridSchema` | `EventGridSchema` or `CloudEventSchemaV1_0`.<br>An update can't change it. |
| Custom topic | `publicNetworkAccess`, `disableLocalAuth`,<br>`minimumTlsVersionAllowed` | `Enabled`, `false`, `1.2` | The default only |
| Namespace | `location` | | Required. An update can't change it. |
| Namespace | `sku` | `Standard`, capacity 1 | The default only |
| Topic or namespace | `tags` | None | An object of strings |
| Namespace topic | `eventRetentionInDays` | 1 | 1 to 7 |
| Namespace topic | `publisherType`, `inputSchema` | `Custom`, `CloudEventSchemaV1_0` | The default only |
| Event subscription | `deliveryMode` | | `Queue` only |
| Event subscription | `receiveLockDurationInSeconds` | 60 | 60 to 300 |
| Event subscription | `maxDeliveryCount` | 10 | 1 to 10 |
| Event subscription | `eventTimeToLive` | The topic's retention | Whole minutes from `PT1M` to `P7D`,<br>up to the topic's retention |

The queue settings and the retention come from [delivery and retry](https://learn.microsoft.com/en-us/azure/event-grid/namespace-delivery-retry). A setting that the table doesn't list gets `501` with its name.

## Custom topics

| Request | What it does |
|---|---|
| `POST /api/events?topic={topic ID}&api-version=2018-01-01` | Accepts one event or a batch in the topic's input schema.<br>Answers `200` with no body. |

A topic with `EventGridSchema` takes a JSON array as `application/json`. A topic with `CloudEventSchemaV1_0` takes one event as `application/cloudevents+json`, or an array as `application/cloudevents-batch+json`. A batch holds up to 5,000 events and 1 MB, counted as 1,048,576 bytes. One bad event refuses the whole batch.

| Schema | Required members |
|---|---|
| `EventGridSchema` | `id`, `subject`, `eventType`, and `eventTime`, each a string, and `data` |
| `CloudEventSchemaV1_0` | `id`, `source`, `type`, and `specversion`, which is `1.0`.<br>Each is a string that isn't empty. |

The topic adds what an Event Grid event leaves out, as the [event schema](https://learn.microsoft.com/en-us/azure/event-grid/event-schema) says: its own ID as `topic`, an empty `dataVersion`, and `1` as `metadataVersion`. An event with another `topic` or `metadataVersion` gets `400`.

## Namespaces

Each path starts with the namespace's path, `/namespaces/{subscription}/{group}/{namespace}`, and uses `api-version=2024-06-01`.

| Request | What it does |
|---|---|
| `POST …/topics/{topic}:publish` | Copies one CloudEvent, or a batch, to the queue of each subscription.<br>Answers `200` with `{}`. |
| `POST …/eventsubscriptions/{subscription}:receive` | Locks and returns up to `maxEvents` events, 1 to 100, by default 1.<br>Each has a `lockToken` and a `deliveryCount`. |
| `POST …/eventsubscriptions/{subscription}:acknowledge` | Removes the events whose lock tokens the body lists. |
| `POST …/eventsubscriptions/{subscription}:release` | Returns the events to the queue, after `releaseDelayInSeconds`:<br>0, 10, 60, 600, or 3,600. |
| `POST …/eventsubscriptions/{subscription}:reject` | Removes the events. Nothing dead-letters them. |

A batch holds up to 1,000 events and 1 MB. The last three requests answer `200` with `succeededLockTokens` and `failedLockTokens`. A lock token that's unknown, or whose lock ended, is a failed one with the code `BadToken`.

An event comes back when its lock ends, until it was delivered `maxDeliveryCount` times. Locks, release delays, and lifetimes follow the [service time](../../management.md#service-time), so a test can move it instead of waiting.

## Authentication

| Scheme | Accepted | Refused |
|---|---|---|
| Key | Either of a custom topic's keys, in `aeg-sas-key` | `401` for another key, or on a namespace |
| Shared access signature | A signature in `aeg-sas-token` that either key made for that topic | `401` for another topic, a changed signature, or one that ended |
| Microsoft Entra token | A token from the local authority for `https://eventgrid.azure.net`<br>or the listener's origin | `401` for a token that doesn't verify |
| None | | `401` |

Resource Manager accepts a Microsoft Entra token, as [Azure Resource Manager](../arm/operations.md) describes.

## Refused requests

| Request | Answer |
|---|---|
| A publish with a missing or wrong member, the wrong schema,<br>or the wrong content type | `400 BadRequest` |
| Too many events, or a body that's too large | `413 PayloadTooLarge` |
| A custom topic, namespace, topic, or subscription that doesn't exist | `404 NotFound` from Event Grid<br>`404 ResourceNotFound` from Resource Manager |
| An `api-version` that isn't served | `400 BadRequest` from Event Grid<br>`400 UnsupportedApiVersion` from Resource Manager |
| A Resource Manager body with a bad name, location, tag, or queue setting | `400 InvalidRequestContent` |
| A setting or an operation that isn't served, or binary-mode CloudEvents | `501 NotImplemented` |

## Microsoft Entra sign-in

The instance's [Microsoft Entra ID](../entra/README.md) authority serves these requests, outside the Event Grid listener.

| Operation | Request | What the client does with it |
|---|---|---|
| [`token`](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-client-creds-grant-flow) | `POST /{tenant}/oauth2/v2.0/token` | Gets a token for Event Grid or Resource Manager |
| [`instance discovery`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientsecretcredentialoptions.disableinstancediscovery) | `GET /common/discovery/instance` | Validates the authority |
