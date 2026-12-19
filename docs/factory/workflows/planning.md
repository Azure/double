# Plan a factory request

**Start:** The plugin routes a plan request here. It also routes a build here when the request names multiple services, needs a shared prerequisite, or lacks enough detail to select a single service scenario. A single bounded build goes directly to [scope selection](service-build.md).

**Inputs and location:** The planner reads the requested outcome, application use cases, current coverage, project base, constraints, and spending and publication permissions in the contributor's checkout. For a service with an official emulator, the request can name the implementation outcome (`official`, `double`, or `both`), and the plan records it. Passing that outcome to the service build is planned, as [Services with an official emulator](../../design/official-emulators.md#how-the-factory-produces-each-side) describes. Planning does not change the main worktree.

| Step | Check and next action |
|---|---|
| Identify the work | Name the client action and observable result for each requested service. Use existing evidence or a bounded experiment to settle a missing fact. If only the contributor can choose the use case, record the choice needed; continue with services whose scope is clear. For a service with an [official emulator](../../design/official-emulators.md#three-outcomes), record the outcome (`official`, `double`, or `both`) the request names, or record it as the choice needed. |
| Order the changes | For each service record the scenarios, prerequisites, and parent branch. Separate a shared change from service-specific work. Choose a stable review order for otherwise independent branches. |
| Dispatch ready work | For a plan-only request, return the plan here. For a build, start one [service build](service-build.md) per ready service in a separate worktree. The build's inputs carry no outcome, so a service with an official emulator or local runtime goes to official integration whichever outcome the plan records. A child that needs a prerequisite starts the dependent step after the prerequisite passes. |
| Collect results | Record each child's coverage, tested commit, and missing evidence. If publication is authorized, open the tested layers in order as described in [From a request to a stack](README.md#from-a-request-to-a-stack). If a branch changes, recheck affected work before publishing it. |

**Return:** A build request completes when every required child and any cross-service scenario pass on the combined change, and the requested delivery is complete. A plan with one blocked child retains the passing results of its siblings. The [planning rationale](https://nickhauenstein.com/blog/2026/04/14/will-ai-learn-how-planning-actually-works/) explains why the planner decomposes only work it understands.
