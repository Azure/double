# Connect a client

[Azure DNS](README.md) / Connect a client

Run the released .NET client in an isolated acceptance suite, or send the same requests with any HTTP client.

## Choose a way to connect

- **Released .NET client.** Run the isolated suite with [`cargo xtask acceptance-suite dns`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman. It signs in with a setting for tests only.
- **HTTP requests.** Follow [Seed test data](seed.md), which signs in and creates a zone with `curl`. Any HTTP client that trusts the installation root can send the same requests.
- **An unchanged .NET application.** Its sign-in isn't supported, because `Azure.Identity` can't validate the local authority, as [Differences from Azure](differences.md#authority-validation) describes.

## Shared setup

Start Azure Double with `azure-double start`. Resource Manager listens on `https://localhost:7401` and the Microsoft Entra ID authority on `https://localhost:7402`, as [Default ports](../../start-azure-double.md#default-ports) lists. Export the [installation root](../../manage-installation-root.md) with `azure-double certificate export` and trust it in the client process.

Nothing exists at startup. Create the tenant, application, and subscription that a test signs in to with `POST /api/management/tenants`, as [Tenants](../../management.md#tenants) describes and [Seed test data](seed.md) shows.

Every client asks for a token with the Resource Manager scope `https://management.azure.com/.default`. This value identifies the token's audience, and the requests go to the local addresses. The [Microsoft Entra ID](../entra/README.md) page describes the authority.

## Connect a released client

### .NET

**Sample:** [`test_dns_record_sets_create_read`](../../../tests/acceptance/dns/Program.cs#L256) creates and reads record sets of five types with `Azure.ResourceManager.Dns` 1.1.1. Run it with [`cargo xtask acceptance-suite dns`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** The sample is an acceptance harness that runs in isolation, and it connects only to this machine. Signing in from an application with this credential and its normal checks isn't supported, so the settings below show the endpoints for reference, not configuration to copy.

- `Azure.Identity` 1.21.0: the sample gives [`ClientSecretCredential`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientsecretcredential) the local tenant and the application's client ID and secret, and sets [`AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to `https://localhost:7402/`. With a network, the credential asks a Microsoft server about the authority, and refuses to sign in at a local one. `DisableInstanceDiscovery` turns that check off, so the client no longer confirms that its sign-in server is a Microsoft one. Don't use that setting in an application. Without a network, the check gets no answer and the client can go on without it, so a token received offline [doesn't show validation](../entra/differences.md#certificate-credentials) either.
- `Azure.ResourceManager` 1.14.0: the sample sets [`ArmClientOptions.Environment`](https://learn.microsoft.com/en-us/dotnet/api/azure.resourcemanager.armclientoptions.environment) to `new ArmEnvironment(new Uri("https://localhost:7401/"), "https://management.azure.com")`. The client sends resource groups at `2022-09-01`, so the sample also calls `SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01")`, the version Azure Double serves.
- `Azure.ResourceManager.Dns` 1.1.1: it has no endpoint setting of its own, and sends its requests through the `ArmClient`. The sample creates a zone with [`DnsZoneCollection`](https://learn.microsoft.com/en-us/dotnet/api/azure.resourcemanager.dns.dnszonecollection) on the resource group, and its record sets with the zone's collections, such as `GetDnsARecords()`.

**What the sample does:**

1. Imports a fictional tenant with one application and one subscription.
2. Signs in with `ClientSecretCredential` and creates the resource group `dns-acceptance` in `westus`.
3. Creates a zone of its own.
4. Creates an A, an AAAA, a CNAME, an MX, and a TXT record set in the zone, and checks each answer.
5. Reads each record set back, and checks that it matches what was created.

[Tested clients](clients.md) lists the other .NET cases and the versions they cover.
