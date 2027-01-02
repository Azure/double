# Azure Compute scale sets

How the provider stores scale sets and answers their Resource Manager requests. Users read [Azure Compute](../../docs/services/compute/README.md); this page is for changing the code.

## Requests and storage

- [lib.rs](src/lib.rs) declares seven routes, the six scale set operations and the delete's operation result, and serves them on the Resource Manager host at `2026-03-01`.
- Each route declares its authorization action: `Microsoft.Compute/virtualMachineScaleSets/write`, `read`, or `delete`, and `Microsoft.Compute/operationResults/read` for the operation result.
- A create checks the model in one pass and answers `501` with a message that gives the first reason: a body that isn't JSON, Flexible orchestration, a profile field other than the storage, OS, and network profiles, then any other model the provider doesn't support.
- A new set answers `201` with the provisioning state `Creating` and a `Location` of the set's own URL. A poll of that URL returns the completed set, with no status envelope. A replace answers `200`.
- An update merges `sku.name` and `sku.capacity`, replaces `tags`, and refuses any other field. It writes only over the version it read, and reads again after a concurrent write, so it never undoes another write or brings back a deleted set.
- [sets.rs](src/sets.rs) keeps each set under its lowercase ID and takes part in Resource Manager's group deletion checks, so a group refuses its delete while it holds a set.
- A list page holds one set, and its `nextLink` carries the rest of the last ID as `continuation`: the name in a group's list, and the group and the name in the subscription's list.
- A delete records the set's version as an operation ID, and the operation result answers `204` for a recorded ID.

## Refusal messages

| Cause | Message |
|---|---|
| Another `api-version` | `Scale sets require api-version=2026-03-01.` |
| Another query parameter | `Scale sets don't support the query parameter '<name>'.` |
| A read of a missing set | `Azure Double only reads existing scale sets.` |
| A body that isn't JSON | `Scale sets require a JSON model.` |
| An update with `If-Match` or `If-None-Match` | `Azure Double doesn't support the <header> header on a scale set update.` |
| An update whose body isn't JSON | `Scale set updates require a JSON model.` |
| An update of another field, or with a value it can't apply | `Azure Double doesn't apply '<field>' from this scale set update.` |
| An update of a missing set | `Azure Double only updates existing scale sets.` |
| Flexible orchestration | `Azure Double doesn't support Flexible orchestrationMode.` |
| A profile field outside the storage, OS, and network profiles | `Azure Double doesn't support virtualMachineProfile.<field>.` |
| Any other unsupported model | `Azure Double supports Uniform scale sets in westus with a SKU, Manual upgrade policy and VM profile.` |
| An operation result that no delete recorded | `Unknown scale set delete operation.` |

Each answer has the status `501` and the error code `NotImplemented`.

## Answers not checked against Azure

No run has compared these answers with Azure. Each is a candidate for a case in [pack.json](../../tests/acceptance/compute/pack.json).

- The create's `201`, with the provisioning state `Creating` and `Retry-After: 1`.
- The delete's `202` and the operation result's `204`, and `204` for a set that doesn't exist.
- One set on each list page, and the order of the sets.
- The `501` for an update with another field, a precondition header, or a missing set.
- The cases that [suite.toml](../../tests/acceptance/compute/suite.toml) excludes, with the reason for each.
