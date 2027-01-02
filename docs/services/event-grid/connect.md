# Connect a client

[Azure Event Grid](README.md) / Connect a client

Start Azure Double with the Event Grid listener, create a custom topic or a namespace, then connect the released clients.

## Shared setup

The Event Grid listener is opt-in. Start it on a plain-HTTP port with `--event-grid-port`, or over HTTPS with `--event-grid-origin`, as [Default ports](../../start-azure-double.md#default-ports) lists. The released clients need HTTPS to send a Microsoft Entra token.

```sh
azure-double start --event-grid-origin https://localhost:7411
```

[Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes the option. Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process.

### Microsoft Entra sign-in

Import a [tenant](../../management.md#tenants) that holds a subscription, the client application, and its service principal. Add two more service principals, one for each audience the clients ask for:

- Resource Manager, whose `servicePrincipalNames` lists `https://management.azure.com/` and `https://management.azure.com`.
- Event Grid, whose `servicePrincipalNames` lists `https://eventgrid.azure.net/` and `https://eventgrid.azure.net`.

[Seed test data](seed.md) has a complete document. Any caller with a valid token can publish and receive, as [Differences from Azure](differences.md#permissions) says.

## Connect a released client

### .NET

**Sample:** [`test_publish_event_grid_one_key`](../../../tests/acceptance/event-grid/Program.cs#L321) publishes to a custom topic with `Azure.Messaging.EventGrid` 5.0.0 and a key. [`test_publish_cloudevents_entra_token`](../../../tests/acceptance/event-grid/Program.cs#L361) publishes with a Microsoft Entra token and `Azure.Identity` 1.21.0. [`test_namespace_publish_one_and_receive`](../../../tests/acceptance/event-grid/Program.cs#L450) publishes to a namespace and receives with `Azure.Messaging.EventGrid.Namespaces` 1.1.0. [`cargo xtask acceptance-suite event-grid`](../../xtask.md#cargo-xtask-acceptance-suite) runs them on Linux with rootless Podman.

**Configure the client.** For a custom topic, create `new EventGridPublisherClient(endpoint, new AzureKeyCredential(key))`. Take `endpoint` from the topic's properties, and `key` from its `listKeys` answer. Keep the endpoint's query, because it names the topic. The [EventGridPublisherClient reference](https://learn.microsoft.com/en-us/dotnet/api/azure.messaging.eventgrid.eventgridpublisherclient) documents the constructors.

For a namespace, add `https://` to the host name in its `topicsConfiguration.hostname`. Pass that address to `new EventGridSenderClient(endpoint, topic, credential)` and `new EventGridReceiverClient(endpoint, topic, subscription, credential)`. Only a Microsoft Entra credential works there.

The credential is `new ClientSecretCredential(tenantId, clientId, clientSecret, options)`, where the options set [`AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the address that `azure-double start` reports as `endpoints.authority`. To create the resources, pass an [`ArmEnvironment`](https://learn.microsoft.com/en-us/dotnet/api/azure.resourcemanager.armenvironment) with `endpoints.resourceManager` to `ArmClient`.

The credential can't validate the local authority, a client gap that [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` in test code, and production code must not keep that setting.

**What the sample does:**

1. Creates a resource group and a custom topic with `ArmClient`, then reads the topic's endpoint and first key.
2. Calls `SendEventAsync` with one event, and checks that the answer is `200`.
3. Lists the topic's events with the management API, and checks that the topic accepted that event alone.

To check what your own application published, run `azure-double event-grid event list`. The [management reference](../../management-reference.md#azure-double-event-grid-event-list) lists its options.
