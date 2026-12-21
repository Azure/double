# Open choices

The select-scope, discover-behavior, and build-the-fake steps follow these rules when their inputs leave a choice open, and when they answer a question another step routed back.

A run is unattended, and no one answers a question you ask the operator. A question in your reply routes back to scope or discovery, which answer it from these rules and their sources, so settle the choice yourself whenever these rules settle it, and ask only what they can't.

## Weigh the principles

Settle an open choice by weighing the [design principles](../../../docs/design/principles.md) and the [values and conflicts](../../../docs/design/values.md), and name each principle you rely on in the `reason`, `answer`, or `gaps` entry that records the choice, such as [Support only proven behavior](../../../docs/design/principles.md#p3-support-only-proven-behavior) or [Resist bikeshedding](../../../docs/design/principles.md#p16-resist-bikeshedding). When principles conflict, the lower number wins, as the principles document says. A choice that is cheap to reverse is made and recorded, and the run goes on.

## Match what clients observe

Azure Double is an emulator: it matches the behavior a released client observes, the requests it sends and the responses, errors, and state it reads back, not Azure's internal design. A question about how Azure implements something is settled by what a client can observe, and an internal detail no client observes is the fake's own choice, under [Work with the clients customers ship](../../../docs/design/principles.md#p4-work-with-the-clients-customers-ship) and [Fake only what tests need](../../../docs/design/principles.md#p8-fake-only-what-tests-need).

## Follow the maintainer's stated requirements

A requirement a maintainer states in the use case, such as an issue comment that says what clients must observe, is a choice the run follows. Treat it as the build's requirement unless it contradicts locked evidence: a scenario locked from Azure, a recorded Azure run, the service contract, documentation, or released-client analysis. Then the evidence wins, and the requirement stays in `unresolved` with the evidence that contradicts it. A requirement without independent Microsoft evidence doesn't lock a scenario, so Azure validation stays open, but that is no reason to stop or to ask whether to go on: [Evidence decides](../../../docs/design/principles.md#p13-evidence-decides) keeps the requirement open, and [Least astonishment](../../../docs/design/principles.md#p15-least-astonishment) favors what the maintainer asked for.
