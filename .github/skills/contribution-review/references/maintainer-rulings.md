# Maintainer rulings

Maintainers decided these questions once, so that nobody asks them again. Each is a general rule. A review that relies on one cites this page. A ruling doesn't override the [design principles](../../../../docs/design/principles.md), and it never waives a security, data-loss, legal, or licensing finding, or a required test or check that runs without real Azure. Only a maintainer adds or changes a ruling.

## Timing

A timing difference within measurement noise never needs a person. For example, a new service that adds 0.1 ms to the emulator's startup doesn't need a person.

This ruling doesn't relax a budget that the repository states or the checks that enforce it.

## Azure behavior

Where a maintainer observed a behavior on real Azure, model what they observed. A pull request still names the source of each behavior, as [emulator behavior](../../../instructions/evidence.md#emulator-behavior) requires. [Azure runs](../../../instructions/evidence.md#azure-runs) says when an unchecked case can merge.

## Comparisons with Azure

A comparison ignores a difference from Azure only when the difference is proven not to affect clients. A digest of fixed content is compared exactly, and a mask covers only the case that needs it.

## Fictional local data

Permissions that a fictional local seed grants, with no access to a real directory or resource, aren't permissions in Azure. Granting what a released client's commands need in such a seed doesn't need a person.

## Factory runs

When a factory run stops or fails because of a factory defect, open a pull request that fixes the defect before the service work is accepted. A reviewer asks for that pull request when it's missing. Filing a bug isn't enough. Finishing the run by hand still doesn't block when the tests pass.

## Stacks

A question that a maintainer decided on one pull request of a stack isn't asked again on another pull request of that stack.
