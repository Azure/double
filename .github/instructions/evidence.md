# Evidence and testing

A check counts as evidence when it could have failed but passed against the artifact ([Evidence decides](../../docs/design/principles.md#p13-evidence-decides)). Examples include an experiment, a test traced to a requirement, or a screenshot from a real run. Cite the check, the command or capture that produced it, and its result.

- Every code change must include both test updates that exercise the change and documentation updates that explain it, in the same pull request.
- Give each test a name, criteria, input, and expected outcome. Lock the tests and their criteria before implementation and don't change the criteria afterward.
- Code changes SHOULD use red-green test-driven development: write a test for the missing behavior, run it against the unchanged implementation, and confirm it fails for the expected reason (red). Implement the behavior, then run the same test and confirm it passes (green). [Emulator behavior](#emulator-behavior) requires this order.
- Run the Azure Double implementation under test and assert the behavior the test names. Mocks can stand in for dependencies, not for the Azure Double code whose behavior the test claims to verify. A test that exercises only mocks, makes no assertion, asserts a different behavior, or is a placeholder doesn't count. A test that only confirms expected source or file text is present does not establish behavior; a checker or helper defined only in a test file is not the implementation under test. See [Evidence decides](../../docs/design/principles.md#p13-evidence-decides).
- Keep tests hermetic. Follow the [acceptance environment](../../docs/factory/README.md#acceptance-environment) and [Tests control every input](../../docs/design/principles.md#p7-tests-control-every-input). Give each run its own acceptance container. Derive container names, networks, volumes, directories, and state from the run's identity. Choose ports at run time. Never read, change, or remove another run's resources or change host-wide settings. Clean up only what the run created.
- Never weaken, skip, delete, or mark a test as expected to fail to make a change pass. Fix a known defect with a test that passes after the fix. Have someone other than the test's author check it against the locked criteria.
- Use the repository's existing checks when available. Never invent a test command or claim a check passed without running it. Report what changed, the results of the checks, and any limitations.

## Emulator behavior

These rules apply to every pull request that adds or changes what an emulator does: an operation, a request or response field, an error, a state transition, or a side effect that a client, the portal, or the CLI can observe. They don't apply to a change with no such effect, such as documentation, factory scaffolding, or a refactor whose existing tests pass unchanged. When you can't tell, apply them. The project builds emulators one way:

> Remember the idea is that we're working backwards from the observable things in the docs, API contract, and SDK surface to build a fake version of the real things for hermetic testing purposes. Processes that don't appear to be doing that are not valid development processes for building emulators in this project.

For each behavior the pull request adds or changes, give the evidence below in the diff or the description. Don't add behavior that no published source supports or that its cited source contradicts.

- **Source.** A link to the Microsoft documentation page, [REST API specification](https://github.com/Azure/azure-rest-api-specs), or schema, at a pinned version or commit, that defines each input format and behavior. Apply [Support only proven behavior](../../docs/design/principles.md#p3-support-only-proven-behavior).
- **Released client.** A test that exercises the behavior through a released, unmodified client, such as an Azure SDK, Azure CLI, or MSAL, at a pinned version. A test that calls emulator code directly doesn't count. Apply [Work with the clients customers ship](../../docs/design/principles.md#p4-work-with-the-clients-customers-ship).
- **Red, then green.** Reported runs of that test failing without the implementation and passing with it. For emulator behavior, this order is required.
- **Azure check.** For each acceptance case, its run against Azure, or a statement that it is unchecked, as [Azure runs](#azure-runs) describes.
- **Visible side effects.** A portal page, CLI command, or API that shows each effect that can't happen on the machine, such as an email sent, and a test that reads the effect there, as in the [alert example](../../docs/factory/README.md#state-ambient-conditions-and-asynchronous-behavior).
- **Azure surface only.** The diff emulates only the Azure-specific surface an application sees, and doesn't reimplement generic behavior that an existing local runtime provides. For example, an [App Service](https://learn.microsoft.com/azure/app-service/overview) emulator provides the management API and the [Kudu](https://learn.microsoft.com/azure/app-service/resources-kudu) endpoints that apps and deployment tools call, and runs the app's code in the existing local runtime for its language. Apply [Fake only what tests need](../../docs/design/principles.md#p8-fake-only-what-tests-need).
- **Coverage matrix.** A row in the [coverage matrix](../../docs/factory/README.md#building-a-service) for each behavior, marked implemented and tested, unsupported, unresolved, or out of scope, with its source and client version. The required-scenario count is at least the count at the base revision, so relabeling a scenario can't lower it.
- **Factory run.** When the [factory workflow](../../docs/factory/README.md#workflow-execution) built the change, the description gives its exact command, with placeholders for local paths and user names, and the state the run ended in, such as completed, failed, or blocked. It lists each action taken after the run ended, with its commits, or says there were none. It links to an excerpt of the [run record](../../docs/factory/README.md#components) that a reviewer can open, with private values removed or replaced by placeholders. The excerpt records the same workflow command and the same state the run ended in.

## Azure runs

These rules apply to every pull request that adds a case to an acceptance suite with a `suite.toml`, or changes the answer that such a case expects. `cargo xtask acceptance-suite` can't run the other folders in `tests/acceptance`.

A case expects what clients need and what its **Source** says. Azure Double doesn't promise that every case was checked against Azure, so a case can merge unchecked. The description says which of the two applies to each case that you add, or whose expected answer you change:

- **Checked.** Cite a run of its suite with [`--azure`](../../docs/run-suites-against-azure.md), which makes the same client calls and expects the same answers as the run against Azure Double. Give the command, with placeholders for the subscription and tenant, and the commit, date, region if the report has one, and client versions. Give the outcome of each case, and its status and error code if the report has them. If the commit isn't in the pull request, say whether the suite or its Azure setup has changed since. If a later change affects the case, run it again or call it unchecked.
- **Unchecked.** Say so, give the reason, and link an open issue that tracks the check. One issue can track several cases. Nobody has to sign off on an unchecked case.

A pass counts only for what the run exercised. When the guide says that a case runs differently in Azure, such as with an application's token instead of a user's, name that difference as unchecked. A skipped case is unchecked, and a run with uncommitted changes to tracked files checks nothing. When a case can't run against Azure, make only the Azure run skip it, with a reason.

When a run or a report shows a difference between Azure Double and Azure, find out whether Azure Double, Azure, or the documentation is wrong before you change anything. Give the evidence in the description. If you can run a new case against Azure, do it before you lock its expected answer.

An Azure run costs money and creates resources. Run it only in a tenant for tests, and only when a person has authorized runs in the subscription by name. An agent can't authorize itself, and a working Azure CLI sign-in doesn't authorize anything. Continuous integration holds no Azure credential and never runs it.

In a factory run, the [reference-run rules](../../docs/factory/README.md#sources-and-expected-behavior) say how to run Azure, and the operator, not an agent, runs it. List each case whose Azure validation is open as unchecked.
