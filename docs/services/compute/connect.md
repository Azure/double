# Connect a client

[Azure Compute](README.md) / Connect a client

Start Azure Double, sign in with a released Python client, and create and read a scale set through Azure Resource Manager.

## Shared setup

Start Azure Double with `azure-double start`. Resource Manager listens on `https://localhost:7401` and the Microsoft Entra ID authority on `https://localhost:7402`, as [Default ports](../../start-azure-double.md#default-ports) lists. Export the [installation root](../../manage-installation-root.md) with `azure-double certificate export` and trust it in the client process.

Nothing exists at startup. Create the tenant, application, and subscription that a test signs in to with `POST /api/management/tenants`, as [Tenants](../../management.md#tenants) describes and [Seed test data](seed.md) shows.

Every client asks for a token with the Resource Manager scope `https://management.azure.com/.default`. This value identifies the token's audience, and the requests go to the local addresses. The [Microsoft Entra ID](../entra/README.md) page describes the authority.

## Connect a released client

### Python

**Sample:** [`test_uniform_create_read_replace`](../../../tests/acceptance/compute/run.py#L219) creates, reads, and replaces a scale set with `azure-mgmt-compute` 38.2.0. Run it with [`cargo xtask acceptance-suite compute`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** The sample is an acceptance harness that runs in isolation. Signing in from an application with this credential and its normal checks isn't supported, so the settings below show the endpoints for reference, not configuration to copy.

- `azure-identity` 1.27.1: the sample gives [`ClientSecretCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.clientsecretcredential) the local tenant, the application's client ID and secret, and `authority="https://localhost:7402"`. It reaches that authority only with a setting that also turns off authority validation, a client gap that [Differences from Azure](differences.md#authority-validation) describes. Don't use that setting in an application.
- `msal` 1.40.0: `ClientSecretCredential` configures the [`ClientApplication`](https://learn.microsoft.com/en-us/python/api/msal/msal.application.clientapplication) for you. Used directly, its `authority` setting includes the tenant, such as `https://localhost:7402/<tenant>`.
- `azure-mgmt-compute` 38.2.0: the sample passes `base_url="https://localhost:7401"` and `credential_scopes=["https://management.azure.com/.default"]` to [`ComputeManagementClient`](https://learn.microsoft.com/en-us/python/api/azure-mgmt-compute/azure.mgmt.compute.computemanagementclient), and uses its `virtual_machine_scale_sets` operations.
- `azure-mgmt-resource` 26.0.0: the sample passes the same `base_url` and `credential_scopes`, and `api_version="2024-11-01"`, to [`ResourceManagementClient`](https://learn.microsoft.com/en-us/python/api/azure-mgmt-resource/azure.mgmt.resource.resources.resourcemanagementclient), and calls `resource_groups.create_or_update`.
- `PyJWT` 2.15.1: [`jwt.decode`](https://pyjwt.readthedocs.io/en/stable/api.html) verifies a token without an emulator endpoint. The sample reads the tenant's v1 discovery document, fetches its `jwks_uri`, and selects the signing key by `kid`. It checks the RS256 signature, the issuer, the Resource Manager audience, and the lifetime.

The sample gives each client a transport whose `connection_verify` is the exported root certificate.

**What the sample does:**

1. Starts Azure Double with its own state and a fictional tenant with one application and one subscription, and exports the root certificate.
2. Signs in with `ClientSecretCredential` and verifies the Resource Manager token.
3. Creates the resource groups `workers` and `archive` in `westus`.
4. Lists the scale sets of `workers`, which is empty.
5. Calls `begin_create_or_update("workers", "pool", model).result()` with a Uniform model, the SKU `Standard_DS1_v2` with a capacity of 2, the tags `phase` and `old`, and a profile with an image, an SSH key, and a subnet. The create answers `201`, and the client polls until the set is saved.
6. Calls `get("workers", "pool")`, which returns the same model with the provisioning state `Succeeded`.
7. Sends the whole model again with only the tag `phase` set to `green`. The update answers `200`, and `get` shows only the new tag.
8. Lists `workers`, which holds `pool` only, and checks that the [Activity Log](../../management.md#read-the-activity-log) records the two writes.

[Tested clients](clients.md) lists the other Python cases and the versions they cover.
