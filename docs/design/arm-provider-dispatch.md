# Provider dispatch through Resource Manager

This intended design describes how the [resource provider control plane](arm-control-plane.md) is built on the existing provider contract. It covers how ARM learns which provider owns a resource type, how it calls that provider in-process, where access checks run, and how the deployments service uses both. Existing answers stay the same on every route a provider keeps outside ARM's checks. A provider that moves a route behind ARM's checks changes some of that route's answers, and [what changes for the vault routes](#what-changes-for-the-vault-routes) lists each one for Key Vault.

## The flow it starts from

The server flattens every provider's routes into one table (`Routes::new` in [routes.rs](../../crates/azure-double/src/server/routes.rs)). For each request, `Routes::find` returns the first route on the request's host that matches the path and method. The server then reads the body and builds a `Call` with a fresh `Gate` (`answer` in [respond.rs](../../crates/azure-double/src/server/respond.rs)). It passes the call to the provider that declared the route.

No ARM step runs between the listener and a provider on the Resource Manager host. Each provider authenticates the caller and asks the [authorization point](../providers.md#ask-the-authorization-point) itself:

- Key Vault's vault routes check the bearer token, call `call.gate.decide` with that verdict, `Plane::Control` and an action such as `Microsoft.KeyVault/vaults/write`, check the API version, then check the subscription (`Vaults::handle` in [vaults.rs](../../crates/azure-double-keyvault/src/vaults.rs)).
- The resource group routes check an API version they don't serve first, then the token, then call `call.gate.decide`, then check a missing API version, the subscription and its state (`admit` in [resource_groups.rs](../../crates/azure-double-arm/src/resource_groups.rs)). They name their actions in `action`.
- A vault `PUT` reads the resource group name without checking that the group exists.

So the action strings, the token check and the scope checks live in each provider. A second provider repeats them, and a deployment that wants to write a vault has no way to reach the vault provider except over a socket.

## Learn which provider owns a type

A provider already declares each ARM route as a `Route` on `Host::ResourceManager` ([provider contract](../../crates/azure-double-provider/src/lib.rs), [routes](../providers.md#routes)). A path template of the form `/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/{Namespace}/{type}/{name}` names its resource type in its literals. For example, the vault routes name `Microsoft.KeyVault/vaults`.

At startup ARM builds a type table from those templates: resource type and scope, mapped to the owning provider and its routes for each method. It adds no declaration and edits no core file when a provider adds a type. The registry already refuses two services that declare the same host, method and overlapping template (`check_routes` and `templates_overlap` in [registry.rs](../../crates/azure-double-provider/src/registry.rs)), so each method on a type has one owner.

A route whose template names no `providers/{Namespace}/{type}` segment, such as cloud metadata or a subscription read, stays out of the table and is served as it is.

The templates give the type, scope and method. The rest of each table entry, which the [control plane design](arm-control-plane.md#register-a-type) lists, comes from an optional access declaration: the provider declares it with `Provider::access(route)`, which takes a route ID and returns an `Access` for the route, or `None` for a route that declares none ([provider contract](../../crates/azure-double-provider/src/lib.rs)). An `Access` holds:

- `action`, such as `Microsoft.KeyVault/vaults/write`, in place of the strings each provider holds.
- `api_versions`, the versions the route serves, such as `["2026-05-15"]` for the vault routes in place of their `API_VERSION` constant.
- `unsupported_version`, the answer for a missing or unserved version, written by the provider with its service's status, code and message, such as Key Vault's `400 UnsupportedApiVersion`.

ARM checks the API version against `api_versions` and answers with `unsupported_version` without calling the handler, as the control plane design requires. A route whose provider declares no `Access` stays out of ARM's checks and keeps its own, including its own version check.

## Call a provider in-process

ARM calls the owning provider through the same route table and `Call` the server builds, with no socket:

```rust
let response = call.resource_manager.dispatch(Dispatch {
    method: Method::PUT,
    path_and_query: "/subscriptions/.../providers/Microsoft.KeyVault/vaults/a?api-version=2026-05-15",
    principal: caller,
    body: template_resource_body,
    if_match: None,
});
```

`Routes` is private to the server crate, so the provider crate defines a `ResourceManager` trait with the one method `dispatch`, and the server implements it over its `Routes` and providers. The server passes it to every handler as a `Call` member, `resource_manager`, an `Arc<dyn ResourceManager>` that the handler can clone and keep after it returns, so a deployment answers `201 Accepted` and goes on dispatching its resources on a thread of its own. The handle reaches the server's dispatcher through a `Weak`, so the providers the dispatcher holds don't keep it alive, and once the server has stopped, each dispatch that starts, or whose latency hold ends, after that answers `503 ServerStopping` without reaching a route ([call a Resource Manager route](../providers.md#call-a-resource-manager-route)). `dispatch` runs the same interceptors and fault rules as a request on the Resource Manager listener, so a fault rule that fails a vault `PUT` also fails that `PUT` inside a deployment, and one that delays it holds it on the calling thread (`answer` in [respond.rs](../../crates/azure-double/src/server/respond.rs) runs them before route lookup). It then matches the path with `Routes::find`, runs [ARM's checks](#check-access-once-at-arm) with the dispatched principal, builds a `Call` whose request carries the method, path, query, body and `If-Match`, and calls the provider's `handle` on the calling thread. It returns the response unchanged. `PUT`, `GET`, `DELETE` and the collection `GET` all use it.

`Origins::fetch` stays as it is for its own job. It sends only `GET`, writes a request head with `Host`, `Accept` and `Connection` and no `Authorization` or body, and goes through a listener's socket with a 5 second timeout ([call another host](../providers.md#call-another-host), `fetch` in [fetch.rs](../../crates/azure-double-provider/src/fetch.rs)). A deployment needs other methods, a body, a caller and `If-Match`, and needs ARM's checks to run once and not again at a listener. Adding these to `fetch` would change a function that several providers rely on, so `dispatch` is a separate entry point beside it.

## Present the caller's identity

ARM ["authenticates and authorizes the request before forwarding it to the appropriate Azure service"](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/overview). To deploy a template, the caller needs ["write access on the resources you're deploying and access to all operations on the Microsoft.Resources/deployments resource type"](https://learn.microsoft.com/en-us/azure/azure-resource-manager/templates/deploy-cli). The deployment engine therefore acts as the deploying caller: each resource write in a template is authorized as that caller, at that resource's scope.

The dispatch carries the caller as the `Principal` that ARM's authentication produced (`Principal::verified` in [authorization.rs](../../crates/azure-double-provider/src/authorization.rs)), not as a bearer token. Once ARM's checks allow a request, direct or dispatched, the server sets a new `Call` member, `admitted`, to the principal the gate allowed. A request from a client can't set it, since only in-process code builds a `Call`, while a header could come from any client. A provider whose route declares `access` reads `call.admitted` and makes no token check or gate call of its own. Azure Double issues no second token, and the deployment engine never holds a credential of its own. The headers Azure sends from ARM to a resource provider aren't described in a public Microsoft source, so this design doesn't emulate them.

## Check access once at ARM

For a request to a route that declares `access`, ARM runs these checks before the provider's handler, in the order `admit` uses on main ([resource_groups.rs](../../crates/azure-double-arm/src/resource_groups.rs)). The first check that fails answers the request:

1. **Unserved API version.** A version that isn't in `api_versions`, or more than one, gets the route's `unsupported_version` answer.
2. **Token verdict.** The bearer token check that `admit` makes produces a verdict without answering. A missing or expired token becomes a refusal holding ARM's `401` with a challenge, `AuthenticationFailed` or `ExpiredAuthenticationToken`, that an authorizer may override with `accept_all`. A token from a tenant that doesn't hold the subscription is `InvalidAuthenticationTokenTenant`. A token outcome with no published Azure answer for the path is Azure Double's `501`, as `admit` documents. A dispatched call skips this step: its principal becomes `Verdict::Accepted`.
3. **Authorization.** `gate.decide` runs with that verdict, `Plane::Control`, the route's `action` and the resource ID as scope. A denial answers with the gate's response.
4. **Missing API version.** A request without `api-version` gets the route's `unsupported_version` answer. When the token was also refused, `admit` answers `501`, because no published response shows which error comes first.
5. **Scope.** The principal's tenant holds the subscription, or the answer is `404 SubscriptionNotFound`. The subscription's state allows the operation, as `in_state` decides. For a resource group scope, the group exists, or the answer is `404 ResourceGroupNotFound`, the code [common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors) lists for a target group that doesn't exist, with the body the group read gives ([Azure Resource Manager](../services/arm/README.md)).
6. **Policy.** On a create or update, ARM evaluates Azure Policy deny rules, as the [control plane design](arm-control-plane.md#follow-a-request) describes.

Authorization comes before the scope lookup. Azure's [`AuthorizationFailed` message](https://learn.microsoft.com/en-us/azure/role-based-access-control/troubleshooting#symptom---authorization-failed) reads "does not have authorization to perform action '...' over scope '...' or the scope is invalid", so a caller with no role gets `403` whether or not the scope exists, and learns nothing about it. Main makes the same choice: `admit` and `Vaults::handle` both call the gate before they look up the subscription.

The provider still validates its fields, names, uniqueness and state, and every data-plane access. Data-plane hosts keep their own checks and ask the gate with `Plane::Data`, as they do on main.

Moving a provider's checks to ARM is one change per provider. Until it moves, the provider declares no `access` on its routes, ARM runs none of these checks for them, and the provider answers exactly as it does on main.

## What changes for the vault routes

Layer 3 below moves the three vault routes behind ARM's checks. Their answers on main come from `Vaults::handle` in [vaults.rs](../../crates/azure-double-keyvault/src/vaults.rs), and after the move from ARM's checks. Every other answer stays the same.

| Request | Main | After the move |
|---|---|---|
| `PUT`, `GET` or `DELETE` into a resource group that doesn't exist, with access | `PUT` answers `201` and creates the vault. `GET` and `DELETE` answer as for a missing vault. | `404 ResourceGroupNotFound`. No vault is created. |
| No `Authorization` header | `401 InvalidAuthenticationToken`, "The access token is missing or invalid. Supply a token for the Resource Manager from the local sign-in authority." | `401 AuthenticationFailed` with ARM's challenge, as the group routes answer. Azure Double's `501` when no tenant holds the subscription. |
| An expired token | `401 InvalidAuthenticationToken`, as above | `401 ExpiredAuthenticationToken` with ARM's challenge. Azure Double's `501` when no tenant holds the subscription. |
| A token that fails for another reason | `401 InvalidAuthenticationToken`, as above | Azure Double's `501`, as `admit` answers |
| A token from a tenant that doesn't hold the subscription, when another tenant holds it | `404 SubscriptionNotFound` | `401 InvalidAuthenticationTokenTenant` with a challenge at the holding tenant |
| An unserved `api-version` with a refused token | The token's `401` | `400 UnsupportedApiVersion`, the same body Key Vault writes on main |
| No `api-version` with a refused token | The token's `401` | Azure Double's `501` |
| A write in a disabled subscription | Answered as in an enabled one | `409 ReadOnlyDisabledSubscription`, as `in_state` decides |
| The gate's scope | The request path as sent | The resource ID ARM builds. The standard authorizer ignores the scope, so no answer changes. |

## Long-running operations

ARM's [asynchronous operations](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/async-operations) answer `201` or `202`. The client polls the `Azure-AsyncOperation` URL when the response has one, or otherwise the `Location` URL after `Retry-After`. An `Azure-AsyncOperation` status body holds `status` and, on failure, `error`, and `Succeeded`, `Failed` and `Canceled` are terminal. A `Location` poll answers `202` while the operation runs, and its final status code, such as `200` or `204`, or an error, when it ends.

The deployment engine consumes a dispatched provider's answer the same way. A `200` or `201` without either header has finished, as a vault `PUT` does on main ([Key Vault vaults](../services/key-vault/vaults.md)). A `201` or `202` with a header is polled through `dispatch` as the same caller, until the status body is terminal or the `Location` poll stops answering `202`. The engine waits `Retry-After` between polls on the [service clock](../providers.md#read-the-service-time).

The deployment itself is long-running. Its `PUT` answers `201` with `provisioningState` `Accepted` and an `Azure-AsyncOperation` URL under `.../deployments/{deploymentName}/operationStatuses/{operationId}`, as the Learn page's deployment example shows. The deployment's `provisioningState` and its operations list report progress while it runs.

## Errors

ARM's own refusals and every error the deployments service writes use the common `ErrorResponse` and `ErrorDetail` shape: `code`, `message`, `target`, `details` and `additionalInfo` ([common types v5 at azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/common-types/resource-management/v5/types.json)). A provider's own error body passes through unchanged to a direct client.

When a dispatched write fails, the deployment operation for that resource records the provider's status code and error in `statusCode` and `statusMessage`. The deployment ends `Failed` with an `error` of code `DeploymentFailed` whose `details` hold each failed operation's error ([deployments 2025-04-01 at azure-rest-api-specs@fa06e2af](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/resources/resource-manager/Microsoft.Resources/deployments/stable/2025-04-01/deployments.json), [common deployment errors](https://learn.microsoft.com/en-us/azure/azure-resource-manager/troubleshooting/common-deployment-errors)).

## Build the deployments service on it

The deployments service needs the type table, the dispatch API and ARM's checks. Each layer below has one purpose and lands on its own. Its tests send real HTTP from released clients where a client reaches the behavior: the Azure CLI and `azure-mgmt-resource`, at the versions the [client endpoints](../client-endpoints.md) page records.

1. **Type table.** Build it from route templates at startup and refuse ambiguous entries. Test it with the example provider's routes and a test type, with no core edit.
2. **Dispatch.** Add the `ResourceManager` trait, `Call::resource_manager` and `dispatch` with a principal, body and `If-Match`. Test that it reaches a test type's handler and returns its response unchanged, and that a fault rule on the route answers a dispatched call.
3. **ARM checks.** Add `Provider::access`, run ARM's checks in the order above, and set `Call::admitted`. Move the vault routes to it, which changes the answers [listed above](#what-changes-for-the-vault-routes). In `crates/azure-double/tests/key_vault_endpoint.rs`, update `resource_manager_checks_the_caller_the_subscription_and_the_vault_document` and `resource_manager_answers_api_versions_tokens_and_unserved_vault_operations` to the new answers. Create the resource group first in the vault tests in `key_vault_endpoint.rs`, `addressing.rs` and `key_vault_wildcard_origin.rs`, which write vaults into groups they never create. Add tests, through the Azure CLI where it reaches the case, that a vault `PUT` into a missing group answers `404 ResourceGroupNotFound` and creates nothing, that a caller the gate refuses gets the gate's answer for a missing group too, and that each token and version row of the table answers as listed.
4. **Deployment record.** Serve deployment `PUT`, `GET`, `DELETE` and list at resource group scope, with `operationStatuses` polling. The deployment holds only its template, parameters and lifecycle.
5. **Template engine.** Evaluate `parameters()`, `resourceId()` and `reference()`, build the graph from `dependsOn` and implicit `reference()` targets, and dispatch independent resources concurrently through `dispatch`.
6. **Operations list.** Record one operation per dispatched write and serve the deployment operations list.
7. **Compiled Bicep.** Accept the ARM JSON that Bicep CLI v0.50.24, the version the [samples workflow](../../.github/workflows/samples.yml) pins, compiles from the [sample's Bicep file](../../samples/contoso-dotnet/infra/main.bicep). That template deploys at subscription scope, holds its module as a nested deployment and calls `tenant()` and `subscriptionResourceId()`, none of which layers 4 and 5 include.

## The factory build of the deployments service

A factory build of the deployments service starts after the dispatch layers land, and adds its HTTP test file as this section describes. The service-build workflow freezes what a build may change. The build of `arm` may edit the paths its [service registry](../services/services.yaml) entry lists, its provider crate, and the shared files that the registry's `shared` list gives ([service-build workflow](../factory/workflows/service-build.md)). A build can't change another service's paths or its own `paths`, because the registry rule refuses any `services.yaml` change except its own `spec` pin.

The HTTP tests live in the tests crate, which declares each test file as a module of `crates/azure-double/tests/main.rs`. That file is on the registry's `shared` list, so a build can add the `mod` line. A new test file must be in the service's `paths`, and `cargo xtask lint-content` refuses a test file that no service or the `shared` list owns, and one that `main.rs` doesn't declare.

So a prep pull request on main adds `crates/azure-double/tests/arm_deployments.rs` to the `arm` paths, adds its `mod arm_deployments;` line to `main.rs`, and adds the file with only its module comment. It adds no test and no behavior. It can also replace the `arm` path `crates/azure-double/src/arm/**`, which no file matches. The ownership check reads the registry from the build's own checkout, and the build starts from its target base, so the operator then supplies the prep commit as the run's target base. That reruns only the official integration step and the build.

Without the prep, the build can keep its tests in its own crate, `crates/azure-double-arm`, and its acceptance scripts in `tests/acceptance/arm`. The first choice keeps HTTP tests with every other service's.

The `arm` pin covers the subscriptions specification at `2022-12-01`. The deployments operations the clients send are in the deployments specification at `2025-04-01`. The build may change its own pin, and a pin may list files at several versions, as the Key Vault pin does, which [cargo xtask coverage](../xtask.md#cargo-xtask-coverage) reports per file. The build adds the deployments `2025-04-01` file to the `arm` pin and sets `api_version` to `2025-04-01`, the newest version it emulates, as the registry header asks. The subscriptions file keeps `2022-12-01`.
