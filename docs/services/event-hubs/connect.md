# Connect a client

[Azure Event Hubs](README.md) / Connect a client

Start Azure Double with the Event Hubs listener, then connect each released client.

## Shared setup

Start the listener over TLS (Transport Layer Security) on port 5671. The listener is off until `--event-hubs-origin` or `--event-hubs-port` selects it. Azure Double serves Event Hubs itself and starts neither the Azure Event Hubs emulator container nor Azurite. The wildcard gives each namespace its own host name:

```sh
azure-double start --event-hubs-origin 'amqps://*.event-hubs.azure-double.localhost:5671'
```

A connection string names no port, so the client connects to 5671. `--event-hubs-port` serves the listener without TLS instead. Resource Manager listens on `https://localhost:7401/` and the sign-in authority on `https://localhost:7402/`.

- Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process. `azure-double certificate export` prints it.
- Resolve each `<namespace>.event-hubs.azure-double.localhost` to the machine that runs Azure Double.
- Create the tenant a test signs in to with `POST /api/management/tenants`, as [Tenants](../../management.md#tenants) describes and [Seed test data](seed.md) shows.
- Keep the client's default transport, AMQP over TCP. The listener serves no WebSockets.

## Connect a released client

### .NET

**Sample:** [`test_send_batch_read_partition_from_start`](../../../tests/acceptance/event-hubs/Program.cs#L316) sends a batch of three events to a partition and reads them back with `Azure.Messaging.EventHubs` 5.12.2. [`cargo xtask acceptance-suite event-hubs`](../../xtask.md#cargo-xtask-acceptance-suite) runs it on Linux with Podman.

**Configure the client.** Each client reaches Azure Double through a documented setting:

- `Azure.Identity` 1.21.0: set [`TokenCredentialOptions.AuthorityHost`](https://learn.microsoft.com/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to `https://localhost:7402/`. Give `ClientSecretCredential` the tenant, client ID, and secret of an application in that tenant.
- `Azure.ResourceManager` 1.14.0: pass [`ArmClient`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armclient) an [`ArmEnvironment`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armenvironment) with the endpoint `https://localhost:7401/` and the audience `https://management.azure.com/`. Set the resource group api-version to `2024-11-01`, the version [Azure Resource Manager](../arm/README.md) serves.
- `Azure.ResourceManager.EventHubs` 1.3.0 adds the Event Hubs resources to the same `ArmClient` and needs no setting of its own.
- `Azure.Messaging.EventHubs` 5.12.2: pass the connection string from `GetKeysAsync` to `EventHubProducerClient` and `EventHubConsumerClient`. Keep the default [`EventHubsTransportType`](https://learn.microsoft.com/dotnet/api/azure.messaging.eventhubs.eventhubstransporttype), `AmqpTcp`.

The sample also sets [`EventHubConnectionOptions.CustomEndpointAddress`](https://learn.microsoft.com/dotnet/api/azure.messaging.eventhubs.eventhubconnectionoptions.customendpointaddress) to the namespace's host on port 5671, such as `amqps://orders.event-hubs.azure-double.localhost:5671`.

The credential can't validate the local authority, as [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` only in a test build, and production code must not keep that setting.

**What the sample does:**

1. Creates an event hub with 4 partitions and reads its namespace connection string from the `RootManageSharedAccessKey` rule. A new event hub keeps events from other tests out of the result.
2. Creates an `EventHubProducerClient` from the connection string and takes the first partition ID from `GetPartitionIdsAsync`.
3. Calls `CreateBatchAsync` with that `PartitionId`, adds the events `event-0`, `event-1`, and `event-2` with an application property `index`, and calls `SendAsync`.
4. Creates an `EventHubConsumerClient` for the `$Default` consumer group and calls `ReadEventsFromPartitionAsync` from `EventPosition.Earliest`.
5. Reads the three events in order, with their `index` properties and rising sequence numbers. Each event has an offset and an enqueued time.

### Python

**Sample:** [`test_send_and_read`](../../../tests/acceptance/event-hubs/python/run.py#L62) sends two batches to a partition and reads the three events back with `azure-eventhub` 5.15.1. [`cargo xtask acceptance-suite event-hubs/python`](../../xtask.md#cargo-xtask-acceptance-suite) runs it on Linux with Podman.

**Configure the client.** The client ignores a port in a connection string when it connects over TLS ([`Connection`](https://github.com/Azure/azure-sdk-for-python/blob/azure-eventhub_5.15.1/sdk/eventhub/azure-eventhub/azure/eventhub/_pyamqp/_connection.py#L122-L125)), so the listener must use port 5671. Save the [installation root](../../manage-installation-root.md) with `azure-double certificate export --out azure-double-root.pem`.

Pass that file as the `connection_verify` option of `EventHubProducerClient.from_connection_string` and `EventHubConsumerClient.from_connection_string`, with `transport_type=TransportType.Amqp`. The client signs in with SASL `ANONYMOUS`, which the listener accepts.

**What the sample does:**

1. Creates an event hub named `events` with 1 partition and a retention of 1 day through Resource Manager, and reads the namespace connection string.
2. Creates an `EventHubProducerClient` and calls `send_batch` with the events `first` and `second` for partition `0`, then with `third`.
3. Creates an `EventHubConsumerClient` for the `$Default` consumer group and calls `receive` on partition `0` with the starting position `-1`, the start of the partition.
4. Receives `first`, `second`, and `third` with the sequence numbers 0, 1, and 2.
