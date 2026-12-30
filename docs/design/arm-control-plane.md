# One control plane for resource providers

In this proposed design, providers expose resources through [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) (ARM). A service implements its resource behavior once. A request from a deployment goes through the same ARM checks as a direct request from a client.

ARM is the control plane for Azure resource operations. Providers declare the resource types and operations they serve on the shared [Resource Manager listener](../providers.md#hosts). A test can also prepare its local environment directly, without making any ARM requests.

## Start a focused test

A fresh environment has a default tenant and subscription, separate synthetic administrator, contributor and reader identities with their role assignments, and a default resource group in a default region. Each enabled provider supplies a default resource in that group. A test can use a provider's data plane immediately. The default identities still need the permissions each operation requires.

For example, a test reads a synthetic secret from the default vault with an identity that has permission to read it. The test needs no import, resource group creation or vault deployment. A test of vault creation instead sends a `PUT` through ARM for a different vault.

## Save and restore an environment

The test harness exports the whole local environment as one consistent snapshot. It includes the tenant, identities, assignments, resource hierarchy, provider data, pending operations and [ambient overrides](ambient-conditions.md#defaults-and-overrides). Import validates the snapshot and its references before replacing the destination's [state](state-store.md#decision). A failed import leaves the destination unchanged.

Restore preserves local resource IDs, relationships and explicit empty collections. It neither adds missing defaults nor replays ARM requests. Both paths populate the same provider state. Subsequent application calls use the normal authorization checks. The [rules for importing Azure exports](values.md) still apply to data from outside the local environment.

## Register a type

The [provider contract](../../crates/azure-double-provider/src/lib.rs) defines HTTP routes and the Resource Manager host. Under this proposal, one provider-declared table is authoritative for registered ARM routes, resource types and supported API versions. Each entry specifies the namespace, type, scope, method, path, API versions, access action, handler and response contract, including any polling behavior and service-specific unsupported-version error. At startup ARM rejects ambiguous registrations and identifies both providers. A type without a handler for an operation cannot report success for it. Direct non-ARM routes keep their existing version handling. The [provider dispatch design](arm-provider-dispatch.md) derives this table's types and scopes from the routes providers already declare, and its API versions, access action and unsupported-version error from an `access` declaration on each route.

For example, [Azure Key Vault](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update?view=rest-keyvault-keyvault-2024-11-01) declares `Microsoft.KeyVault/vaults` at resource group scope. A `PUT` targets `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}`. ARM derives the vault ID from the path.

## Where each piece lives

Every provider plugs into the same control plane. The pieces they share live in shared crates, and each provider's crate keeps only what's its own.

| Piece | Where it lives |
|---|---|
| Tenants and subscriptions, with the users, groups and service principals they hold | Each tenant's [directory](../management.md#tenants) document, in `azure-double-directory`. Management groups, role assignments, custom role definitions and deny assignments live there too, as the [role-based access design](https://github.com/Azure/double/pull/729) describes, and so do Policy definitions and assignments. |
| Resource groups and regions | `azure-double-arm`: [resource_groups.rs](../../crates/azure-double-arm/src/resource_groups.rs) and [locations.rs](../../crates/azure-double-arm/src/locations.rs). |
| ARM's checks: version, token, authorization and scope | `azure-double-arm`: [admission.rs](../../crates/azure-double-arm/src/admission.rs). |
| The resource type table | The contract's registry: [resource_types.rs](../../crates/azure-double-provider/src/registry/resource_types.rs). |
| Dispatch from ARM to a provider's handler | The server: [resource_manager.rs](../../crates/azure-double/src/server/resource_manager.rs). |
| The authorization point | The contract: `Authorizer`, `Gate` and `Standard` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs). A provider asks it for data-plane checks, so it stays in the contract. |
| Routes for management groups, role definitions and assignments, Azure Policy, the providers API and deployments, and Azure RBAC's role-checking authorizer | `azure-double-arm`, as the layers in [Build it with the factory](#build-it-with-the-factory) add them. The server gives the role-checking authorizer to the gate at startup, so a provider uses it without depending on ARM's crate. |
| A provider's resource types | Its own crate, such as Key Vault's vaults in [vaults.rs](../../crates/azure-double-keyvault/src/vaults.rs) and Storage accounts in [accounts.rs](../../crates/azure-double-storage/src/accounts.rs), each route with the `access` it declares. The crate also holds the provider's manifest and its [portal extension](portal-extensions.md), the pages a person uses to manage the service. |
| The contract both sides compile against | `azure-double-provider`: `Provider`, `Route`, `Declaration`, `Access` and the manifest types. |

`cargo xtask lint` keeps ARM's crate and the providers' crates apart. Only the server, `azure-double`, may depend on `azure-double-arm`. `azure-double-arm` may depend on the contract and on shared crates such as `azure-double-directory`, but not on a provider's crate, one whose routes declare a resource type on the Resource Manager host. The two reach each other only through the contract, so adding a provider changes no ARM code. The [boundary check](#how-to-check-the-boundary) exercises the rule.

## The provider manifest

Each provider declares its control plane once, in its own crate, and hands it to ARM through its `Declaration`. ARM already takes each type's scope, methods and API versions from the provider's routes and their `access` declarations, as the [dispatch design](arm-provider-dispatch.md#learn-which-provider-owns-a-type) describes. The manifest holds only what the routes can't say ([Don't repeat yourself](principles.md#p14-dont-repeat-yourself-dry)):

- **Namespace and types.** The namespace, such as `Microsoft.KeyVault`, and each resource type's locations and capabilities as [Providers - Get](https://learn.microsoft.com/en-us/rest/api/resources/providers/get) reports them.
- **Default resource.** The resource a fresh environment holds in the default resource group, as [Start a focused test](#start-a-focused-test) describes.

Built-in roles aren't in the manifest. A provider's roles come from the one built-in role record, matched by the namespaces its routes declare, as the role-based access design describes. The operations list that `GET /providers/{namespace}/operations` returns, and Policy aliases, join the manifest when a test needs them. Until then the [coverage page](../services.md) marks each one ❌.

At startup ARM merges every manifest with the routes. It refuses to start, naming the provider, when a manifest names a type that no route serves, or a default resource's type has no `PUT` route. The registry already refuses two providers that serve one type, as [Routes](../providers.md#routes) describes. A request never finds a half-registered type.

Released clients see the merged result. `GET /subscriptions/{subscriptionId}/providers` and `/providers/{namespace}` list each namespace with its types, locations and API versions. `az provider show` reads them, and so does the Terraform AzureRM provider when it's set to [register resource providers](https://registry.terraform.io/providers/hashicorp/azurerm/latest/docs#resource-provider-registrations).

Registration follows Azure. A subscription starts with the namespaces that [Resource providers for Azure services](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/azure-services-resource-providers) marks as registered by default. The default subscription also has every enabled provider's namespace registered, because it holds each provider's default resource. `register` and `unregister` change a namespace's state. A write to a type whose namespace isn't registered gets the `MissingSubscriptionRegistration` error that [Resolve errors for resource provider registration](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-register-resource-provider) describes. A deployment first registers the namespaces its template uses, as [Azure resource providers and types](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-providers-and-types) describes for Azure.

## Follow a request

1. ARM matches the scope, resource type, method, path and API version against the provider's table. It distinguishes a collection list from an individual read. For an unsupported version on a registered route, ARM selects and returns the unsupported-version error from the response contract without calling the handler.
2. ARM authenticates the caller and checks [Azure role-based access control](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview) for the declared action at that scope, including inherited assignments. It evaluates applicable [Azure Policy deny rules in Resource Manager mode](https://learn.microsoft.com/en-us/azure/governance/policy/concepts/effect-deny) on creates and updates. Either denial returns `403` before the handler runs. Only after these checks pass does ARM pass the request, with the original resource name, to the handler.
3. The provider validates service-specific fields and reads or changes its own state. The same state supplies create, read, update, delete and list results. For each page, the provider supplies a batch and, if more results remain, a continuation cursor. ARM constructs the local `nextLink` from the cursor and preserves the scope, filters and API version. ARM repeats the original list operation's authorization checks before asking the provider for the next batch and returns only resources the caller can read on every page. For a vault, the local vault URI reaches that vault's data plane. A different vault name cannot select its secrets. Data-plane permissions remain separate.
4. For a [long-running operation](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations), ARM tracks the operation separately from its resource. It returns the status, `Azure-AsyncOperation` or `Location` URL and retry interval the operation specifies. Polling uses the [local origin](../providers.md#hosts), checks access and reports progress or the terminal result without repeating the write. Acceptance alone never means success.

## Azure Policy

The test it serves: a team checks that its deny assignments, such as an allowed-locations rule, refuse a noncompliant template on the developer's machine before the template reaches Azure. Azure Policy's routes live in ARM's crate beside RBAC's, and its data lives in tenant documents the same way. `policyDefinitions` holds custom definitions, and `policyAssignments` holds assignments at management group, subscription and resource group scope. ARM serves [Policy Definitions](https://learn.microsoft.com/en-us/rest/api/policy-authorization/policy-definitions) and [Policy Assignments](https://learn.microsoft.com/en-us/rest/api/policy-authorization/policy-assignments) at the versions released clients send. Built-in definitions aren't served, and the [coverage page](../services.md) marks them ❌.

On a create or update, after the role check passes, ARM evaluates the `deny` effect of every assignment that applies at the request's scope. A rule reads the request's top-level [fields](https://learn.microsoft.com/en-us/azure/governance/policy/concepts/definition-structure-policy-rule#fields): `name`, `type`, `location` and `tags`. A match answers `403` with the [`RequestDisallowedByPolicy`](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-policy-requestdisallowedbypolicy) error, naming the assignment and definition, before the handler runs. ARM doesn't evaluate aliases, the other effects, such as `audit`, `modify` and `deployIfNotExists`, or compliance results. The coverage page marks each one ❌ until a layer adds it.

## How to check the boundary

Register a test type with routes the client can exercise, without editing the server or ARM code. Block all outbound network traffic and use the unmodified Python `ResourceManagementClient` from [`azure-mgmt-resource` 26.0.0](../client-endpoints.md#python) to create, read, update, list and delete a resource. Use documented client settings to reach the local HTTPS endpoint with certificate validation enabled. Send a request to a registered route with an unsupported API version and assert that ARM returns the unsupported-version error without calling the provider.

Seed two readable resources and configure one result per page. Follow the first page's local `nextLink` and assert that the second request returns the other ID and that both IDs appear exactly once across the two pages. Revoke read access before retrying the continuation and assert that ARM denies it without calling the handler. Hold an asynchronous delete pending and verify that acceptance and polling while held do not report terminal success. Release the delete, poll to terminal success, then read the resource and assert that it returns `404`.

Repeat a write without the required role, then with the role but a denied location. Assert the distinct ARM error in each case, no handler call and unchanged provider state. Repeat both through a deployment and assert the same distinct errors, a failed deployment lifecycle result, no handler call and unchanged provider state.

Start each provider in a fresh environment. Use a released data-plane client to read its default resource without an import or an ARM call. Verify that a reader cannot update the resource through ARM.

Change a resource and its permissions, export the environment, and import it into a separate instance. Check that both clients see the same IDs, values and access decisions as before export. Verify that setup sends no ARM requests, that a deleted resource stays absent and that an invalid snapshot leaves the restored state intact.

Add the test type's manifest and assert that `az provider show` lists its namespace, type, locations and API versions, still with no ARM edit. Give a manifest a type that no route serves, and assert that startup refuses it and names the provider. In a subscription other than the default one, assert that a `PUT` to the test type gets `MissingSubscriptionRegistration` until `az provider register` registers its namespace. Create the denied-location policy with `az policy definition create` and assign it at a resource group with `az policy assignment create`. Assert that a vault `PUT` in another location gets `403 RequestDisallowedByPolicy` naming the assignment, with no handler call, and that a vault in an allowed location is created.

## Build it with the factory

Each piece is a small pull request. Layers 1 to 3 of the [dispatch design](arm-provider-dispatch.md#build-the-deployments-service-on-it) are on `main`: the type table, [in-process dispatch](https://github.com/Azure/double/pull/531), [ARM's checks once per route](https://github.com/Azure/double/pull/532), and Key Vault's vault routes behind them. The manifest contract comes next, because every later build reads it. The rest are factory builds of the `arm` service, one at a time, each tested with released clients. When a build exposes a gap in the factory, its fix goes in a separate pull request labeled `factory`, with a behavior test, and work on the next ARM piece continues meanwhile.

1. **Manifest contract.** Add the manifest types and `Declaration::manifest` to `azure-double-provider`, ARM's startup merge with its refusals, the dependency rule in `cargo xtask lint`, and the example provider's manifest.
2. **Providers.** Serve the provider list, get, register and unregister from the manifests, and `MissingSubscriptionRegistration` for a namespace that isn't registered. Tests: `az provider list`, `show` and `register`, and `providers` through `ResourceManagementClient` from `azure-mgmt-resource`.
3. **Role-based access.** The layers of the [role-based access design](https://github.com/Azure/double/pull/729).
4. **Azure Policy.** Definitions and assignments, then the `deny` check. Tests: the denied-location case in [How to check the boundary](#how-to-check-the-boundary).
5. **Deployments.** Layers 4 to 7 of the dispatch design: the deployment record, the template engine, the operations list and compiled Bicep. A Bicep or ARM template then deploys a vault through the same checks as a direct request.
6. **Each provider's manifest and portal extension.** Each provider adds its manifest and a portal extension for managing its resources: Key Vault first, then Storage accounts, then App Configuration stores and user-assigned managed identities as their control planes land. A factory build of a new service adds the same pieces.
