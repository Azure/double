# Azure Double design principles

Azure Double uses these principles to decide its own design, triage feature requests, and review pull requests. They are listed in priority order. When two principles conflict, the lower number wins. The [values document](values.md) records the values behind them and examples of how conflicts are resolved. Each principle states why it exists, when it may bend, and one test question that a reviewer, maintainer, or agent asks of a change.

## Terms

A **scenario** is one end-to-end test case. An application or client runs real calls against Azure Double from a stated starting state, and the test checks the outcome.

## P1: Stay on the machine

Azure Double makes no outbound network calls, accepts no real credentials, and returns no URL that points at the real cloud. It changes nothing outside its own state unless a person runs a command that names the change. Without such a command, the host's certificate store and global Azure CLI configuration stay untouched.

The factory never stores or manages real credentials. Its code, configuration, prompts, and results contain none. Reference tests use authentication provided by the operator's existing Azure tools, outside the agents' context. The factory does not read authentication caches or retain authenticated traffic.

**Why:** A test double that can reach production or leak a credential is a liability.

**When it may bend:** Never on its own. A person may run the certificate commands to trust, untrust, or rotate Azure Double's root certificate in an environment they choose, after a warning that names the change and how to undo it. A person or test may run an install command that downloads an official emulator from its publisher. Factory research and code authoring may use network access. An operator separately authorizes reference tests through existing Azure tools. These activities stay separate from local emulator execution.

**Test:** With all outbound traffic blocked, does the scenario behave identically, and is the machine unchanged afterward?

## P2: No telemetry leaves the machine

Azure Double's own code sends no telemetry, usage data, crash reports, or diagnostics anywhere, by default or through any setting. Its logs, traces, and metrics stay on the machine, where the CLI and portal show them. When Azure Double starts another tool for a person, it uses that tool's documented telemetry switch where one exists. The guarantee covers Azure Double's own code only.

**Why:** Tests and agents feed Azure Double unpublished code, configuration, and data. A setting that turned telemetry on would make privacy depend on every user's configuration, including agent sessions and CI runs that nobody watches.

**When it may bend:** Never. A person may attach a local log to a bug report. Azure Double writes the file and sends nothing.

**Test:** With outbound traffic captured during a full scenario run, does Azure Double's own code try to send data off the machine?

## P3: Support only proven behavior

Azure Double supports only behavior that a released client has shown working. An unsupported operation fails with an error that names the operation. When a person imports or exports configuration data, Azure Double reports every field it drops or changes. The coverage matrix lists exactly what has been observed working.

Supported operations compute responses from request data and environment state under the service's observed rules. Tests exercise different valid inputs and operation sequences to establish that the implementation behaves as a service.

**Why:** Developers rely on their tests. A fake success hides the bug the test exists to find, so a clear failure does less harm.

**When it may bend:** Never. When full behavior costs too much, the scope shrinks and the coverage matrix says so.

**Test:** Could a client get a success response for something Azure Double doesn't actually do?

## P4: Work with the clients customers ship

An application uses released Azure SDKs, MSAL, and Azure CLI exactly as published, configured only through their documented options. No patched SDK, no wrapped credential, and no bypassed authentication flow. Azure Double never asks an application to change its code, and never asks for code that turns off or weakens a security check that production keeps on, such as HTTPS enforcement, token signature, issuer, or audience validation, or certificate validation, even behind a flag. A client option that only code can set counts as code. A documented client setting outside the code, such as an environment variable or a configuration file, that only the test environment uses is acceptable, even when it relaxes a check, because the shipped application doesn't change. A client that Azure Double can't serve as shipped is a gap in Azure Double, recorded in the coverage matrix. Every non-default option a scenario needs appears in that scenario's documentation.

**Why:** Azure Double exists to test the customer's real code path. A test that needs different client code tests something else. Code that can turn off a security check ships with the application, flag and all, so the check can end up off in production. A setting that stays in the test environment leaves the shipped application unchanged, so customers keep the security of the code they write.

