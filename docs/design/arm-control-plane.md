# One control plane for resource providers

This intended design describes [Azure Resource Manager](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview) (ARM) in Azure Double: the control plane that every resource provider plugs into. Providers declare the resource types and operations they serve on the shared [Resource Manager listener](../providers.md#hosts). ARM routes each request to the serving provider, checks access once, and applies Azure RBAC and Azure Policy. A service implements its resource behavior once, so a request from a deployment goes through the same checks as a direct request from a client. A client can therefore model a Bicep or ARM template deployment. A test can also prepare its local environment directly, without any ARM request.

## Where each piece lives

Every provider plugs into the same control plane. The common pieces, which are ARM itself, Azure RBAC and Azure Policy, live in ARM's crate, `azure-double-arm`. Each provider's control-plane pieces live in that provider's own crate. The Built column says which pieces exist on `main`. This design adds the others.

| Piece | Where it lives | Built |
|---|---|---|
| Tenants and subscriptions, with the users, groups, applications and service principals they hold | Each tenant's [directory](../management.md#tenants) document, in [`azure-double-directory`](../../crates/azure-double-directory/src/tenant.rs). | Yes |
| Subscription, tenant, location and resource group routes | `azure-double-arm`: [lib.rs](../../crates/azure-double-arm/src/lib.rs), [locations.rs](../../crates/azure-double-arm/src/locations.rs) and [resource_groups.rs](../../crates/azure-double-arm/src/resource_groups.rs). | Yes |
| ARM's checks: version, token, authorization and scope | `azure-double-arm`: [admission.rs](../../crates/azure-double-arm/src/admission.rs), offered to the server through the contract's `Admission` trait in [resource_manager.rs](../../crates/azure-double-provider/src/resource_manager.rs). | Yes |
| The resource type table | The contract's registry: [resource_types.rs](../../crates/azure-double-provider/src/registry/resource_types.rs). | Yes |
| Dispatch from ARM to a provider's handler | The server: [resource_manager.rs](../../crates/azure-double/src/server/resource_manager.rs). | Yes |
| The authorization point | The contract: `Authorizer`, `Gate` and `Standard` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs). A provider asks it for data-plane checks, so it stays in the contract. | Yes |
| Management groups, role definitions, role assignments, deny assignments, Policy definitions and Policy assignments, with their routes and records, and the role-checking authorizer | `azure-double-arm`. The server gives the authorizer to the gate at startup, so a provider uses it without depending on ARM's crate. | No |
| The providers API, registration and deployments | `azure-double-arm` | No |
| A provider's resource types | Its own crate, such as Key Vault's vaults in [vaults.rs](../../crates/azure-double-keyvault/src/vaults.rs), Storage accounts in [accounts.rs](../../crates/azure-double-storage/src/accounts.rs), and Event Hubs and Service Bus namespaces in [namespaces.rs](../../crates/azure-double-event-hubs/src/namespaces.rs) and [namespaces.rs](../../crates/azure-double-service-bus/src/namespaces.rs), each route with the `access` it declares. | The Key Vault, Storage, Event Hubs and Service Bus routes declare `access` |
| A provider's manifest and [portal extension](portal-extensions.md), the pages a person uses to manage the service | The provider's crate | No |
| The contract both sides compile against | `azure-double-provider`: [`Provider`, `Route` and `Declaration`](../../crates/azure-double-provider/src/lib.rs), [`Access`](../../crates/azure-double-provider/src/resource_manager.rs) and the manifest types. | All but the manifest types |

## Start a focused test

A fresh environment has a default tenant and subscription, separate synthetic administrator, contributor and reader identities with their role assignments, and a default resource group in a default region. Each enabled provider supplies a default resource in that group. A test can use a provider's data plane immediately. The default identities still need the permissions each operation requires.

For example, a test reads a synthetic secret from the default vault with an identity that has permission to read it. The test needs no import, resource group creation or vault deployment. A test of vault creation instead sends a `PUT` through ARM for a different vault.

## Save and restore an environment

