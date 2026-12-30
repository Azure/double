# Maintainer rulings

Maintainers decided these questions once, so that nobody asks them again. Each is a general rule. A review or a triage that relies on one cites this page. A ruling doesn't override the [design principles](../../../../docs/design/principles.md), and it never waives a security, data-loss, legal, or licensing finding, or a required test or check that runs without real Azure. Only a maintainer adds or changes a ruling.

## Size

Size alone doesn't block one coherent slice of a service that the factory built. A review asks for a split only to help with a defect that it names.

## Timing

- A timing difference within measurement noise never needs a person.
- An operation on the local machine that is slower than before, but still faster than real Azure over the network, doesn't block.

This ruling doesn't relax a budget that the repository states or the checks that enforce it.

## Azure behavior

The bar is what the released clients need and what Microsoft's published specifications and documentation claim.

- Checking a behavior against real Azure is never guaranteed, so a missing check doesn't block.
- A recorded Azure answer counts as a source.
- An unchecked case ships when the change says that it's unchecked and links a follow-up issue that states precisely what is unknown and how to find out. No maintainer signs off each case.
- A reported difference is settled by finding which is wrong: Azure Double, Azure, or the documentation.
- Where a maintainer observed a behavior on real Azure, model what they observed.

These rulings decide which behavior to choose and what blocks. A pull request still names the source of each behavior, as [emulator behavior](../../../instructions/evidence.md#emulator-behavior) requires, and where an instruction file asks for a run on real Azure or rejects a recording as a source, the ruling decides and the file needs a fix.

## Comparisons with Azure

A comparison ignores a difference from Azure only when the difference is proven not to affect clients. A digest of fixed content is compared exactly, and a mask covers only the case that needs it.

## Fictional local data

Permissions that a fictional local seed grants, with no access to a real directory or resource, aren't permissions in Azure. Granting what a released client's commands need in such a seed doesn't need a person.

## Factory runs

A factory run that stopped or failed, and that someone finished by hand, doesn't block when the tests pass. File a factory bug that's precise enough to name the fault and the fix.

## Stacks

A question that a maintainer decided on one pull request of a stack isn't asked again on another pull request of that stack.
