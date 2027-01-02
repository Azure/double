# Connect a client

[Azure Service Bus](README.md) / Connect a client

Start Azure Double with the Azure Service Bus listener, then connect the released .NET and Python clients.

## Shared setup

Start Azure Double with `azure-double start --service-bus-origin 'amqps://*.service-bus.azure-double.localhost:5671'`. The wildcard gives each namespace its own host name, as Azure does, and the listener's certificate covers every one. Use port 5671, because a connection string names no port and the client then connects to that one.

Resolve each `<namespace>.service-bus.azure-double.localhost` to `127.0.0.1`, and trust the [installation root](../../cli.md#manage-the-installation-root) in the client process. `--service-bus-port` serves the listener without TLS on a port of `localhost` instead.

| Endpoint | Address |
|---|---|
| Service Bus listener | `amqps://<namespace>.service-bus.azure-double.localhost:5671` |
| Resource Manager | `https://localhost:7401/` |
| Sign-in authority | `https://localhost:7402/` |
| Management API | `http://127.0.0.1:7400/` |

Create the tenant that a test signs in to with `POST /api/management/tenants`, as [Tenants](../../management.md#tenants) describes. Then create the namespace and its queues or topics through Resource Manager, as [Seed test data](seed.md) shows, and read the namespace's connection string with `Namespaces_ListKeys`.

## Connect a released client

### .NET

**Sample:** [`test_complete_message`](../../../tests/acceptance/service-bus/Program.cs#L407) sends, receives, and completes a message with `Azure.Messaging.ServiceBus` 7.21.0. Run it with [`cargo xtask acceptance-suite service-bus`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** Point the sign-in and Resource Manager clients at Azure Double, then give the messaging client the namespace's connection string:

| Client | Setting |
|---|---|
| `Azure.Identity` 1.21.0 | Set [`TokenCredentialOptions.AuthorityHost`](https://learn.microsoft.com/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to `https://localhost:7402/`.<br>Give `ClientSecretCredential` an application of the tenant.<br>[Microsoft Entra ID](../entra/README.md) describes the application. |
| `Azure.ResourceManager` 1.14.0 | Create an [`ArmEnvironment`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armenvironment) with the endpoint `https://localhost:7401/`.<br>Give it the audience `https://management.azure.com/`.<br>Set the resource group api-version to `2024-11-01`.<br>[Azure Resource Manager](../arm/README.md) serves that version. |
| `Azure.ResourceManager.ServiceBus` 1.2.0 | Pass that environment in [`ArmClientOptions.Environment`](https://learn.microsoft.com/dotnet/api/azure.resourcemanager.armclientoptions.environment).<br>Create the namespace with `ServiceBusNamespaceCollection.CreateOrUpdate`.<br>Create queues with `ServiceBusQueueCollection.CreateOrUpdate`.<br>Read the connection string with `GetKeys`.<br>That's a method of `ServiceBusNamespaceAuthorizationRuleResource`. |
| `Azure.Messaging.ServiceBus` 7.21.0 | Pass the connection string to the `ServiceBusClient` constructor. |

With a concrete origin, such as `amqps://localhost:5673`, also set [`ServiceBusClientOptions.CustomEndpointAddress`](https://learn.microsoft.com/dotnet/api/azure.messaging.servicebus.servicebusclientoptions.customendpointaddress) to that origin. With a wildcard origin on a port other than 5671, set it to the namespace's address, such as `amqps://orders.service-bus.azure-double.localhost:5673`.

**What the sample does:**

1. Creates a queue with a 30-second lock duration through Resource Manager, and reads the namespace's connection string. A new queue keeps other messages from changing the result.
2. Creates a `ServiceBusClient` from the connection string and a sender for the queue, and calls `SendMessageAsync` with a message whose body is `hello`.
3. Creates a receiver for the queue in `PeekLock` mode and calls `ReceiveMessageAsync`, which returns the message.
4. Calls `CompleteMessageAsync` on the message. A second receive that waits two seconds returns no message.

### Python

**Sample:** [`test_send_and_settle`](../../../tests/acceptance/service-bus/python/run.py#L29) sends, abandons, completes, and dead-letters messages with `azure-servicebus` 7.15.0. Run it with [`cargo xtask acceptance-suite service-bus/python`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** Export the [installation root](../../manage-installation-root.md) with `azure-double certificate export --out azure-double-root.pem`, and pass the file to `ServiceBusClient.from_connection_string` as the `connection_verify` option. The package ignores a port in the connection string when it connects over TLS ([`Connection`](https://github.com/Azure/azure-sdk-for-python/blob/azure-servicebus_7.15.0/sdk/servicebus/azure-servicebus/azure/servicebus/_pyamqp/_connection.py#L122-L125)), so the listener must use port 5671.

**What the sample does:**

1. Creates a queue named `work` through Resource Manager.
2. Sends two messages, `keep` and `refuse`.
3. Receives `keep` and abandons it, receives it again with a delivery count of 1, and completes it.
4. Receives `refuse` and dead-letters it with the reason `Refused`. The queue is then empty.
5. Receives `refuse` from the dead-letter queue with its reason, and completes it.
