# Event Grid

How the Event Grid service handles requests, and its answers that no run has compared with Azure. Users read [Azure Event Grid](../../docs/services/event-grid/README.md); this page is for changing the code.

## How the service reads requests

- The crate declares its own opt-in listener, `eventGrid`, and serves `Microsoft.EventGrid` on the Resource Manager listener. `arm.rs` holds every resource, and both listeners read it.
- One listener serves every topic. A custom topic's endpoint carries the topic's resource ID in its query, which the released clients keep and sign. A namespace's host name ends in a path, because its clients add the topic's path to it.
- `topic.rs` checks a publish in this order: the `api-version`, the topic, the credential, and then the events. It stores a batch only when every event is good.
- `signature.rs` reads only the text that the signature covers, so a field added after a signature never counts.
- On the Event Grid listener, an unknown query parameter is ignored. The last of two parameters with one name counts, and one without `=` counts as absent. Resource Manager needs `api-version` exactly once.
- A slash that's encoded in a path stays encoded, so one name never reaches another resource.
- `namespace.rs` checks the `api-version` and the token before it looks for the resource, so a caller without a token can't learn which resources exist.
- `input.rs` refuses every property that the service doesn't honor, by name, so that a test never passes because the service ignored something.
- A custom topic keeps its events for the management API until the process stops, so its memory grows with each publish. An expired event stays in a queue until a receive reaches it. A namespace topic copies each event to the queue of each subscription, and keeps none itself.
- Locks, release delays, lifetimes, and signatures end on the service clock. Keys come from the operating system's random source.

## Answers not checked against Azure

No scenario has run against Azure Event Grid. [#1423](https://github.com/Azure/double/issues/1423) tracks checking these answers, and each is a candidate for a case in [pack.json](../../tests/acceptance/event-grid/pack.json).

- **Refused publishes to a custom topic.** [Post events to custom topics](https://learn.microsoft.com/en-us/azure/event-grid/post-to-custom-topic) gives the statuses `401`, `400`, and `413`, not their codes and messages. The service answers `Unauthorized`, `BadRequest`, and `PayloadTooLarge`.
- **Refusals of a namespace.** A token that doesn't verify gets `401 Unauthorized`. A bad event, `maxEvents`, `maxWaitTime`, or `releaseDelayInSeconds` gets `400 BadRequest`. Too many events get `413 PayloadTooLarge`.
- **Unusable lock token.** The code `BadToken` is the one in the [specification's example](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/eventgrid/data-plane/EventGridNamespace/stable/2024-06-01/EventGrid.json), which has an empty message. The service adds a message.
- **Resource Manager refusals.** An invalid name, location, tag, or queue setting gets `400 InvalidRequestContent`. A missing parent gets `404 ResourceNotFound`.
- **Retention.** The specification lets a namespace topic keep events for 1 day, and [Microsoft's retry page](https://learn.microsoft.com/en-us/azure/event-grid/namespace-delivery-retry) for 7. The service accepts 1 to 7.
- **Event members.** The service follows the [event schema](https://learn.microsoft.com/en-us/azure/event-grid/event-schema), which makes `dataVersion` optional. The [`2018-01-01` specification](https://github.com/Azure/azure-rest-api-specs/blob/699b1cecd72ba8c3fb61586603b1225b0abfcb20/specification/eventgrid/data-plane/EventGrid/stable/2018-01-01/EventGrid.json) requires it. The service accepts an empty string in a member of an Event Grid event, any JSON value as `data`, and any string as `eventTime`.
- **Missing custom topic.** A publish to a topic that doesn't exist gets `404 NotFound`, whatever its credential. In Azure the topic's host wouldn't exist.
- **Megabytes.** Microsoft's limit is 1 MB. The service counts it as 1,048,576 bytes.
- **Unsupported `api-version`.** Resource Manager answers `400 UnsupportedApiVersion`, and Event Grid answers `400 BadRequest`.
- **Settings and forms the service doesn't serve.** Each gets `501 NotImplemented`, which Azure doesn't answer.
