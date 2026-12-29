# Maintainer rulings

Maintainers decided these questions once, so that nobody asks them again. Each is a general rule. A review or a triage that relies on one cites this page. A ruling doesn't override the [design principles](../../../../docs/design/principles.md), and it never waives a security, data-loss, legal, or licensing finding, a required test, or a required check. Only a maintainer adds or changes a ruling.

## Size

Size alone doesn't block one coherent slice of a service that the factory built. A review asks for a split only to help with a defect that it names.

## Timing

- A timing difference within measurement noise never needs a person.
- An operation on the local machine that is slower than before, but still faster than real Azure over the network, doesn't block.

This ruling doesn't relax a budget that the repository states or the checks that enforce it.

## Azure behavior

- Where no source settles what Azure's rule is, a change can ship when it documents the difference and links a follow-up issue that states precisely what is unknown and how to find out.
- Where a maintainer observed a behavior on real Azure, model what they observed. This settles which behavior to choose, not the [evidence](../../../instructions/evidence.md#emulator-behavior) that a pull request records for it.

## Comparisons with Azure

A comparison ignores a difference from Azure only when the difference is proven not to affect clients. A digest of fixed content is compared exactly, and a mask covers only the case that needs it.

## Fictional local data

Permissions that a fictional local seed grants, with no access to a real directory or resource, aren't permissions in Azure. Granting what a released client's commands need in such a seed doesn't need a person.

## Factory runs

A factory run that stopped or failed, and that someone finished by hand, doesn't block when the tests pass. File a factory bug that's precise enough to name the fault and the fix.

## Stacks

A question that a maintainer decided on one pull request of a stack isn't asked again on another pull request of that stack.
