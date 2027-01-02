# Connect a client

[Azure Virtual Network](README.md) / Connect a client

Start Azure Double, import a tenant, then connect the released client to Resource Manager.

## Shared setup

Resource Manager listens from the start, with no option to select.

```sh
azure-double start
```

Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process. Import a [tenant](../../management.md#tenants) that holds the client application, its secret, and a subscription. [Seed test data](seed.md) does both steps with fictional values.

## Connect a released client

### .NET

**Sample:** [`test_create_network_with_two_subnets`](../../../tests/acceptance/virtual-network/Program.cs#L216) creates a network with `Azure.ResourceManager.Network` 1.18.0 and reads it back. [`test_add_read_and_list_subnet`](../../../tests/acceptance/virtual-network/Program.cs#L297) adds a subnet. [`cargo xtask acceptance-suite virtual-network`](../../xtask.md#cargo-xtask-acceptance-suite) runs them on Linux with rootless Podman.

**Configure the client.** Create `new ArmClient(credential, subscriptionId, options)`. Two objects hold the local addresses:

- The credential is `new ClientSecretCredential(tenantId, clientId, clientSecret, credentialOptions)`. Its options set [`AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the address that `azure-double start` reports as `endpoints.authority`.
- The `ArmClientOptions` set [`Environment`](https://learn.microsoft.com/en-us/dotnet/api/azure.resourcemanager.armclientoptions.environment) to `new ArmEnvironment(new Uri("https://localhost:7401/"), "https://management.azure.com/")`. They also call `SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01")`, because the client's default version for resource groups is older than the one Azure Double serves.

The credential can't validate the local authority, a client gap that [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` in test code, and production code must not keep that setting.

**What the sample does:**

1. Signs in and creates the resource group `rg-vnet` in `westus`.
2. Calls `GetVirtualNetworks().CreateOrUpdate` with `WaitUntil.Completed`, the address space `10.0.0.0/16`, and two subnets. The client reads the operation until it finishes.
3. Reads the network back, and checks its tags, address space, subnets, and provisioning state.
