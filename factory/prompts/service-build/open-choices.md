# Open choices

The select-scope, discover-behavior, and build-the-fake steps follow these rules when their inputs leave a choice open, and when they answer a question another step routed back.

A run is unattended, and no one answers a question you ask the operator, so settle the choice yourself whenever these rules settle it. Only a step whose own prompt says its questions route back to scope or discovery asks one, and only what these rules and its inputs can't settle. Scope and discovery have no route back, so a question in their reply fails the attempt: they record what these rules and their sources can't settle as a gap, with the sources they read, and return the step's result.

## Weigh the principles

Settle an open choice by weighing the [design principles](../../../docs/design/principles.md) and the [values and conflicts](../../../docs/design/values.md), and name each principle you rely on in the `reason`, `answer`, or `gaps` entry that records the choice, such as [Support only proven behavior](../../../docs/design/principles.md#p3-support-only-proven-behavior) or [Resist bikeshedding](../../../docs/design/principles.md#p16-resist-bikeshedding). When principles conflict, the lower number wins, as the principles document says. A choice that is cheap to reverse is made and recorded, and the run goes on.

## Match what clients observe

Azure Double is an emulator: it matches the behavior a released client observes, the requests it sends and the responses, errors, and state it reads back, not Azure's internal design. A question about how Azure implements something is settled by what a client can observe, and an internal detail no client observes is the fake's own choice, under [Work with the clients customers ship](../../../docs/design/principles.md#p4-work-with-the-clients-customers-ship) and [Fake only what tests need](../../../docs/design/principles.md#p8-fake-only-what-tests-need). Where the sources leave what a client sees open, pick what a person or agent who knows Azure would predict without reading the fake's documentation, under [Least astonishment](../../../docs/design/principles.md#p15-least-astonishment).

## Stated requirements settle only supported choices

A requirement a maintainer states in the use case, such as an issue comment that says what clients must observe, settles a choice only among behaviors the sources support: a scenario locked from Azure, a recorded Azure run, the service contract, documentation, or released-client analysis. When those sources allow more than one behavior, the stated requirement picks among them. A requirement that no source supports is never built from the requirement alone, under [Support only proven behavior](../../../docs/design/principles.md#p3-support-only-proven-behavior): scope or discovery answering a question about it records a gap, a step that can route back sends it to discovery as a question, and the build keeps it open. A requirement the use case states is never a reason to stop or to ask. Build every locked scenario, and keep a requirement that no source supports in `unresolved` with its scenario open. Under [Evidence decides](../../../docs/design/principles.md#p13-evidence-decides), a person decides only before a risky or dangerous action, so missing evidence leaves the requirement open and visible rather than stopping the run.