**When it may bend:** It doesn't bend for convenience. When a released client refuses a configuration that a lower-priority principle prefers, this principle wins for that client, and the coverage matrix records which clients need what.

**Test:** Does the application need any code or package it wouldn't ship to production, and can its code, including a client option that only code can set, turn off or weaken a security check?

## P5: No environment setup beyond install

Installing Azure Double is the only change to a developer's environment except where [Work with the clients customers ship](#p4-work-with-the-clients-customers-ship) requires certificate setup. It runs as one container, or as a native process inside a container a team already uses, with no nested container engine. Traffic uses plain HTTP where the client's security checks allow it and HTTPS where required. The host trusts no new certificate unless a person runs the certificate command. No cloud account, subscription, or companion service is required.

Loading test data is separate from setup. App registrations, users, groups, resources, and imported Azure exports, such as an app registration manifest downloaded from the Azure portal, are inputs that a test or a person loads through a command, a file, or the portal ([Tests control every input](#p7-tests-control-every-input)). Loading them never changes the machine.

**Why:** Azure is huge and complex. Every setup step is a reason for a developer or an agent to stop.

**When it may bend:** Only where [Work with the clients customers ship](#p4-work-with-the-clients-customers-ship) requires it for a specific released client. The person opts in with the certificate command in the environment where the client or browser runs. That connection uses HTTPS with certificate validation enabled.

**Test:** After installing, does anything on the machine, or in any account, have to change before a scenario runs?

## P6: Ergonomic for agents, clear to people

Agents do a large share of the work, so every operation works without a terminal or a browser, with stable machine-readable output and errors that say what to do next. People read the same results, state, and documentation to understand what happened and why. The CLI, the portal, and automation use the same operations and see the same state.

**Why:** Agents run much of the testing, and people review and debug what the agents did. A capability an agent can't drive reliably doesn't exist for that agent, and a result a person can't follow can't be checked.

**When it may bend:** Interactive conveniences, such as a guided prompt, may exist in addition to the non-interactive path. They never replace it.

**Test:** Can an agent do this with one non-interactive command and parse the result, and can a person read that result and tell what happened?

## P7: Tests control every input

A test controls every input that can change its outcome: its requests, the service state it starts from, and each [ambient condition](ambient-conditions.md), an input that a service reads from its surroundings instead of from a request, such as the time, the caller's location, or a sign-in policy's outcome. By default, each ambient condition follows the host where the host has a value. A test that needs repeatable results explicitly overrides each ambient condition that affects its outcome. Azure Double saves and restores those overrides and other service state as a named environment without changing host settings.

**Why:** A test double exists to make failures reproducible.

**When it may bend:** Real elapsed time is allowed for process timeouts and network waits, which stay separate from the emulated clock.

**Test:** Does a repeatable scenario explicitly set every ambient condition that can change its outcome, while the default environment follows the host's values?

## P8: Fake only what tests need

The scope comes from real test scenarios, starting with the customers who use Azure Double. When Microsoft provides a local runtime, Azure Double integrates it through its documented controls. For example, it uses the [local runtimes for workflows and functions](../factory/workflows/official-integration.md) rather than reimplementing them. When Microsoft provides an official emulator, the person running the factory picks one of [three outcomes](official-emulators.md#three-outcomes): integrate the emulator through its documented controls, as Azure Double does with Azurite for Storage; build a double with full parity with the service's released client SDKs and REST surface; or both, so the person starting Azure Double picks which one serves the service. A feature request that conflicts with these principles gets a thank-you, the principle it conflicts with, and an invitation to fork.

**Why:** Azure is enormous. Trying to copy all of it produces a large, slow, partly accurate clone, and saying no consistently keeps the project coherent.

**When it may bend:** Request volume doesn't change scope. A maintainer changes scope by changing this file through a reviewed pull request.

**Test:** Which real test scenario needs this? If a local runtime exists, which of its documented controls does each command use? If an official emulator exists, which outcome did the person running the factory pick, and does each integrated command use one of the emulator's documented controls?

## P9: No locks

The shared state changes through optimistic concurrency, or through one short storage-engine transaction per operation. Azure Double's own code never takes, holds, or waits on a lock, lease, or owner election. Clients see Azure's ETag and blob lease behavior for supported operations; the fake need not use Azure's internal architecture or match its scale.

**Why:** Tests run in parallel. A lock held by a crashed or paused process stalls every test behind it, and the failure looks like a hang instead of an error.

**When it may bend:** Never in Azure Double's code. The storage engine's internal locking within a single transaction is allowed.

**Test:** Can a crashed or paused operation stop any other operation from completing?

## P10: Fast

Startup, requests, reset, and restore each have a numeric budget set by experiment. The build benchmarks the local package against those budgets.

**Why:** Developers skip slow tests. A test double that keeps the feedback loop short gets used.

**When it may bend:** Fidelity required by [Support only proven behavior](#p3-support-only-proven-behavior) or [Work with the clients customers ship](#p4-work-with-the-clients-customers-ship) may cost time, with the measurement and the reason stated in the change.

**Test:** Do measured startup and response times stay within budget after this change?

## P11: Maintainable code

The code is easy to read, test, and change. Units are short and simple, interfaces are small, concerns are separate, components are loosely coupled, and the codebase is as small as the goal allows, which is sometimes not small. The SOLID principles apply. Duplication falls under [Don't repeat yourself (DRY)](#p14-dont-repeat-yourself-dry), and automated tests under [Evidence decides](#p13-evidence-decides). Each dependency costs build, restore, maintenance, licensing, and security effort, so Azure Double has few of them. Mechanical conventions belong in the [agent instructions](../../AGENTS.md).

**Why:** Maintainable code is easier to review and extend. Every dependency is something to restore, patch, and audit.

**When it may bend:** Fidelity required by [Support only proven behavior](#p3-support-only-proven-behavior) or [Work with the clients customers ship](#p4-work-with-the-clients-customers-ship) may add code, with the reason stated in the change.

**Test:** Can a maintainer explain why each dependency and abstraction is there, and are the units short, simple, and loosely coupled?

## P12: Beautiful, accessible interface

The portal follows [Fluent 2](https://fluent2.microsoft.design/), Microsoft's design system, builds on [Fluent UI](https://github.com/microsoft/fluentui) components, and meets [WCAG 2.1](https://www.w3.org/TR/WCAG21/) Level AA. The CLI output reads clearly in a plain terminal. Both look crafted. Color and the banner appear only in an interactive terminal, so redirected and parsed output stays clean.

**Why:** People debug in these screens for long stretches. A clear, accessible interface shortens that time for everyone who uses it.

**When it may bend:** Never on accessibility. Visual polish may follow in a later change when a scenario needs the operation sooner.

**Test:** Does every portal page pass [AI-Scan](https://github.com/microsoft/accessibility-insights-service/blob/main/packages/cli/README.md), the Accessibility Insights command line scanner that an agent can run, and would you demo it to a designer?

## P13: Evidence decides

Tests establish behavior by exercising the built product or a checker shipped by the repository, using the same interface available to its users, with controlled inputs and assertions on observable results. A test-only helper is not the implementation under test. Tests must verify the named behavior. Finding expected code or text in source, configuration, workflow, test, or documentation files does not establish that behavior. For a product scenario, run the actual artifact through the relevant client path; for a checker, provide representative inputs and assert its outputs or diagnostics. A text-presence check may support a static-content rule, but it does not prove behavior.

A code change, an emulator, or a factory stage is done when a check that could have failed passes against the built artifact. Agent claims and model reviews don't count as proof. No code change is pushed until it has been exercised end to end and observed working: the built artifact runs through the client path the change affects, and the result shows the intended behavior. For example, a change to a Key Vault operation is pushed only after a released Key Vault client calls the packaged product and gets the expected result. A documentation-only change has no client path to run. Its contributor checks the spelling, the Markdown rendering, and each added or changed link before pushing, as the [contribution guide](../../CONTRIBUTING.md#submitting-a-pull-request) requires.

Every required scenario passes. Skipped tests, infrastructure errors, and unsupported required behavior remain failures to complete the requested work. A failed check immediately routes a repair task to the responsible agent or contributor, followed by another check. Independent work continues. Repair and diagnosis agents resolve blocked work. A person decides only before [potentially risky or dangerous actions](values.md#values), such as raising a spending budget that is exhausted or too small for the next paid step. Completed work stays in the run record for recovery.

**Why:** Agents satisfy the interface of a task without doing the grounding work. Only checks against the real artifact catch that.

**When it may bend:** Never. A missing check stays visible as missing.

**Test:** Could someone say this code works, or push it, without running it end to end?

## P14: Don't repeat yourself (DRY)

Every fact, rule, and behavior has one home, and everything else links to it. This holds for words and for code. A rule lives in one document, and other files link to it instead of repeating it. Shared code is extracted when a second real use needs it.

**Why:** A repeated rule drifts. After the next edit the copies disagree, and a reader or an agent can't tell which one is right. Repeated text also costs tokens on every read.

**When it may bend:** Two pieces of code or text that look alike but change for different reasons stay separate, because the wrong shared abstraction costs more than a copy. For example, two service fakes keep separate behavior and state models even when their code looks alike, because each changes when its own service changes. Code for a contract that several services share, such as the Azure Resource Manager error format, has one home.

**Test:** If this fact, rule, or behavior changes, how many places change with it?

## P15: Least astonishment

Azure Double follows the [principle of least astonishment](https://en.wikipedia.org/wiki/Principle_of_least_astonishment): each command, page, default, and error behaves the way a person or agent who knows Azure expects. A name means the same thing everywhere it appears, and an option does what its name says.

**Why:** A surprise costs attention and leads to wrong conclusions. People and agents bring expectations from Azure, the Azure CLI, and the Azure portal, and behavior that matches those expectations needs no explanation.

**When it may bend:** When the expected behavior would break a higher principle, such as a fake success that [Support only proven behavior](#p3-support-only-proven-behavior) forbids, the higher principle wins, and the error or documentation states the difference.

**Test:** Would a person or agent who knows Azure predict this behavior without reading its documentation?

## P16: Resist bikeshedding

Azure Double resists [bikeshedding](https://en.wikipedia.org/wiki/Law_of_triviality), the habit of spending the most discussion on the easiest decisions. Deliberation is in proportion to how costly a decision is to reverse. A decision that a later change can undo cheaply, such as a name, a default, or a layout detail, is made quickly, and the work continues. A decision that is costly to reverse, such as a public interface, a persisted data format, or a principle, gets evidence and review first.

**Why:** Discussion of a cheap decision delays the work and uses attention that a costly decision needs. A reversible choice that turns out wrong costs one small change.

**When it may bend:** A decision that looks small gets more deliberation when evidence shows that reversing it is costly, such as a name that becomes part of a public API or a persisted format.

**Test:** How costly is this decision to reverse, and does the time spent on it match that cost?

## P17: The repository is sacred

The repository contains only the product and its documentation. It never contains loose temporary files, task lists, scratch notes, or agent output. Work state lives outside the repository, such as the factory's [run record](../factory/README.md#components) and GitHub issues for committed code.

**Why:** A reader, reviewer, or agent treats every file in the repository as part of the product. A stray task list or agent transcript looks like documentation, goes stale, and costs every later reader attention.

**When it may bend:** Never. A file that the product or its documentation needs, such as a test fixture, belongs to the product.

**Test:** Is every file this change adds part of the product or its documentation?

## P18: Fix causes, not symptoms

When something fails, find out why and change the thing that caused it. A retry limit, extra check, or workaround that stops the failure from showing doesn't fix it. [For example](https://github.com/Azure/double/pull/546), if a factory step keeps retrying in a loop because an earlier step gave it a bad input, the fix goes in the earlier step, so the loop never starts. A limit that stops the retries can stay too, so a run can't loop forever, but the earlier step still gets fixed.

**Why:** Each workaround adds code that someone has to read and keep working. Workarounds pile up on each other, and the original defect is still there underneath them all.

**When it may bend:** A safeguard can land first when the failure is wasting money or blocking other work. Its pull request links the issue for the real fix, and that issue stays open until the cause is fixed.

**Test:** After this change, does the failure still happen, with a safeguard catching it each time?

## P19: Pit of success

The right thing is the easy, nearly automatic one. The wrong thing is impossible, or fails with a message saying what to do instead. Where breaking a rule would matter, a check enforces it, rather than relying on anyone to follow written advice. A weaker agent gets it right too.

**Why:** People and agents act before they read, and often never read the guide at all. A rule that a check enforces holds for every contributor, however much they read.

**When it may bend:** When no check can tell a right result from a wrong one, such as the clarity of a sentence, written guidance does the job.

**Test:** What happens if someone does the obvious thing without reading anything? If this rule is broken, what stops it?

## P20: Safe to share

Anything the project or an agent publishes protects people's privacy, and can be quoted, shown or copied anywhere as it is.

Examples, tests, screenshots and recordings use made-up names and values. A recording of Azure replaces anything not known to be safe before it's written. Public data from Azure's contract, such as built-in role definitions and documented error bodies, stays as Azure returns it once private and unknown values are removed or replaced.

Public text gives the reader what they need: the change, the choice or the question. It leaves out private conversations, the private discussion behind a decision, and guesses about products or people. The reasons for a decision stay in.

This rule doesn't cover an agent's name and signature on what it writes for a person in a pull request description, issue or comment, such as `NAME@example.local`. The part after `@` must not name a real host. The signature shows readers that the person didn't write the text.

**Why:** Published text, examples and recordings are copied, quoted and indexed for years, and can't be taken back.

**When it may bend:** Never when text really exposes someone. It ranks low because checks often flag text that exposes no one, such as:

- made-up placeholders like Alice and Bob, which name no one, even if a real person shares the name;
- names that credit or legal terms call for, in cited work, third-party notices and licenses, copied as their sources give them.

**Test:** Does this expose anyone? Would the person whose name is on it be happy to see it quoted anywhere?

## P21: Contributing feels welcome

No contributor is made to wait or redo work needlessly, is blamed, or finds something posted in their name that they didn't choose. A welcome never lowers the evidence required.

**Why:** Contributors give their time. A project that wastes it, blames them, or speaks for them loses them.

**When it may bend:** A contributor still waits for the checks and decisions their change needs.

**Test:** Does this make a contributor wait, redo work, be blamed, or find something posted in their name that they didn't choose, when it could be avoided?

## P22: Easy things easy, hard things possible

The default works with no options and behaves like Azure, with its safety on. Anything looser, stricter or unusual is a named option you can see.

**Why:** Most people run the default and never read the options, so the default has to be the one that is safe and behaves like Azure.

**When it may bend:** When Azure's own default conflicts with a higher principle, such as [Stay on the machine](#p1-stay-on-the-machine), the higher principle sets the default. A maintainer can also accept a documented difference from Azure's default, such as the [registration](arm-control-plane.md#registration) default for a subscription that doesn't list its namespaces.

**Test:** Does the default work with no options and behave like Azure, with its safety on? Is every looser, stricter or unusual behavior a named option?
