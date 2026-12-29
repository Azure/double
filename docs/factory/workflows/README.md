# How the factory chooses a workflow

Loading the plugin makes the factory available in a contributor's session. It does not start a build. A request or a named command supplies the intent. The plugin identifies the matching entry below; the runner starts it with the requested scope and the permissions already granted. A question about how the factory works does not start a run. The workflow pages describe the intended design of the [factory](../README.md).

## Entry points

Each row pairs an event or request with the workflow it starts, where that workflow runs, and what it returns.

| What starts it | Entry point | Where it runs and what it returns |
|---|---|---|
| A contributor asks for several services, a shared prerequisite, or a service without a bounded use case | [Plan](planning.md) | The contributor's checkout. Returns a plan for review on a plan-only request; on a build request it also starts the ready work. |
| A contributor requests one bounded service, or a plan has a ready service | [Build a service](service-build.md) | A separate worktree for the service and an isolated acceptance container. Returns a tested change and its coverage, or the unmet requirement. |
| Scope selection sets `official_implementation` because Microsoft provides an emulator or local runtime for the service, even one that serves only some of the selected operations, and for an emulator records the `official` or `both` outcome | [Integrate an official implementation](official-integration.md) | The service worktree and its acceptance environment, run by [`official-integration.yaml`](../../../factory/workflows/official-integration.yaml). Returns a tested command group and the limits of the official implementation. |
| A contributor selects a released SDK or API version, or an online version check finds one outside the tested set | [Check a version](version-update.md) | A worktree for the affected service. Returns a compatibility result for the exact version. |
| A maintainer requests a release candidate at a specific commit | [Prepare a release](release.md) | A release checkout and isolated test environments. Returns the checked package, coverage, and upgrade guidance. |
| Release testing selects a supported source format, or a user requests an upgrade of a saved environment | [Upgrade saved state](state-upgrade.md) | A disposable copy in release testing; the user's machine for an explicitly requested upgrade. Returns verified state or an error. |
| A weekly scheduled run, a maintainer's manual dispatch, or a contributor's request for a local audit | [Audit a revision](audit.md) | A GitHub Actions runner or a local checkout, with acceptance offline. Returns a report for the pinned revision. |
| A maintainer picks an open pull request whose checks passed | [Review a pull request](pr-review.md) | A repository of a branch you trust, normally `main`, with the pull request's commits as a bundle, run by [`pr-review.yaml`](../../../factory/workflows/pr-review.yaml). Returns the contribution review's report without posting it. |
| A maintainer wants to clear the pull requests that wait for a person | [Sort the reviews that wait for a person](review-triage.md) | A repository of a branch you trust, normally `main`, run by [`review-triage.yaml`](../../../factory/workflows/review-triage.yaml). Returns one report without posting it. |

## From a request to a stack

Suppose a contributor asks, "Build Service Bus with its official emulator, and build Key Vault." The planner looks for the application's use cases in the request and its tests. For example, the application sends a message to a queue and wraps and unwraps a key. Two service names alone do not authorize implementing Key Vault's entire API.

The two middle paths run in parallel. Each returns a tested commit to the same plan.

```mermaid
flowchart TD
    Request["Build request in plugin session"] --> Plan["Plan the service runs"]
    Plan --> Bus["Service Bus worktree"]
    Plan --> Vault["Key Vault worktree"]
    Bus --> Integrate["Integrate the Microsoft emulator"]
    Vault --> Fake["Build the scoped fake"]
    Integrate --> Queue["Test send and receive offline"]
    Fake --> Key["Test wrap and unwrap offline"]
    Queue --> Deliver["Check combined changes and open the authorized stack"]
    Key --> Deliver
```

1. The planner records two service runs. If the services need the same change to the CLI, the plan gives that change its own branch below both. Otherwise the services can start immediately. Each has its own repository, made with `runner isolate`, and its own acceptance environment.
2. Both runs begin with scope selection. Service Bus has a [Microsoft emulator](https://learn.microsoft.com/en-us/azure/service-bus-messaging/overview-emulator) that streams messages over AMQP. Microsoft supports it, so scope selection sets `official_implementation` to `true`. The request picks the `official` [outcome](../../design/official-emulators.md#three-outcomes) for it, so that run integrates the emulator and tests it against the released clients' scenarios, including the application's send and receive, which the emulator covers. A scope that also needed an operation the emulator lacks would still set the field to `true` and keep the operation: under `official`, official integration would report it as a gap, and under `both`, the double would cover it. A successful integration completes the Service Bus run. For Key Vault, if scope selection finds no official implementation, its run validates the application's wrap and unwrap scenarios against Azure evidence and builds the fake.
3. The runner publishes tested changes in the plan's review order. For this request, the Service Bus pull request targets the project base (or the shared change); the Key Vault pull request targets the Service Bus branch. Key Vault can build in parallel, but it must pass its checks on that base before publication. Review order does not create a runtime dependency between the services.
4. If review changes the base, the runner updates affected open and unpublished branches and reruns the affected checks. The plan reports both coverage results and, when publication is authorized, both pull requests. A missing Key Vault result stays visible even if Service Bus passes. Opening the stack does not merge or release it.

### The `both` outcome

A request that picks `both` for Service Bus continues the Service Bus run after the integration. The run builds the double in the same worktree, scoped from Service Bus's released clients and REST specification as [Services with an official emulator](../../design/official-emulators.md#why-the-person-picks) describes, and tests each side against its [required scenarios](official-integration.md#required-scenarios-for-each-side). In [`service-build.yaml`](../../../factory/workflows/service-build.yaml), scope selection routes `both` to the `integrate-before-double` step, which runs official integration in the same run, as [Workflow contract](official-integration.md#workflow-contract) describes. When the call step's check passes the returned result, the run continues at behavior discovery.

The [runner](../README.md#workflow-execution) records the current step, its inputs, checked outputs, and next step. A child returns its result to its caller. Time, attempt, and spending limits apply across the request; starting a child does not grant another budget. The [restart rules](../README.md#recovery-and-spending) apply to every workflow.
