# Connect a client

[Azure AI Search](README.md) / Connect a client

Start Azure Double with the AI Search listener, create the search service, then connect the released client.

## Shared setup

The AI Search listener is opt-in. Start it on a plain-HTTP port with `--ai-search-port`, or over HTTPS with `--ai-search-origin`, as [Default ports](../../start-azure-double.md#default-ports) lists. The released .NET client takes only an `https` endpoint, so start the listener with an HTTPS origin:

```sh
azure-double start --ai-search-origin https://localhost:7409
```

[Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes the option. Trust the [installation root](../../cli.md#manage-the-installation-root) in the client process.

The search service exists only after the management API creates it. Nothing configures a service or a key at startup, and no key is built in.

```sh
azure-double ai-search service create
```

The command, or `POST /api/management/ai-search/service` with `{}`, creates the service and returns its `endpoint`, `primaryKey`, `secondaryKey`, and `queryKey`. `azure-double ai-search service show` returns them again. The [management reference](../../management-reference.md#azure-double-ai-search-service-create) lists both operations.

- The endpoint is the listener's origin, such as `https://localhost:7409/`. An instance has one search service, as [Differences from Azure](differences.md#service-address) says.
- The two admin keys allow every operation. The query key only reads, counts, and searches documents.
- The service accepts Microsoft Entra tokens only when it's created with a tenant and grants, as [Microsoft Entra sign-in](#microsoft-entra-sign-in) shows.

### Microsoft Entra sign-in

Import a [tenant](../../management.md#tenants) that holds the client application, its service principal, and a service principal whose `servicePrincipalNames` lists `https://search.azure.com`. Then create the service with that tenant, and give each caller its roles by object ID:

```sh
azure-double ai-search service create --tenant 11111111-1111-4111-8111-111111111111 --grants "cccccccc-0000-4000-8000-000000000001=Search Service Contributor, Search Index Data Contributor"
```

Repeat `--grants` for each user, group, or service principal. [Data roles](operations.md#data-roles) lists what each role allows. The tenant and grants don't change after the service is created.

## Connect a released client

### .NET

**Sample:** [`test_create_and_read_index`](../../../tests/acceptance/ai-search/Program.cs#L275) creates and reads an index with `Azure.Search.Documents` 12.1.0 and an admin key. [`test_entra_token_all_operations`](../../../tests/acceptance/ai-search/Program.cs#L481) calls every served operation with a Microsoft Entra token and `Azure.Identity` 1.21.0. [`cargo xtask acceptance-suite ai-search`](../../xtask.md#cargo-xtask-acceptance-suite) runs them on Linux with rootless Podman.

**Configure the client.** Create `new SearchIndexClient(new Uri(endpoint), new AzureKeyCredential(key))`, or `new SearchClient(new Uri(endpoint), "hotels", credential)` for one index, with the service's `endpoint`. The [SearchClient reference](https://learn.microsoft.com/en-us/dotnet/api/azure.search.documents.searchclient) documents the constructors. Leave `SearchClientOptions.Audience` unset: the client asks for `https://search.azure.com/.default`, which the service accepts.

For a Microsoft Entra token, create `new ClientSecretCredential(tenantId, clientId, clientSecret, options)`, where the options set [`AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to the address that `azure-double start` reports as `endpoints.authority`. An API key needs no sign-in.

The credential can't validate the local authority, a client gap that [Differences from Azure](differences.md#authority-validation) describes. The sample sets `DisableInstanceDiscovery` only in a test build, and production code must not keep that setting.

**What the sample does:**

1. Creates the search service with `POST /api/management/ai-search/service` and takes the primary admin key. It stops if the service already exists, because step 2 deletes every index on it.
2. Creates a `SearchIndexClient` from the endpoint and the key, and deletes every index, so that other tests don't affect the result.
3. Calls `CreateIndex` with an index named `hotels` that has six fields. The answer is `201`.
4. Calls `GetIndex` with the same name. The answer is `200`.
5. Checks that each field has the name, type, and attributes that were sent.