The test harness exports the whole local environment as one consistent snapshot. It includes the tenant, identities, assignments, resource hierarchy, provider data, pending operations and [ambient overrides](ambient-conditions.md#defaults-and-overrides). Import validates the snapshot and its references before replacing the destination's [state](state-store.md#decision). A failed import leaves the destination unchanged.

Restore preserves local resource IDs, relationships and explicit empty collections. It neither adds missing defaults nor replays ARM requests. Both paths populate the same provider state. Subsequent application calls use the normal authorization checks. The [rules for importing Azure exports](values.md) apply to data from outside the local environment.

## Declare a resource type

The [provider contract](../../crates/azure-double-provider/src/lib.rs) defines HTTP routes and the Resource Manager host. A provider declares each ARM route once, and ARM derives the rest. The route gives the type, scope, method and path. The route's [`Access`](../../crates/azure-double-provider/src/resource_manager.rs) declaration gives the access action, the API versions and the service's unsupported-version answer. A type without a handler for an operation can't report success for it. Direct non-ARM routes keep their own version handling.

For example, [Azure Key Vault](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update?view=rest-keyvault-keyvault-2024-11-01) declares `Microsoft.KeyVault/vaults` at resource group scope. A `PUT` targets `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault/vaults/{vaultName}`. ARM derives the vault ID from the path.

## The provider manifest

Each provider declares its control plane once, in its own crate, and hands it to ARM through its `Declaration`. ARM takes each type's scope, methods and API versions from the provider's routes and their `access` declarations. The manifest holds only what the routes can't say ([Don't repeat yourself (DRY)](principles.md#p14-dont-repeat-yourself-dry)):

- **Namespace and types.** The namespace, such as `Microsoft.KeyVault`, and each resource type's locations and capabilities as [Providers - Get](https://learn.microsoft.com/en-us/rest/api/resources/providers/get) reports them.
- **Default resource.** The resource a fresh environment holds in the default resource group, as [Start a focused test](#start-a-focused-test) describes.

Built-in roles aren't in the manifest. A provider's roles come from the one [built-in role record](#built-in-roles), matched by the namespaces its routes declare. The operations list that `GET /providers/{namespace}/operations` returns, and Policy aliases, join the manifest when a test needs them. Until then the [coverage page](../services.md) marks each one ❌.

At startup ARM merges every manifest with the routes. It refuses to start, naming the provider, when a manifest names a type that no route serves, or a default resource's type has no `PUT` route. The registry refuses two providers that serve one type, as [Routes](../providers.md#routes) describes. A request never finds a half-registered type.

Besides its manifest, a provider extends the [portal](portal-extensions.md) with the pages that manage its resources. A factory build of a service adds a portal surface for that service.

### Registration

Released clients see the merged result. `GET /subscriptions/{subscriptionId}/providers` and `/providers/{namespace}` list each namespace with its types, locations and API versions. `az provider show` reads them, and so does the Terraform AzureRM provider when it's set to [register resource providers](https://registry.terraform.io/providers/hashicorp/azurerm/latest/docs#resource-provider-registrations).

Registration follows Azure, with one difference for tenant documents written before it. A subscription in a tenant document may list its registered namespaces in `registeredProviders`, a key Azure Double adds to the subscription. When a subscription has that list, the list is its whole registered set, and import adds nothing to it. So a namespace that [Resource providers for Azure services](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/azure-services-resource-providers) marks as registered by default is registered only when the list names it. Azure lets a subscription unregister such a namespace too: the [`Unregister-AzResourceProvider`](https://learn.microsoft.com/en-us/powershell/module/az.resources/unregister-azresourceprovider) example unregisters `microsoft.support`, which that page marks as registered by default. A subscription without the list, as in every tenant document written before step 2, starts with every enabled provider's namespace registered, so its writes keep working. Azure has no such case, so [Decisions for review](#decisions-for-review) weighs it and the [coverage page](../services.md) lists it as a difference. Azure's portal and command line also register most providers automatically, as [Resolve errors for resource provider registration](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-register-resource-provider) says. The default subscription starts with every enabled provider's namespace registered, because it holds each provider's default resource. `register` and `unregister` change a namespace's state and write the resulting list to the subscription's `registeredProviders`, so `tenant show` returns it and `tenant import` restores it: an unregistered namespace stays unregistered. A write to a type whose namespace isn't registered gets the `MissingSubscriptionRegistration` error that the same page describes. ARM checks only the namespaces of providers that have a manifest. A provider without one keeps answering as before until its manifest lands in [step 20](#build-it-with-the-factory). A deployment first registers the namespaces its template uses, as [Azure resource providers and types](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-providers-and-types) describes for Azure.

## Dispatch through Resource Manager

ARM learns which provider serves a resource type, calls that provider in-process as the caller, and checks access once. The server flattens every provider's routes into one table for each host (`Routes::new` in [routes.rs](../../crates/azure-double/src/server/routes.rs)). For each request, `Routes::find` returns the first route on the request's host that matches the path and method. The server reads the body, builds a `Call` with a fresh `Gate` (`answer` in [respond.rs](../../crates/azure-double/src/server/respond.rs)) and passes it to the provider that declared the route. A route that declares no `Access` keeps its own checks, so its provider authenticates the caller and asks the [authorization point](../providers.md#ask-the-authorization-point) itself.

### Learn which provider serves a type

A provider declares each ARM route as a `Route` on `Host::ResourceManager` ([provider contract](../../crates/azure-double-provider/src/lib.rs), [routes](../providers.md#routes)). A path template of the form `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{Namespace}/{type}/{name}` names its resource type in its literals. For example, the vault routes name `Microsoft.KeyVault/vaults`.

At startup the [registry](../../crates/azure-double-provider/src/registry/resource_types.rs) builds a type table from those templates: resource type and scope, mapped to the serving provider and its routes for each method. A provider that adds a type edits no core file. The registry refuses two services that declare the same host, method and overlapping template (`check_routes` and `templates_overlap` in [registry.rs](../../crates/azure-double-provider/src/registry.rs)), so each method on a type has one provider. A route whose template names no `providers/{Namespace}/{type}` segment, such as cloud metadata or a subscription read, stays out of the table and is served as it is.

A provider's `Provider::access(call)` takes the call and returns an `Access` for its route, or `None` for a route that declares none. An `Access` holds:

- `action`, such as `Microsoft.KeyVault/vaults/write`.
- `api_versions`, the versions the route serves, such as `["2026-05-15"]` for the vault routes.
- `unsupported_version`, the answer for a missing or unserved version, written by the provider with its service's status, code and message, such as Key Vault's `400 UnsupportedApiVersion`.

ARM checks the API version against `api_versions` and answers with `unsupported_version` without calling the handler.

### Call a provider in-process

ARM calls the serving provider through the same route table and `Call` the server builds, with no socket:

```rust
let response = call.resource_manager.dispatch(Dispatch {
    method: Method::PUT,
    path_and_query: "/subscriptions/.../providers/Microsoft.KeyVault/vaults/a?api-version=2026-05-15",
    principal: caller,
    body: template_resource_body,
    if_match: None,
});
```

`Routes` is private to the server crate, so the provider crate defines a [`ResourceManager` trait](../../crates/azure-double-provider/src/resource_manager.rs) with the one method `dispatch`, and the server [implements it](../../crates/azure-double/src/server/resource_manager.rs). The server passes it to every handler as `Call::resource_manager`, as it passes `origins` and `gate`. `dispatch` runs the same interceptors and fault rules as a request on the Resource Manager listener, so a fault rule that fails a vault `PUT` also fails that `PUT` inside a deployment. It then finds the route, runs [ARM's checks](#check-access-once-at-arm) with the dispatched principal, builds a `Call` with the method, path, query, body and `If-Match`, and calls the provider's `handle` on the calling thread. It returns the response unchanged. `PUT`, `GET`, `DELETE` and the collection `GET` all use it. [Call a Resource Manager route](../providers.md#call-a-resource-manager-route) lists the answers for a path that no route serves.

`Origins::fetch` has its own job. It sends only `GET`, writes a request head with `Host`, `Accept` and `Connection` and no `Authorization` or body, and goes through a listener's socket with a 5 second timeout ([call another host](../providers.md#call-another-host), `fetch` in [fetch.rs](../../crates/azure-double-provider/src/fetch.rs)). A deployment needs other methods, a body, a caller and `If-Match`, and needs ARM's checks to run once and not again at a listener. Several providers rely on `fetch`, so `dispatch` is a separate entry point beside it.

### Present the caller's identity

ARM ["authenticates and authorizes the request before forwarding it to the appropriate Azure service"](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview). To deploy a template, the caller needs ["write access on the resources you're deploying and access to all operations on the Microsoft.Resources/deployments resource type"](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/deploy-cli). The deployment engine therefore acts as the deploying caller: each resource write in a template is authorized as that caller, at that resource's scope.

The dispatch carries the caller as the `Principal` that ARM's authentication produced (`Principal::verified` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs)), not as a bearer token. Once ARM's checks allow a request, direct or dispatched, the server sets `Call::admitted` to the principal the gate allowed. A request from a client can't set it, since only in-process code builds a `Call`, while a header could come from any client. A provider whose route declares `access` reads `call.admitted` and makes no token check or gate call of its own. Azure Double issues no second token, and the deployment engine never holds a credential of its own. No public Microsoft source describes the headers Azure sends from ARM to a resource provider, so this design doesn't emulate them.

### Check access once at ARM

For a request to a route that declares `access`, ARM runs these checks before the provider's handler. The first check that fails answers the request. Checks 1 to 5 are [built](../../crates/azure-double-arm/src/admission.rs); this design adds checks 6 and 7. When the `arm` service doesn't run, a route that declares `access` gets Azure Double's `501`.

1. **Unserved API version.** A version that isn't in `api_versions`, or more than one, gets the route's `unsupported_version` answer.
2. **Token verdict.** The bearer token check produces a verdict without answering. A missing or expired token becomes a refusal holding ARM's `401` with a challenge, `AuthenticationFailed` or `ExpiredAuthenticationToken`, that an authorizer may override with `accept_all`. A token from a tenant that doesn't hold the subscription is `InvalidAuthenticationTokenTenant`. A token outcome with no published Azure answer for the path is Azure Double's `501`. A dispatched call skips this step: its principal becomes `Verdict::Accepted`.
3. **Authorization.** `gate.decide` runs with that verdict, `Plane::Control`, the route's `action` and the resource ID as scope. ARM builds the resource ID from the route's path template: each literal segment in the template's casing, whatever casing the request used, and each captured name percent-decoded, with the letter case the request sent. A request to `/SUBSCRIPTIONS/{id}/RESOURCEGROUPS/My%28Group%29/...` therefore gets the scope `/subscriptions/{id}/resourceGroups/My(Group)/...`, as test `the_authorization_point_receives_the_resource_id_not_the_path_as_sent` in [the dispatch tests](../../crates/azure-double/src/server/resource_manager/tests.rs) shows. A denial answers with the gate's response. [Role-based access](#role-based-access) defines what this check reads and how it decides. After the authorizer allows a `PUT` into a resource group whose delete is in progress, the gate refuses it with `409 ResourceGroupBeingDeleted`.
4. **Missing API version.** A request without `api-version` gets the route's `unsupported_version` answer. When the token was also refused, the answer is `501`, because no published response shows which error comes first.
5. **Scope.** The principal's tenant holds the subscription, or the answer is `404 SubscriptionNotFound`. The subscription's state allows the operation. For a resource group scope, the group exists, or the answer is `404 ResourceGroupNotFound`, the code [common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors) lists for a target group that doesn't exist, with the body the group read gives ([Azure Resource Manager](../services/arm/README.md)).
6. **Registration.** A write to a type whose namespace isn't [registered](#registration) gets `MissingSubscriptionRegistration`.
7. **Policy.** On a create or update, ARM evaluates [Azure Policy](#azure-policy) deny rules.

Authorization comes before the scope lookup. Azure's [`AuthorizationFailed` message](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---authorization-failed) reads "does not have authorization to perform action '...' over scope '...' or the scope is invalid", so a caller with no role gets `403` whether or not the scope exists, and learns nothing about it.

The provider validates its fields, names, uniqueness and state, and every data-plane access. Data-plane hosts keep their own checks and ask the gate with `Plane::Data`.

A provider moves its routes behind ARM's checks in one change. Until it does, it declares no `access` on them, ARM runs none of these checks for them, and the provider answers on its own.

### What the vault routes answer

Key Vault's three vault routes declare `access` ([vaults.rs](../../crates/azure-double-keyvault/src/vaults.rs)), so ARM's checks answer these requests:

| Request | Answer |
|---|---|
| `PUT`, `GET` or `DELETE` into a resource group that doesn't exist, with access | `404 ResourceGroupNotFound`. No vault is created. |
| No `Authorization` header | `401 AuthenticationFailed` with ARM's challenge, as the group routes answer. Azure Double's `501` when no tenant holds the subscription. |
| An expired token | `401 ExpiredAuthenticationToken` with ARM's challenge. Azure Double's `501` when no tenant holds the subscription. |
| A token that fails for another reason | Azure Double's `501` |
| A token from a tenant that doesn't hold the subscription, when another tenant holds it | `401 InvalidAuthenticationTokenTenant` with a challenge at the holding tenant |
| An unserved `api-version` with a refused token | `400 UnsupportedApiVersion`, with Key Vault's body |
| No `api-version` with a refused token | Azure Double's `501` |
| A write in a disabled subscription | `409 ReadOnlyDisabledSubscription` |

The gate's scope is the resource ID ARM builds. The standard authorizer ignores the scope.

### Follow a request

1. ARM matches the scope, resource type, method, path and API version against the type table. It distinguishes a collection list from an individual read.
2. ARM runs [its checks](#check-access-once-at-arm) for the declared action at that scope, including inherited assignments. A denial returns before the handler runs. Only after the checks pass does the handler receive the request, with the original resource name.
3. The provider validates service-specific fields and reads or changes its own state. The same state supplies create, read, update, delete and list results. For each page, the provider supplies a batch and, if more results remain, a continuation cursor. ARM constructs the local `nextLink` from the cursor and preserves the scope, filters and API version. ARM repeats the original list operation's authorization checks before asking the provider for the next batch. Lists aren't filtered by the caller's access, as [Open questions](#open-questions) explains. For a vault, the local vault URI reaches that vault's data plane. A different vault name can't select its secrets. Data-plane permissions remain separate.
4. For a [long-running operation](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations), ARM tracks the operation separately from its resource. It returns the status, `Azure-AsyncOperation` or `Location` URL and retry interval the operation specifies. Polling uses the [local origin](../providers.md#hosts), checks access and reports progress or the terminal result without repeating the write. Acceptance alone never means success.

### Long-running operations

ARM's [asynchronous operations](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations) answer `201` or `202`. The client polls the `Azure-AsyncOperation` URL when the response has one, or otherwise the `Location` URL after `Retry-After`. An `Azure-AsyncOperation` status body holds `status` and, on failure, `error`, and `Succeeded`, `Failed` and `Canceled` are terminal. A `Location` poll answers `202` while the operation runs, and its final status code, such as `200` or `204`, or an error, when it ends.

The deployment engine consumes a dispatched provider's answer the same way. A `200` or `201` without either header has finished, as a vault `PUT` does ([Key Vault vaults](../services/key-vault/vaults.md)). A `201` or `202` with a header is polled through `dispatch` as the same caller, until the status body is terminal or the `Location` poll stops answering `202`. The engine waits `Retry-After` between polls on the [service clock](../providers.md#read-the-service-time).

### Errors

ARM's own refusals and every error the deployments service writes use the common `ErrorResponse` and `ErrorDetail` shape: `code`, `message`, `target`, `details` and `additionalInfo` ([common types v5 at azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/common-types/resource-management/v5/types.json)). A provider's own error body passes through unchanged to a direct client.

## Deployments

The deployments service uses the type table, `dispatch` and ARM's checks. It registers the namespaces a template uses, evaluates the template, and sends each resource to its provider as the deploying caller. The deployment holds only its template, parameters and lifecycle. It serves deployment `PUT`, `GET`, `DELETE` and list at resource group scope, with `operationStatuses` polling, and an operations list with one entry for each dispatched write. The template engine evaluates `parameters()`, `resourceId()` and `reference()`, builds the graph from `dependsOn` and implicit `reference()` targets, and dispatches independent resources concurrently.

A deployment is long-running. Its `PUT` answers `201` with `provisioningState` `Accepted` and an `Azure-AsyncOperation` URL under `.../deployments/{deploymentName}/operationStatuses/{operationId}`, as the [asynchronous operations](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations) page's deployment example shows. The deployment's `provisioningState` and its operations list report progress while it runs.

When a dispatched write fails, the deployment operation for that resource records the provider's status code and error in `statusCode` and `statusMessage`. The deployment ends `Failed` with an `error` of code `DeploymentFailed` whose `details` hold each failed operation's error ([deployments 2025-04-01 at azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/deployments/stable/2025-04-01/deployments.json), [common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors)).

## Role-based access

Azure Double emulates [Azure role-based access control (Azure RBAC)](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview) for every service. ARM serves role definitions, role assignments, deny assignments and management groups from `azure-double-arm`. The [authorization point](../providers.md#ask-the-authorization-point) checks them on each control-plane and data-plane request that Azure RBAC governs.

This part of the design builds on these parts of `main`:

- The authorization point: `Authorizer`, `Gate`, `Standard` and `Principal` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs). `Standard` passes the provider's verdict through and is documented as the base that a role-checking wrapper builds on.
- The [directory](../management.md#tenants), which holds each tenant's users, groups, service principals and subscriptions with per-resource versions. `Tenant::transitive_groups` in [tenant.rs](../../crates/azure-double-directory/src/tenant.rs) finds every group that holds a principal, directly or through nested groups.
- The [Activity Log projection](../../crates/azure-double-monitor/src/activity_log.rs), which turns a role assignment write at subscription or resource group scope into an event ([Activity Log coverage](../providers/monitor/README.md)).
- [Feature flags](feature-flags.md).

`main` has no Azure RBAC: any caller with a valid token may run any operation that Azure RBAC would govern, and Key Vault's `grants` emulate its access-policy model ([Azure services](../services.md#not-emulated)).

### Evidence

Each behavior on this page carries one of these labels, as [Support only proven behavior](principles.md#p3-support-only-proven-behavior) and [Evidence decides](principles.md#p13-evidence-decides) require.

| Label | Meaning |
|---|---|
| Recorded | A released client's recorded session shows the request and the answer. The recordings are Azure CLI tests at [azure-cli@4e50574c](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings), the commit of the 2.94.1 release, as the table below lists. |
| Specified | The REST API specification at [azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization) defines it. |
| Published | A Microsoft Learn page states it. Learn pages aren't version-pinned. |
| Inferred | It follows from the sources above, and the row gives the reasoning. |
| Unknown | No inspected public source shows it. |

Earlier Azure CLI releases made the recordings. Each one names its client in the `User-Agent` header and its day in the `date` header, and each sends the same `Microsoft.Authorization` api-versions as Azure CLI 2.94.1: `2022-04-01` for role assignments and `2022-05-01-preview` for role definitions.

| Recording | Client | Recorded |
|---|---|---|
| [test_role_assignment_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml) | Azure CLI 2.72.0 | 16 May 2025 |
| [test_role_assignment_create_update.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml) | Azure CLI 2.51.0 | 23 August 2023 |
| [test_built_in_role_definition_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml) | Azure CLI 2.68.0 | 14 January 2025 |
| [test_custom_role_definition_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_custom_role_definition_scenario.yaml) | Azure CLI 2.68.0 | 10 January 2025 |
| [test_put_data_boundary.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_put_data_boundary.yaml), from the resource commands | Azure CLI 2.64.0 | 10 October 2024 |

An Unknown answer is Azure Double's `501 NotImplemented`. Its message gives the case and, where Learn publishes one, the error code Azure uses. The answer stays `501` until a recording shows Azure's status and body, as [ARM's checks](#check-access-once-at-arm) do for token outcomes without a published answer. When a recording and the specification differ, the recording decides.

### What released clients send

The tests use the Azure CLI 2.94.1 image that the [client endpoint probes](../client-endpoints.md#azure-cli) run. Its [requirements file](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/requirements.py3.Linux.txt#L25) installs `azure-mgmt-authorization` 5.0.0b2, and [line 53](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/requirements.py3.Linux.txt#L53) installs `azure-mgmt-managementgroups` 1.0.0. The stable `azure-mgmt-authorization` 4.0.0 sends its default version, `2022-04-01`, for the four `Microsoft.Authorization` types below, because its [profile](https://github.com/Azure/azure-sdk-for-python/blob/6f79e8e724499cb49d2d727765ff80e3078c823b/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/_authorization_management_client.py#L56-L104) maps none of them to another version.

| Resource type | Azure CLI 2.94.1 | `azure-mgmt-authorization` 4.0.0 | Specification at azure-rest-api-specs@fa06e2af |
|---|---|---|---|
| `Microsoft.Authorization/roleAssignments` | `2022-04-01` ([L1783](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L1783)) | `2022-04-01` | [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json) |
| `Microsoft.Authorization/roleDefinitions` | `2022-05-01-preview` ([L2152](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L2152)) | `2022-04-01` | [preview 2022-05-01-preview](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json), [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json) |
| `Microsoft.Authorization/permissions` | `2022-05-01-preview` ([L3397](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L3397)) | `2022-04-01` | The two role definitions files |
| `Microsoft.Authorization/denyAssignments` | `2024-07-01-preview` ([L1528](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py#L1528)) | `2022-04-01` | [preview 2024-07-01-preview](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2024-07-01-preview/authorization-DenyAssignmentCalls.json), [stable 2022-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-DenyAssignmentCalls.json) |
| `Microsoft.Management/managementGroups` | `2021-04-01` (`azure-mgmt-managementgroups` 1.0.0, [L45](https://github.com/Azure/azure-sdk-for-python/blob/ea11f0a8bf1d54376f535610a875cfde66d2e5b2/sdk/managementgroups/azure-mgmt-managementgroups/azure/mgmt/managementgroups/_configuration.py#L45)) | Not applicable | [stable 2021-04-01](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json) |

The CLI column comes from `azure-mgmt-authorization` 5.0.0b2 at [azure-sdk-for-python@2537ddc6](https://github.com/Azure/azure-sdk-for-python/blob/2537ddc67b0c3a1dc727a5263cc95b30dcbd4197/sdk/authorization/azure-mgmt-authorization/azure/mgmt/authorization/operations/_operations.py). The specification's readme tag [`package-2022-04-01`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L329-L350) holds the stable 2022-04-01 role assignments, role definitions and deny assignments files. The readme's default tag, [`package-2026-06-01-preview`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L198-L214) ([L29](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L29)), and [`package-2025-12-01-preview`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L216-L231) hold the stable 2022-04-01 role assignments file, the 2022-05-01-preview role definitions file and the 2024-07-01-preview deny assignments file, beside files for other Authorization features. Older combined tags, such as [`package-2024-09-01-preview`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L233-L248), hold the stable 2022-04-01 deny assignments file instead. Those are the versions Azure CLI 2.94.1 sends. A tag selects the files a code generator reads ([L200](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/readme.md#L200)), and Azure Double serves the versions in the table because released clients send them.

Azure Double serves each type at the versions in its row. ARM answers any other version with the route's unsupported-version answer before the handler runs, as [ARM's checks](#check-access-once-at-arm) define. The status and code Azure sends for an unserved `Microsoft.Authorization` or `Microsoft.Management` version are Unknown, so that answer is `501`.

### Scopes and IDs

A role assignment applies at its scope and at every scope below it ([Published: scope](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#scope)). Azure has four scope levels ([Published: scope levels](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview#scope-levels)), and recorded lists show a fifth above them, the root `/`.

| Scope | Format | Evidence |
|---|---|---|
| Root | `/` | Recorded: an `atScope()` list at a resource group returns an assignment at `/` ([test_role_assignment_scenario.yaml#L770-L786](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L770-L786)) |
| Management group | `/providers/Microsoft.Management/managementGroups/{groupId}` | Published ([scope format](https://learn.microsoft.com/en-us/azure/role-based-access-control/scope-overview#scope-format)); Recorded in the same list |
| Subscription | `/subscriptions/{subscriptionId}` | Published, Recorded |
| Resource group | `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}` | Published, Recorded |
| Resource | `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{providerName}/{resourceType}/{resourceName}` | Published; Recorded for a network security group ([L10175](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L10175)) |
| Data item below a resource | The resource ID followed by the item's path, such as `{vaultId}/secrets/{secretName}` | Published: Key Vault roles can be assigned on individual keys, secrets and certificates ([Key Vault RBAC guide](https://learn.microsoft.com/en-us/azure/key-vault/general/rbac-guide)). The path form is Inferred from the resource ID form. |

The [management groups overview](https://learn.microsoft.com/en-us/azure/governance/management-groups/overview) publishes the hierarchy rules: each tenant has one root management group whose ID is the tenant ID and whose display name is `Tenant root group`, a new subscription sits under the root group, a hierarchy holds up to six levels below the root, and a directory holds up to 10,000 groups.

This diagram shows the chain the authorization point walks for a request to read a Key Vault secret:

```mermaid
flowchart TD
    root["Root: /"] --> tenantRoot["Tenant root group: /providers/Microsoft.Management/managementGroups/{tenantId}"]
    tenantRoot --> group["Management group, up to six levels"]
    group --> subscription["Subscription"]
    subscription --> resourceGroup["Resource group"]
    resourceGroup --> vault["Vault: .../providers/Microsoft.KeyVault/vaults/{vaultName}"]
    vault --> secret["Secret: {vaultId}/secrets/{secretName}"]
```

A role assignment's ID is `{scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}`. Its name ["can be any valid GUID"](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json#L339) (Specified), and it's unique in the tenant: ["You can't create two role assignments with the same name, even in different Azure subscriptions"](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---arm-template-role-assignment-returns-badrequest-status) (Published).

A role definition's ID has a subscription form, `/subscriptions/{subscriptionId}/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}`, and a tenant form, `/providers/Microsoft.Authorization/roleDefinitions/{roleDefinitionId}` ([Specified: `RoleDefinitions_GetById`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L354-L368)). A read or list at a subscription scope, or below it, returns the subscription form ([Recorded: Reader by ID](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml#L18)). The form a list at management group scope returns is Unknown.

### Where the records live

Role assignments, custom role definitions, deny assignments and management groups are ARM's records: `azure-double-arm` defines them, checks them and serves their routes, each tenant's in its own collections. They refer to the users, groups and subscriptions that the [directory](../management.md#tenants) holds. A [tenant document](../management.md#tenants) is still the one seed for a tenant: the directory reads it, has ARM's crate check these four keys and the Policy keys through the contract, and publishes them with the tenant as one snapshot. Each key holds resources in the shape ARM returns:

| Key | Holds |
|---|---|
| `managementGroups` | Management groups under the root group. Each gives its parent in `properties.details.parent.id` and its subscriptions as `properties.children` entries of type `/subscriptions` ([Specified: `ManagementGroupChildType`](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L1353-L1367)). A subscription that no group lists sits under the root group. |
| `roleDefinitions` | Custom roles. Built-in roles come from the built-in list and aren't part of a document. |
| `roleAssignments` | Role assignments at any scope, including `/`. |
| `denyAssignments` | Deny assignments. |

The `azure-double tenant resource list`, `show`, `set` and `delete` commands ([management reference](../management-reference.md)) and the portal's [Directory](../portal.md#directory) page manage each of these collections by its GUID or group ID, with no new command. ARM offers the collections to those commands through the provider contract, so the directory needs no dependency on ARM's crate. Each record keeps a per-resource version. A request reads its tenant's snapshot once, so an evaluation never sees a new tenant with old assignments, or half of any change ([No locks](principles.md#p9-no-locks)). `azure-double tenant show` returns the whole document, ARM's keys included. The tenant's etag covers every key, so a change to an assignment changes it, and `tenant import --if-match` fails when any part changed since the read. ARM's routes and the management commands change the same collections through one validation, so a duplicate assignment, a role that doesn't exist or a custom role that breaks a limit fails on both paths, each in its own error format ([Don't repeat yourself (DRY)](principles.md#p14-dont-repeat-yourself-dry)).

### Role assignments

ARM serves these operations at `2022-04-01`. Line numbers point into the [stable 2022-04-01 role assignments file](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json).

| Operation | Request | Answer | Evidence |
|---|---|---|---|
| `RoleAssignments_Create` | `PUT {scope}/providers/Microsoft.Authorization/roleAssignments/{roleAssignmentName}` | `201` with the assignment | Specified (L319, L361); Recorded ([test_role_assignment_create_update.yaml#L132-L137](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L132-L137)) |
| `RoleAssignments_Get` | `GET` the same path | `200` with the assignment | Specified (L265) |
| `RoleAssignments_Delete` | `DELETE` the same path | `200` with the deleted assignment | Recorded ([test_role_assignment_scenario.yaml#L9480-L9514](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L9480-L9514)) |
| `RoleAssignments_Delete` of a name that holds no assignment | `DELETE` the same path | `204` | Inferred: the specification lists `204` (L427) beside `200`, and a recorded delete of an existing assignment answers `200` |
| `RoleAssignments_GetById`, `CreateById`, `DeleteById` | The same methods on `/{roleAssignmentId}` | As above | Specified (L49, L95, L149) |
| `RoleAssignments_ListForScope`, `ListForSubscription`, `ListForResourceGroup`, `ListForResource` | `GET {scope}/providers/Microsoft.Authorization/roleAssignments` | `200` with one page and no `nextLink` | Specified (L198, L444, L585, L497); Recorded: a list of 284 assignments in one page (L770-L786) |

The body holds `roleDefinitionId`, `principalId`, `principalType`, `scope`, `condition`, `conditionVersion`, `description` and `delegatedManagedIdentityResourceId`, and the read-only `createdOn`, `updatedOn`, `createdBy` and `updatedBy`. The `201` of a create carries `createdBy: null` and the caller's object ID in `updatedBy`, and a later answer carries the caller in both (Recorded at the lines above and in the delete body at [L9484](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L9484)). `principalType` is `User`, `Group`, `ServicePrincipal`, `ForeignGroup` or `Device` (Specified, L711).

The list filters work as follows. The specification's [`$filter` description](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleAssignmentsCalls.json#L220) and Learn's [list role assignments using the REST API](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-assignments-list-rest) define them.

| `$filter` | Returns | Evidence |
|---|---|---|
| `atScope()` | Assignments at the scope and above it, including each management group above and `/`, and none below | Specified, Published; Recorded at a resource group ([L786](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L786)) and at a subscription, without the group's assignments ([L11238](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L11238)) |
| `assignedTo('{objectId}')` | Assignments to a user or service principal and to every group that holds it, directly or through nested groups, at, above or below the scope | Published; Recorded: a group's assignment at a resource group, listed at the subscription ([L7260](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L7260)) |
| `atScope() and assignedTo('{objectId}')` | Both conditions | Published |
| `principalId eq '{objectId}'` | Assignments to that principal alone, at, above or below the scope | Specified, Published; Recorded ([L12674](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L12674)) |
| None | Assignments at, above and below the scope | Inferred: `atScope()` narrows the list to the scope and above, and `principalId eq` reaches below it, so the unfiltered list covers all three. `az role assignment list` without `--scope` or `--assignee` sends it ([custom.py#L692](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L692)), and no inspected recording shows its answer. Step 4 of the [build order](#build-it-with-the-factory) confirms it with a recording or answers `501`. |
| `assignedTo()` with a group's ID, `atScope()` with `principalId eq`, or any other filter | `501` | Unknown. Learn says `assignedTo()` takes only a user or service principal, and the CLI's [`_search_role_assignments`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L675-L712) notes that `atScope()` and `principalId eq` can't be combined. |

ARM refuses these writes:

| Case | Answer | Evidence |
|---|---|---|
| A `PUT` under a new name for a principal, role and scope that an assignment already holds | `409 RoleAssignmentExists`, "The role assignment already exists." The CLI treats it as success and returns the existing assignment ([custom.py#L327](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L327)). | Recorded ([L735-L768](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L735-L768)) |
| A `PUT` to an existing name with another principal, role, tenant or scope | `400 RoleAssignmentUpdateNotPermitted`, "Tenant ID, application ID, principal ID, and scope are not allowed to be updated." | Published ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---arm-template-role-assignment-returns-badrequest-status)) |
| A `PUT` without `principalType` for an object ID the directory doesn't hold | `PrincipalNotFound` with the published message; its status is Unknown, so `501` | Published ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---assigning-a-role-to-a-new-principal-sometimes-fails)) |
| A `PUT` with `principalType` for an object ID the directory doesn't hold | `501` | Unknown. Learn tells callers to set `principalType` so that a new principal that is still replicating doesn't fail with `PrincipalNotFound`. The directory holds a principal as soon as it's created, so an object ID it doesn't hold is one that never existed, and no inspected source shows Azure's answer for that. |
| A `PUT` whose `roleDefinitionId` no role holds, or whose name isn't a GUID | `501` | Unknown |
| A `PUT` of a custom role with data actions at management group scope | `501` | Published as a limit ([custom role limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-limits)); the answer is Unknown |
| A subscription's 5,001st assignment | `RoleAssignmentLimitExceeded`; its status is Unknown, so `501` | Published ([limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshoot-limits#symptom---no-more-role-assignments-can-be-created)) |
| A caller without `Microsoft.Authorization/roleAssignments/write` at the scope, with enforcement on | `403 AuthorizationFailed`, with a message that gives the caller, the action and the scope | Recorded for another action: ARM's gateway answers `az data-boundary create` with `403`, `AuthorizationFailed` and `x-ms-failure-cause: gateway` ([test_put_data_boundary.yaml#L22-L55](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/resource/tests/latest/recordings/test_put_data_boundary.yaml#L22-L55)). Inferred for role assignments: the gateway makes the check for every action before the resource provider runs. Published message ([troubleshooting](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---authorization-failed)). |

`az role assignment create --assignee <value>` resolves the value through Microsoft Graph ([`_resolve_object_id_and_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1855-L1887)). A user principal name goes to `users?$filter=userPrincipalName eq '{value}'` (Recorded for `az role assignment list --assignee`, which resolves its value the same way, at [L7214](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L7214)). Any value without a match goes to `servicePrincipals?$filter=servicePrincipalNames/any(c:c eq '{value}')`, and a GUID that matches neither goes to `directoryObjects/getByIds`. Azure Double's [Microsoft Graph routes](../services/graph/routes.md) serve both filters. Two other calls send `getByIds`: `az role assignment create --assignee-object-id` without `--assignee-principal-type`, which asks for the principal's type ([L319](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L319), [L1838-L1847](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L1838-L1847)), and `az role assignment list`, which fills in each principal's name ([L397-L406](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L397-L406)). The Graph routes don't serve `getByIds`, and step 5 of the build order adds it. Without it, both commands log the Graph failure and go on: the create sends no `principalType`, and the list leaves each principal's name out ([L407-L409](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L407-L409)).

### Role definitions

A role definition holds `roleName`, `description`, `type` (`BuiltInRole` or `CustomRole`), `assignableScopes`, and `permissions`: `actions`, `notActions`, `dataActions` and `notDataActions` ([Published: role definitions](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions)). At `2022-05-01-preview`, a permission also holds `condition` and `conditionVersion` ([Specified, L454-L459](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json#L454-L459)). Thirteen built-in roles in the record below carry one, most of them on permissions that grant `Microsoft.Authorization/roleAssignments/write` or `/delete` (Recorded). [Key Vault Data Access Administrator](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles/security#key-vault-data-access-administrator) is one: its condition lets it write or delete only assignments of eight Key Vault roles (Published). The stable `2022-04-01` permission has no `condition`, so an answer at that version leaves it out (Specified). The authorization point reads it at every version.

ARM serves `RoleDefinitions_Get`, `GetById`, `List`, `CreateOrUpdate` and `Delete` at both versions. `CreateOrUpdate` answers `201` ([Specified, L184](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/preview/2022-05-01-preview/authorization-RoleDefinitionsCalls.json#L184); [Recorded](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_custom_role_definition_scenario.yaml#L29-L61)). The list takes `roleName eq '{name}'`, matched without regard to letter case ([Recorded: `'reader'` finds Reader](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L75)). An unfiltered list returns every built-in role and each custom role assignable at the scope, in one page (Recorded: [639 roles at a subscription, three of them custom](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml#L159), and [683 at a resource group](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L1058)). The specification also describes `atScopeAndBelow()`, which searches ["below the given scope as well"](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L321), and the CLI sends only `roleName eq` ([custom.py#L275-L279](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/custom.py#L275-L279)). Which custom roles count as below a scope is Unknown, so `atScopeAndBelow()` and any other filter get `501`.

#### Built-in roles

Azure Double serves the built-in roles from one record for every service. The record comes from the newest list in the pinned recordings: the unfiltered role definitions list that `az role assignment create --role` sends at a resource group, at [L1058 of test_role_assignment_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_scenario.yaml#L1058), which Azure CLI 2.72.0 recorded on 16 May 2025. It holds 683 built-in roles with their fixed GUIDs and permissions. Two lists recorded 13 and 29 seconds later in the same session hold 680: they lack three roles created on 13 and 14 May 2025 and hold older permissions for six roles. That points to replicas at an earlier point of a rollout (Inferred). The L1058 list holds every role of those lists, and its permissions are as new or newer. The 14 January 2025 list at [L159 of test_built_in_role_definition_scenario.yaml](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_built_in_role_definition_scenario.yaml#L159) holds 636 built-in roles, two of which, Chamber Admin and Chamber User, the May list lacks. The GUIDs match Learn's [Azure built-in roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles), for example:

| Role | ID | Service |
|---|---|---|
| Owner | `8e3af657-a8ff-443c-a75c-2fe8c4bcb635` | Resource Manager |
| Contributor | `b24988ac-6180-42a0-ab88-20f7382dd24c` | Resource Manager |
| Reader | `acdd72a7-3385-48ef-bd42-f606fba81ae7` | Resource Manager |
| User Access Administrator | `18d7d88d-d35e-4fb5-a5c3-7773c20a72d9` | Resource Manager |
| Role Based Access Control Administrator | `f58310d9-a9f6-439a-9e8d-f62e7b41a168` | Resource Manager |
| Key Vault Administrator | `00482a5a-887f-4fb3-b363-3b7fe8e74483` | Azure Key Vault |
| Key Vault Secrets Officer | `b86a8fe4-44ce-4948-aee5-eccb2c155cd7` | Azure Key Vault |
| Key Vault Secrets User | `4633458b-17de-408a-b874-0445c86b69e6` | Azure Key Vault |
| Key Vault Reader | `21090545-7ca7-4776-b22c-e363652d74d2` | Azure Key Vault |
| App Configuration Data Owner | `5ae67dd6-50cb-40e7-96ff-dc2bfa4b606b` | Azure App Configuration |
| App Configuration Data Reader | `516239f1-63e1-4d78-a4de-a74fb236a071` | Azure App Configuration |
| Storage Blob Data Owner | `b7e6dc6d-f1e8-4753-8033-0f276bb0955b` | Azure Storage |
| Storage Blob Data Contributor | `ba92f5b4-2d11-453d-a403-e96b0029c9fe` | Azure Storage |
| Storage Blob Data Reader | `2a2b9908-6ea1-4ae2-8e65-a410df84e7d1` | Azure Storage |

`cargo xtask built-in-roles <recording> --line <line>` generates the record. It reads a recording a person downloads, keeps the `BuiltInRole` entries of the list answered at that line, and writes them to one data file with the recording's URL at its commit, the client from `User-Agent`, the `date` header and the SHA-256 of the answer body. It prints each role it adds, removes or changes. A test checks that the file parses, that each entry is a `BuiltInRole` whose GUID no other entry uses, and that the file holds each role in the table above.

The recording is part of the Azure CLI repository, which the [MIT License](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/LICENSE) covers, copyright Microsoft Corporation. The license asks that copies keep its copyright and permission notice. Step 3 of the build order adds the license text, unchanged from that commit, as `xtask/src/notices/azure-cli-LICENSE.txt`. `cargo xtask notices` writes it into `THIRD-PARTY-NOTICES.txt` and `portal/dist/notices.txt` after musl's copyright file, under a line that says the built-in role definitions come from the Azure CLI's recorded tests. musl's text reaches the notices the same way, since neither is a crate ([release notices](../dependency-policy.md#release-notices)), and `cargo xtask ci` fails when the committed notices lack it. The record and its attribution are a [decision for review](#decisions-for-review).

A service registers its roles by the actions it asks, with no copy of its own. Its routes declare the namespaces they serve, such as `Microsoft.KeyVault` ([type table](#learn-which-provider-serves-a-type)), and its roles are the built-in roles whose actions or data actions start with one of those namespaces. Owner, Contributor, Reader, User Access Administrator and Role Based Access Control Administrator belong to Resource Manager. A test fails when a provider asks for an action or data action that no built-in role grants, so a new route can't ship without a role that reaches it.

The full list also serves templates and scripts that assign a built-in role for a service Azure Double doesn't emulate, such as AcrPull for a managed identity: the assignment is stored and listed, and nothing checks its actions. Each emulated service's catalog entry shows its built-in roles from the same file ([service catalog](portal-service-catalog.md#what-a-person-sees)).

A built-in role is read-only. A write to a built-in role's ID gets `501`, since its answer is Unknown.

A refresh runs the same task on a newer public recording and replaces the whole record, so the record never mixes two lists. A refresh is due when the per-action test fails for a new route, or when a scenario needs a role Azure added later. A role the newer list lacks leaves the record, as Chamber Admin and Chamber User left Azure's list between the January and May 2025 recordings. An assignment of a role the record lacks stays stored and listed, grants nothing, and `azure-double directory check` reports it with the role's ID. What Azure does with such an assignment is Unknown.

#### Custom roles

A custom role follows the [published limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-limits):

- `assignableScopes` holds no `/` and no wildcard, and at most one management group. ARM doesn't check that the management group exists.
- A custom role with `dataActions` can't be assigned at management group scope, though it can be assigned at a subscription in that group.
- An action string holds at most one wildcard.
- A custom role `PUT` whose permission carries a `condition` gets `501`, since whether Azure accepts one in a custom role is Unknown.
- A tenant holds up to 5,000 custom roles. The next one gets `RoleDefinitionLimitExceeded` ([limits](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshoot-limits#symptom---no-more-role-definitions-can-be-created)). Its status is Unknown, so Azure Double answers `501`.

A custom role is available for assignment at each of its `assignableScopes` and every scope below them ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#assignablescopes)). Deleting a custom role that an assignment still uses fails with `RoleDefinitionHasAssignments` and the message `There are existing role assignments referencing role` ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---unable-to-delete-a-custom-role)). Its status is Unknown, so Azure Double answers `501` with that code. Another refusal whose message Learn doesn't publish, such as an assignable scope that breaks a limit, also gets `501`.

### Deny assignments

A deny assignment blocks actions for its principals at its scope, and it wins over every role assignment ([Published: evaluation](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource)). It holds `permissions` with the same four lists as a role, `principals`, `excludePrincipals`, `doNotApplyToChildScopes` and `isSystemProtected` ([Published: properties](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#deny-assignment-properties)). The principal `00000000-0000-0000-0000-000000000000` of type `SystemDefined` stands for every principal ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#the-all-principals-principal)).

ARM serves the deny assignment reads at `2022-04-01` and `2024-07-01-preview`: `DenyAssignments_Get`, `GetById`, `List`, `ListForResourceGroup`, `ListForResource` and `ListForScope`, with the filters `atScope()`, `denyAssignmentName eq`, `principalId eq` and `gdprExportPrincipalId eq` ([Specified, L529-L535](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-DenyAssignmentCalls.json#L529-L535)).

Deny assignments come only from a tenant document or the `tenant resource` commands. Learn says that for generally available scenarios ["Azure creates and manages deny assignments"](https://learn.microsoft.com/en-us/azure/role-based-access-control/deny-assignments#how-deny-assignments-are-created). The `2024-07-01-preview` file adds `DenyAssignments_CreateOrUpdate` and `Delete`, but no inspected recording shows their answers, so ARM answers them with `501`.

### Management groups

ARM serves these reads at `2021-04-01`: `ManagementGroups_List` ([L56](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L56)), `ManagementGroups_Get` with `$expand=children` and `$recurse` ([L98](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L98)), `ManagementGroupSubscriptions_GetSubscription` ([L437](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L437)) and `ManagementGroupSubscriptions_GetSubscriptionsUnderManagementGroup` ([L479](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L479)) (Specified). Every tenant has its root group, with no document entry needed. The other `$expand` values and `$filter` get `501` until a recording shows their answers. `ManagementGroups_CreateOrUpdate` and `Delete` are long-running ([L207](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L207), [L301](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/management/resource-manager/Microsoft.Management/ManagementGroups/stable/2021-04-01/management.json#L301)), and step 10 of the build order serves them once a recording of the CLI's management group commands shows their polling answers.

A management group's scope is above every subscription it holds, so an assignment there reaches each subscription, resource group, resource and data item below it.

### How the authorization point decides

Learn publishes the order of the evaluation ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource)): deny assignments first, then the caller's role assignments, then `Actions` minus `NotActions`, or `DataActions` minus `NotDataActions`, then conditions. Azure RBAC is additive, so the caller's access is the union of its assignments ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#multiple-role-assignments)).

A role-based authorizer in `azure-double-arm` wraps `Standard` and runs when the provider's verdict accepts the request. A refusal from the provider's checks stays the provider's answer. The authorizer reads the tenant that issued the caller's token, which [ARM's checks](#check-access-once-at-arm) make the subscription's home tenant.

Azure Double has accept-all hooks at the authorization point, [`Principal::accept_all`, `Reason::AcceptAll` and `Gate::overridden`](../../crates/azure-double-provider/src/authorization.rs), with no option that turns them on. This design doesn't add one. Any future override acts at the same single authorization point, ahead of the role-based authorizer, and is out of this design's scope.

This flowchart shows the decision for one request:

```mermaid
flowchart TD
    verdict{"Provider verdict"} -->|Refused| refusal["Provider's refusal"]
    verdict -->|Accepted| governed{"Does Azure RBAC govern this request?"}
    governed -->|No| allowService["Allow: the service's own model decided"]
    governed -->|Yes| identities["Caller's object ID plus every group that holds it"]
    identities --> deny{"A deny assignment on the chain matches a principal and the action?"}
    deny -->|Yes| denied["Deny with the service's 403"]
    deny -->|No| grant{"An assignment on the chain grants the action, and each condition on that grant holds?"}
    grant -->|Yes| allow["Allow"]
    grant -->|No| denied
```

The steps in words:

1. **Governed or not.** The provider says whether Azure RBAC governs the request. It does for every route that declares `access` at ARM, and for a data action whose service uses Azure RBAC. It doesn't for Microsoft Graph and the sign-in authority, whose access Microsoft Entra roles and app permissions decide ([Published: Azure roles and Microsoft Entra roles](https://learn.microsoft.com/en-us/azure/role-based-access-control/rbac-and-directory-admin-roles#differences-between-azure-roles-and-microsoft-entra-roles)). It doesn't for a Key Vault vault with `enableRbacAuthorization` set to `false`, whose access policies decide its data plane, as Key Vault's `grants` do on main.
2. **Identities.** The caller's object ID and its groups, from `Tenant::transitive_groups`, the same walk Microsoft Graph's `transitiveMemberOf` uses ([Don't repeat yourself](principles.md#p14-dont-repeat-yourself-dry)). Azure reads the groups from the token, which ["includes the user's group memberships (including transitive group memberships)"](https://learn.microsoft.com/en-us/azure/role-based-access-control/overview#how-azure-rbac-determines-if-a-user-has-access-to-a-resource). The two agree until membership changes after the token is issued.
3. **Chain.** The scope and every scope above it: the data item, the resource and any parent resource, the resource group, the subscription, each management group up to the root group, and `/`.
4. **Deny assignments.** A deny assignment applies when it sits on the chain, its `doNotApplyToChildScopes` doesn't stop it below its own scope, one of its principals is an identity from step 2 or the all-principals ID, and no identity from step 2 is in `excludePrincipals`. If one applies and its permissions match the action, the request is denied.
5. **Role assignments.** An assignment applies when it sits on the chain and its principal is an identity from step 2. Its role grants an action through any of its permissions: a control-plane action through that permission's `actions` minus its `notActions`, and a data action through its `dataActions` minus its `notDataActions`. Each permission holds its own four lists and its own `condition` (Specified, as above). A control-plane grant never reaches a data action ([Published: control and data actions](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#control-and-data-actions)), and `notActions` only narrows its own role, so another assignment can still grant the action ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-definitions#differences-between-notactions-and-deny-assignments)).
6. **Conditions.** A granting permission with a `condition` grants only when that condition holds, and a granting assignment with a condition grants only when its condition holds, as [Conditions](#conditions) describes.

Matching ignores letter case, since ["Permission strings are case-insensitive"](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#custom-role-properties) (Published). A `*` ["extends a permission to everything that matches the action string"](https://learn.microsoft.com/en-us/azure/role-based-access-control/custom-roles#wildcard-permissions) (Published), and it matches any run of characters, including `/`. That last part is Inferred: Reader's `*/read` grants actions such as `Microsoft.KeyVault/vaults/read`, whose part before `/read` holds slashes.

The provider gives the action in Azure's vocabulary: ARM's `access` action, such as `Microsoft.Resources/subscriptions/resourceGroups/write`, or a data action, such as `Microsoft.KeyVault/vaults/secrets/getSecret/action` ([Published: Key Vault data actions](https://learn.microsoft.com/en-us/azure/role-based-access-control/permissions/security)). `Ask::action` documents that the role-based authorizer defines this vocabulary, and this design does. `Ask` gains one member, the role check: `None` where Azure RBAC doesn't govern the request, or the service's answer for a role denial and the attributes a condition may read. A denial at ARM is `403 AuthorizationFailed`, built in one place for every ARM route. A data-plane service gives its own body, and Key Vault's is Unknown until step 8 of the build order records it.

### Conditions

Azure supports conditions on ["role assignments that have blob storage or queue storage data actions"](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-overview#where-can-conditions-be-added), and on role assignment writes and deletes, which constrain who a delegated administrator may assign ([Published: delegation conditions](https://learn.microsoft.com/en-us/azure/role-based-access-control/delegate-role-assignments-overview#ways-to-constrain-role-assignments)). A condition uses the version 2.0 language: `ActionMatches`, `SubOperationMatches`, attributes such as `@Resource[...]` and `@Request[...]`, the function operators, and the cross-product operators ([Published: condition format](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-format#condition-format)).

- ARM stores a condition and its `conditionVersion` as sent when the condition parses. A recorded `PUT` stores a Storage container condition on a Reader assignment, a role without Storage data actions ([Recorded, L106-L137](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/tests/latest/recordings/test_role_assignment_create_update.yaml#L106-L137)). A condition that doesn't parse gets `501`, since Azure's refusal is Unknown.
- The authorization point evaluates a condition [as Learn describes](https://learn.microsoft.com/en-us/azure/role-based-access-control/conditions-format#how-a-condition-is-evaluated) for the delegation actions `Microsoft.Authorization/roleAssignments/write` and `/delete`, and for blob and queue data actions once Storage serves those routes. The provider supplies the `@Resource` and `@Request` attributes it serves, and `UtcNow` comes from the [service clock](../providers.md#read-the-service-time), an input the test controls ([Tests control every input](principles.md#p7-tests-control-every-input)).
- A permission `condition` in a built-in role uses the same language and the same evaluator. Key Vault Data Access Administrator's condition reads the role of the assignment being written from `@Request` and of the one being deleted from `@Resource`, and holds for every other action, so its reads pass (Recorded at L1058). Until step 12 of the build order adds the evaluator, a permission with a `condition` grants nothing. That role holds one permission, so before step 12 it grants no action at all, its reads included. That refuses requests Azure allows, which a client sees as a `403` and a test sees as a gap, and it never allows a write Azure refuses. The effective access answer shows that permission as "condition not evaluated".
- Anywhere else, and for an attribute the provider doesn't supply, such as a principal's custom security attributes, the assignment grants nothing for that request. Azure's answer there is Unknown, and granting access through an unevaluated condition would be a success Azure might refuse ([Support only proven behavior](principles.md#p3-support-only-proven-behavior)). The effective access answer shows the assignment as "condition not evaluated".

### Enforcement and compatibility

Enforcement ships behind the feature flag `role-based-access`, off by default, while the Azure RBAC steps of the [build order](#build-it-with-the-factory) land. With the flag off, ARM still serves every `Microsoft.Authorization` and management group route, so scripts and templates that write role assignments succeed, and the authorizer is `Standard`. With the flag on, the role-based authorizer decides. Step 14 turns the flag on by default. While the flag remains, `azure-double flag set --name role-based-access --on false` turns enforcement off in a running instance until it stops, and `azure-double flag list` shows the flag's `remove_by` version ([Feature flags](../management.md#feature-flags)). The release numbered `remove_by` has no flag, and enforcement is always on from that release. The [lifetime rule](feature-flags.md#the-lifetime-rule) bounds that window, and [`cargo xtask flags`](../xtask.md#cargo-xtask-flags) fails when a declaration breaks it ([xtask/src/flags.rs](../../xtask/src/flags.rs), declaration in [crates/azure-double-flags](../../crates/azure-double-flags/src/lib.rs)):

- `remove_by` is at most `on_by_default` with its minor version raised by two and its patch set to `0`. A flag on by default at `0.4.0` or `0.4.3` is gone by `0.6.0` at the latest.
- A `remove_by` earlier than that cap ends the window sooner.
- A major release ends the window. A flag on by default at `0.9.0` has the cap `0.11.0`, so the flag check fails at `1.0.0`, and that release has no flag.

Two minor versions is the longest a tenant document can run with enforcement off after step 14, and the window can be shorter. Step 14 sets `remove_by` to the cap.

The reasons, against the principles:

- **On by default in the end.** A double that allows what Azure refuses hides the bug a test exists to find ([Support only proven behavior](principles.md#p3-support-only-proven-behavior)), and a person who knows Azure expects a caller without a role to get `403` ([Least astonishment](principles.md#p15-least-astonishment)).
- **A flag first.** The flag lets steps land and be tested one at a time. After step 14, it lets a person turn enforcement off while adding assignments to a tenant document, within the bound above.
- **No implicit grant.** A tenant document without `roleAssignments` gives no one a role. An implicit Owner for each principal would let a test pass that fails in Azure, where a new principal has no access until someone assigns it a role. `azure-double directory check`, `tenant import` and `start --seed` report each subscription that no assignment reaches, with what to add and how, as [Upgrade a tenant document](#upgrade-a-tenant-document) describes ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)).

Existing clients keep working this way:

- **Repository tenants.** The change that turns the flag on by default adds Owner on its subscription for the service principal in each tenant document in the repository, including the README's Usage tenant and the samples, and updates the tests that rely on unrestricted callers. `azure-double init` writes the same Owner assignment, for the application's service principal on `Contoso Test`, into each new seed ([Create a seed](../cli.md#create-a-seed-for-the-azure-cli)).
- **Default identities.** The [default environment](#start-a-focused-test), which isn't built, gives its administrator, contributor and reader identities Owner, Contributor and Reader on the default subscription. Each provider's default resource adds the data roles those identities need, such as Key Vault Secrets Officer on the default vault. These assignments are data in the environment's seed, so a test reads and changes them like any other.
- **The portal.** The portal has no signed-in user. It reads and writes through the management API, the operator channel on the loopback address ([Who can call it](../management.md#who-can-call-it)), which Azure RBAC doesn't govern, so it keeps working with enforcement on and needs no assignment.

Azure Double applies a role or membership change to the next request. Azure can take up to 10 minutes to apply a change ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---role-assignment-changes-are-not-being-detected)), and a test controls no such delay ([Tests control every input](principles.md#p7-tests-control-every-input)).

#### Upgrade a tenant document

A tenant document written before step 14 has no `roleAssignments`. With enforcement on, no principal it holds has a role, so each request to its subscriptions gets `403 AuthorizationFailed`. `azure-double directory check`, `tenant import` and `start --seed` find each subscription that no assignment reaches, at its scope or above it, and give one warning for it:

- It names the subscription by its path in the document, such as `subscriptions[0]`, with its ID and display name, and says that with `role-based-access` on, each request to it gets `403 AuthorizationFailed`.
- It gives the `roleAssignments` entry to add: Owner (`8e3af657-a8ff-443c-a75c-2fe8c4bcb635`) at the subscription's scope. Owner allows every Resource Manager action in the subscription, as the principal had before enforcement. A data action still needs the service's data role, as in Azure ([Built-in roles](#built-in-roles)).
- It names both ways to add the entry: edit the document and import it again, or send the entry to a running instance with `azure-double tenant resource set --collection roleAssignments`.
- While the flag remains, it names `azure-double flag set --name role-based-access --on false` and the flag's `remove_by` version.

`directory check` reports the warnings in a `warnings` array, with the same `path`, `message` and `doc` fields as its `errors`, and still exits `0`. `tenant import` adds the same array to its reply, and `start --seed` prints each warning before the listeners start. Both store the tenant: the document is valid, and a test can mean to check the `403`. Step 14 migrates every tenant document in the repository to explicit Owner assignments, so the repository's own fixtures never run this transition. Step 14's upgrade case exists to cover it.

### Effective access and where it comes from

One management operation answers "what can this identity do here, and why":

```console
azure-double access check --tenant <tenantId> --principal <objectId> --scope <scope> [--action <action>]
```

It runs the same evaluation as the authorization point and lists each assignment that applies:

| Field | Meaning |
|---|---|
| `assignment` | The role assignment's ID. |
| `role` | The role's name and ID. |
| `scope` | Where the assignment is, with `This resource` when it's the scope asked about and `Inherited` otherwise, the labels the Azure portal uses ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/role-assignments-list-portal#list-role-assignments-at-a-scope)). |
| `through` | `Direct`, or the chain of groups from the principal to the group the assignment is for. |
| `condition` | `None`, `Met`, `Not met` or `Not evaluated`, the last when the request has no action or the condition can't be evaluated. |

The answer also lists each deny assignment that applies. With `--action`, it gives `Allowed` or `Denied` and the reason: the granting assignment, the deny assignment, an exclusion by `notActions` or `notDataActions`, a condition, or no role that grants the action. It states whether enforcement is on, from the flag, so a person can tell what the answer would change. The operation reads assignments at the scope and above it, as the portal's Check access does ([Published](https://learn.microsoft.com/en-us/azure/role-based-access-control/check-access#step-3-check-access-for-a-user)). `azure-double access check` without `--scope` lists every assignment for the principal, direct or through a group, at any scope.

ARM's `permissions` list gives the caller's own effective permissions at a resource group or resource ([Specified, L37 and L79](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/authorization/resource-manager/Microsoft.Authorization/Authorization/stable/2022-04-01/authorization-RoleDefinitionsCalls.json#L37)). How Azure groups its entries is Unknown, so ARM answers it with `501` until a recording shows it.

### Portal, command line and Activity Log

The portal follows the [portal extensions design](portal-extensions.md#what-a-provider-adds) and [Beautiful, accessible interface](principles.md#p12-beautiful-accessible-interface):

- **Access control (IAM).** A tab for every resource, and the same view on each subscription, resource group and management group, with the Azure portal's four parts: Check access, Role assignments, Roles and Deny assignments. Role assignments shows `This resource` or `Inherited` for each row, and Add role assignment picks a role, members and, for a role with blob or queue data actions, a condition.
- **Roles.** A page listing built-in and custom roles, filtered by service and type, with each role's permissions and assignments. Custom roles can be created, cloned, edited and deleted there.
- **Management groups.** A page with the hierarchy as a tree, and the subscriptions under each group.
- **Service catalog.** Each service lists its built-in roles, from the same file ARM serves.

Each part uses the management operations above, so the portal, the command line and automation see the same state ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)).

The Azure CLI and the SDKs use ARM: `az role assignment create`, `list` and `delete`, `az role definition list`, `create`, `update` and `delete`, and `az account management-group list` and `show`.

A role assignment `PUT` or `DELETE` through ARM at subscription, resource group or resource scope becomes a `Microsoft.Authorization/roleAssignments/write` or `/delete` event through the existing projection, as the [Activity Log coverage](../providers/monitor/README.md) records. A write at management group scope or at `/` makes no event, because the projection reads subscription paths only. A write through the management API makes no event either, since it isn't an ARM request. In Azure, a portal write appears in the Activity Log, so the coverage matrix lists that difference. Step 7 of the build order records the allowed caller in the request log and fills the event's `caller` and `authorization` fields, which the [Activity Log event schema](https://learn.microsoft.com/en-us/azure/azure-monitor/platform/activity-log-schema) defines.

## Azure Policy

The test it serves: a team checks that its Policy `deny` rules, such as an allowed-locations rule, refuse a noncompliant template on the developer's machine before the template reaches Azure. Azure Policy's routes and records live in `azure-double-arm` beside Azure RBAC's. `policyDefinitions` holds custom definitions, and `policyAssignments` holds assignments at management group, subscription and resource group scope. A tenant document seeds both, as [Where the records live](#where-the-records-live) describes. ARM serves [Policy Definitions](https://learn.microsoft.com/en-us/rest/api/policy-authorization/policy-definitions) and [Policy Assignments](https://learn.microsoft.com/en-us/rest/api/policy-authorization/policy-assignments) at the versions released clients send. Built-in definitions aren't served, and the [coverage page](../services.md) marks them ❌.

On a create or update, after [ARM's other checks](#check-access-once-at-arm) pass, ARM evaluates the [`deny` effect](https://learn.microsoft.com/en-us/azure/governance/policy/concepts/effect-deny) of every assignment that applies at the request's scope. A rule reads the request's top-level [fields](https://learn.microsoft.com/en-us/azure/governance/policy/concepts/definition-structure-policy-rule#fields): `name`, `type`, `location` and `tags`. A match answers `403` with the [`RequestDisallowedByPolicy`](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/error-policy-requestdisallowedbypolicy) error, naming the assignment and definition, before the handler runs. ARM doesn't evaluate aliases, the other effects, such as `audit`, `modify` and `deployIfNotExists`, or compliance results. The coverage page marks each one ❌ until a step adds it.

## The crate boundary

`cargo xtask lint` keeps ARM's crate and the providers' crates apart once the manifest step adds the rule. Only the server, `azure-double`, may depend on `azure-double-arm`. `azure-double-arm` may depend on the contract and on shared crates such as `azure-double-directory`, but not on a provider's crate, one whose routes declare a resource type on the Resource Manager host. The two reach each other only through the contract, so adding a provider changes no ARM code. The [boundary check](#how-to-check-the-boundary) exercises the rule.

## How to check the boundary

Register a test type with routes the client can exercise, without editing the server or ARM code. Block all outbound network traffic and use the unmodified Python `ResourceManagementClient` from [`azure-mgmt-resource` 26.0.0](../client-endpoints.md#python) to create, read, update, list and delete a resource. Use documented client settings to reach the local HTTPS endpoint with certificate validation enabled. Send a request to a registered route with an unsupported API version and assert that ARM returns the unsupported-version error without calling the provider.

Seed two readable resources and configure one result per page. Follow the first page's local `nextLink` and assert that the second request returns the other ID and that both IDs appear exactly once across the two pages. Revoke read access before retrying the continuation and assert that ARM denies it without calling the handler. Hold an asynchronous delete pending and verify that acceptance and polling while held don't report terminal success. Release the delete, poll to terminal success, then read the resource and assert that it returns `404`.

Repeat a write without the required role, then with the role but a denied location. Assert the distinct ARM error in each case, no handler call and unchanged provider state. Repeat both through a deployment and assert the same distinct errors, a failed deployment lifecycle result, no handler call and unchanged provider state.

Start each provider in a fresh environment. Use a released data-plane client to read its default resource without an import or an ARM call. Verify that a reader can't update the resource through ARM.

Change a resource and its permissions, export the environment, and import it into a separate instance. Check that both clients see the same IDs, values and access decisions as before export. Verify that setup sends no ARM requests, that a deleted resource stays absent and that an invalid snapshot leaves the restored state intact.

Add the test type's manifest and assert that `az provider show` lists its namespace, type, locations and API versions, still with no ARM edit. Give a manifest a type that no route serves, and assert that startup refuses it and names the provider. In a subscription other than the default one whose `registeredProviders` list leaves out the test type's namespace, assert that a `PUT` to the test type gets `MissingSubscriptionRegistration` until `az provider register` registers its namespace. Create the denied-location policy with `az policy definition create` and assign it at a resource group with `az policy assignment create`. Assert that a vault `PUT` in another location gets `403 RequestDisallowedByPolicy` naming the assignment, with no handler call, and that a vault in an allowed location is created.

## Build it with the factory

The type table, in-process dispatch and ARM's checks are built: [resource_types.rs](../../crates/azure-double-provider/src/registry/resource_types.rs), [the server's dispatch](../../crates/azure-double/src/server/resource_manager.rs) and [admission.rs](../../crates/azure-double-arm/src/admission.rs), with the Key Vault, Storage, Event Hubs and Service Bus routes behind them. Each step below has one purpose and lands on its own, in order. The manifest contract comes first, because every later step reads it. The rest are factory builds of the `arm` service, one at a time. Behavior tests come first and send real HTTP from released clients: the Azure CLI and `azure-mgmt-resource` at the versions the [client endpoints](../client-endpoints.md) page records, and, for Azure RBAC, the Azure CLI 2.94.1 image, `azure-mgmt-authorization` 5.0.0b2 and 4.0.0, and `azure-mgmt-managementgroups` 1.0.0. When a build exposes a gap in the factory, its fix goes in a separate pull request labeled `factory`, with a behavior test, and work on the next ARM step continues meanwhile.

1. **Manifest contract.** Add the manifest types and `Declaration::manifest` to `azure-double-provider`, ARM's startup merge with its refusals, the dependency rule in `cargo xtask lint`, and the example provider's manifest.
2. **Providers.** Serve the provider list, get, register and unregister from the manifests, `registeredProviders` in tenant documents, and `MissingSubscriptionRegistration` for a namespace that isn't [registered](#registration). A subscription without `registeredProviders` has every enabled provider's namespace registered, and a provider without a manifest isn't checked. Tests: `az provider list`, `show` and `register`, `providers` through `ResourceManagementClient` from `azure-mgmt-resource`, a write after `az provider unregister` that gets `MissingSubscriptionRegistration`, the same namespace still `NotRegistered` in `az provider show` and its write still refused after `tenant show` and `tenant import` of the shown document, and an existing tenant document whose Key Vault and Storage writes still succeed. Add `registeredProviders` to the subscription properties that [Manage Azure Double](../management.md#tenants) lists.
3. **Built-in roles and role definition reads.** Add `cargo xtask built-in-roles`, generate the built-in data file from the L1058 list with it, and add the Azure CLI license to the notices. Serve `RoleDefinitions_Get`, `GetById` and `List` with `roleName eq` at both versions. Tests: `az role definition list`, `az role definition list --name reader` and `az role definition list --name Reader --scope <resource group>`, and `role_definitions.get` through `azure-mgmt-authorization` 4.0.0. The record test checks the data file as [Built-in roles](#built-in-roles) describes, and `cargo xtask ci` fails when `THIRD-PARTY-NOTICES.txt` lacks the Azure CLI license.
4. **Role assignments.** Add the `roleAssignments` collection and tenant document key, and serve create, get, delete, the by-ID forms and the lists with each filter and refusal in the tables above, without enforcement. Tests: `az role assignment create` with `--assignee-object-id` and `--assignee-principal-type` at subscription, resource group and resource scope, the same assignment again under a new name, `az role assignment list` with `--scope`, `--assignee`, `--include-inherited` and `--include-groups`, `az role assignment delete`, and `role_assignments.create` through `azure-mgmt-authorization` 5.0.0b2, which raises `ResourceExistsError` for the `409`. Each write appears in `azure-double monitor activity-log list`.
5. **Principal lookup.** Serve Microsoft Graph's `directoryObjects/getByIds`. Tests: `az role assignment create --assignee-object-id <objectId>` without `--assignee-principal-type`, whose stored assignment carries the principal's type and whose output has no Graph warning; `az role assignment create --assignee <objectId>` for a user, whose object ID no filter matches; and `az role assignment list`, which shows each principal's display name.
6. **Enforcement at ARM.** Add the `role-based-access` flag, the role-based authorizer, the role check on `Ask`, `403 AuthorizationFailed` and `azure-double access check`. Enforce on the resource group routes and the routes that declare `access`. Tests, with the flag on: a service principal with Reader on a resource group reads it and gets `403` updating it; Contributor on the subscription updates it; an assignment to a group that holds the principal through another group applies; a Contributor's `az role assignment create` gets `403`; and a principal with Key Vault Data Access Administrator on a vault gets `403` from `az role assignment create --role 4633458b-17de-408a-b874-0445c86b69e6 --assignee-object-id <objectId> --assignee-principal-type ServicePrincipal --scope <vault>`, since its one permission carries a `condition` that nothing evaluates.
7. **Caller in the Activity Log.** Record the allowed principal in the request log, and fill `caller` and `authorization` in Activity Log events. Tests: an `az role assignment create` event carries the caller in `caller` and the action and scope in `authorization`.
8. **Key Vault data actions.** Key Vault asks with its data actions for a vault with `enableRbacAuthorization` set to `true`, and keeps `grants` for a vault in the access-policy model. Record the RBAC denial body from a public recorded session first. Tests: `az keyvault secret set` and `show` with Key Vault Secrets Officer and Key Vault Secrets User at the vault and at one secret, the `403` without a role, and `SecretClient` from `azure-keyvault-secrets`.
9. **Custom roles.** Serve `RoleDefinitions_CreateOrUpdate` and `Delete` with the published limits. Tests: `az role definition create`, `update` and `delete`, and an assignment of the custom role that grants and excludes the actions its lists say.
10. **Management groups.** Add the `managementGroups` collection and key, the root group, the reads, and inheritance from management groups and `/`. Tests: `az account management-group list` and `show`, `az role assignment create --scope /providers/Microsoft.Management/managementGroups/<groupId>`, an `atScope()` list at a resource group that returns the group's and the root's assignments, and access inherited from the group.
11. **Deny assignments.** Add the `denyAssignments` collection and key, the reads at both versions, and deny evaluation. Tests: `deny_assignments.list_for_scope` through `azure-mgmt-authorization` 5.0.0b2, and a seeded deny assignment that refuses an Owner, with its exclusions and `doNotApplyToChildScopes`.
12. **Conditions.** Add the version 2.0 parser and evaluator, for the delegation conditions on assignments and for the conditions on built-in roles' permissions. Tests: `az role assignment create --condition <condition> --condition-version 2.0`, which stores the condition as sent; a Role Based Access Control Administrator whose condition allows only Reader gets `403` assigning Owner; the Key Vault Data Access Administrator of step 6 assigns Key Vault Secrets User on its vault, lists the vault's assignments, and gets `403` assigning Owner (`8e3af657-a8ff-443c-a75c-2fe8c4bcb635`); and `access check` shows `Not evaluated` elsewhere. Blob and queue conditions land with Storage's data routes.
13. **Portal.** Add the Access control (IAM) tab, the Roles and Management groups pages, and the catalog's role lists, with browser tests for each part, keyboard use and the accessibility checks the portal runs.
14. **On by default.** Turn `role-based-access` on by default, with `remove_by` at the cap, add Owner assignments to every repository tenant document and to the seed `azure-double init` writes, and add the warning that [Upgrade a tenant document](#upgrade-a-tenant-document) describes. Move Azure RBAC in [Azure services](../services.md) from not emulated to its coverage page, and update the Key Vault and Resource Manager coverage rows. Tests: the README's Usage block and the samples workflow pass with enforcement on. The upgrade case starts from a fixture that stays unmigrated: a seed in the form `azure-double init` writes before this step, with no `roleAssignments`. `azure-double directory check` exits `0` with one warning that names `subscriptions[0]`, the Owner entry with the object ID of the application's service principal, and both ways to add it. `tenant import` stores the tenant with the same warning, and `az group create`, signed in as that service principal, gets `403 AuthorizationFailed`. After the test adds the entry the warning gives and imports the document again with `--if-match`, `directory check` reports no warning and the same `az group create` succeeds.
15. **Azure Policy.** Definitions and assignments, then the `deny` check. Tests: the denied-location case in [How to check the boundary](#how-to-check-the-boundary).
16. **Deployment record.** Serve deployment `PUT`, `GET`, `DELETE` and list at resource group scope, with `operationStatuses` polling and registration of the namespaces the template uses.
17. **Template engine.** Evaluate `parameters()`, `resourceId()` and `reference()`, build the graph, and dispatch independent resources concurrently through `dispatch`. A Bicep or ARM template then deploys a vault through the same checks as a direct request.
18. **Operations list.** Record one operation for each dispatched write and serve the deployment operations list.
19. **Compiled Bicep.** Accept the ARM JSON that Bicep CLI v0.50.24, the version the [samples workflow](../../.github/workflows/samples.yml) pins, compiles from the [sample's Bicep file](../../samples/contoso-dotnet/infra/main.bicep). That template deploys at subscription scope, holds its module as a nested deployment and calls `tenant()` and `subscriptionResourceId()`, none of which steps 16 and 17 include.
20. **Each provider's manifest and portal extension.** Each provider adds its manifest and a portal extension for managing its resources: Key Vault, Storage accounts, and Event Hubs and Service Bus namespaces first, then App Configuration stores and user-assigned managed identities as their control planes land. A factory build of a new service adds the same pieces.

### The factory build of the deployments service

The deployment steps are a factory build of the `arm` service. The service-build workflow freezes what a build may change. The build of `arm` may edit the paths its [service registry](../services/services.yaml) entry lists, its provider crate, and the shared files that the registry's `shared` list gives ([service-build workflow](../factory/workflows/service-build.md)). A build can't change another service's paths or its own `paths`, because the registry rule refuses any `services.yaml` change except its own `spec` pin.

The HTTP tests live in the tests crate, which declares each test file as a module of `crates/azure-double/tests/main.rs`. The `arm` paths include [arm_deployments.rs](../../crates/azure-double/tests/arm_deployments.rs), which `main.rs` declares, so a build adds its tests there without changing the shared list of test modules.

The `arm` pin covers the subscriptions specification at `2022-12-01`. The deployments operations the clients send are in the deployments specification at `2025-04-01`. The build may change its own pin, and a pin may list files at several versions, as the Key Vault pin does, which [cargo xtask coverage](../xtask.md#cargo-xtask-coverage) reports per file. The build adds the deployments `2025-04-01` file to the `arm` pin and sets `api_version` to `2025-04-01`, the newest version it emulates, as the registry header asks. The subscriptions file keeps `2022-12-01`.

## Decisions for review

Each choice below follows from the sources and principles above, and each has a cost a reviewer weighs before the design merges.

- **Enforcement turns on by default in the last Azure RBAC step.** Step 14 turns `role-based-access` on, so a caller without a role gets `403` as in Azure, and grants no role implicitly ([Enforcement and compatibility](#enforcement-and-compatibility)). Its cost: each tenant document outside the repository needs role assignments before its suite passes again. The flag can turn enforcement off until its `remove_by` version, at most two minor versions after step 14's release and ended sooner by a major release, and the warning in [Upgrade a tenant document](#upgrade-a-tenant-document) names what to add.
- **The portal uses the operator channel, which Azure RBAC doesn't govern.** The portal has no signed-in user, so it works with enforcement on and needs no assignment. Its cost: a portal write skips the role check and makes no Activity Log event, where the same write in Azure's portal is checked and logged. The coverage matrix lists the difference.
- **A subscription without `registeredProviders` starts with every enabled provider registered.** Every tenant document written before step 2 has no such list, so its writes keep working without an edit ([Registration](#registration)). Its cost: such a subscription accepts a write that Azure refuses with `MissingSubscriptionRegistration` until the namespace is registered, so a registration test needs a subscription that lists its namespaces. The coverage page lists the difference.
- **The built-in role record comes from recorded Azure CLI content.** Step 3 generates it from the 683-role list Azure CLI 2.72.0 recorded on 16 May 2025, which the MIT License covers, and ships that license in the third-party notices ([Built-in roles](#built-in-roles)). Its cost: the release carries one more attribution, and the record lags Azure until a newer public recording refreshes it.

## Open questions

Each answer below is Unknown, and Azure Double answers it with `501` until a public recording shows it:

- The status of `PrincipalNotFound`, `RoleDefinitionHasAssignments`, `RoleAssignmentLimitExceeded` and `RoleDefinitionLimitExceeded`, and the answer for an unknown role definition, a name that isn't a GUID, a condition that doesn't parse, and an unserved `api-version`.
- The role definition ID form a list at management group scope returns.
- The unfiltered role assignment list, which step 4 confirms or answers with `501`.
- How the `permissions` list groups its entries.
- The deny assignment `PUT` and `DELETE` at `2024-07-01-preview`, and the management group writes' polling answers.
- Key Vault's data-plane body for a role denial.
- A `PUT` with `principalType` for an object ID that never existed.
- A custom role whose permission carries a `condition`.

What Azure does with an assignment whose built-in role leaves its list is also Unknown. Azure Double keeps such an assignment stored and listed, and it grants nothing, as [Built-in roles](#built-in-roles) describes.

Filtering lists by the caller's access stays out of scope. Azure filters the subscription list by the caller's role assignments ([Resource Manager coverage](../services/arm/README.md#coverage)), and the exact rule for that list and any other is Unknown, so every list stays unfiltered, and the coverage rows say so.
