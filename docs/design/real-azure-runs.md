# Runs against real Azure

This proposal makes three additions to [runs of acceptance suites against Azure](../run-suites-against-azure.md): stricter privacy rules, one command that runs every suite, and a cost estimate. These tools are for contributors. The `azure-double` product never calls Azure ([Stay on the machine](principles.md#p1-stay-on-the-machine)).

## What exists

`cargo xtask acceptance-suite <suite> --azure <subscription> --test-tenant <tenant-id>` runs a suite against Azure. Nine suites can run this way. A run is opt-in, checks that the subscription is in the named tenant, tags and deletes what it creates, and checks a recording for private values before writing it. The [suite guide](../run-suites-against-azure.md) describes the command.

A run starts when a person has authorized runs in that subscription by name, as the [evidence rules](../../.github/instructions/evidence.md#azure-runs) require. Outside the factory, an agent may start such a run, but can't authorize itself. In a factory run, the operator starts every run against Azure, including `--all`, as the [reference-run rules](../factory/README.md#sources-and-expected-behavior) say.

The additions below aren't built.

## Stricter privacy rules

[`Recording::check`](../../factory/exchanges/src/lib.rs) refuses the run's private values in the encodings it reads, headers that the suite's rules don't list unless the whole value is a placeholder, and unlisted text with the form of a GUID, IP address, email address, host name, or encoded value. Ordinary words have none of these forms, so the check lets these through:

| What passes | Example |
|---|---|
| The name of a resource that the run didn't create | `resourceGroups/payroll-prod` in a resource ID |
| A tag name or value | `"tags": {"owner": "jane"}` |
| Free text | `"description": "Jane's Falcon test"`, or an error message that names another project's vault |

`Recording::check` also rejects the following, unless the value is a placeholder or the suite's `exchange-rules.json` lists it:

- **Resource names:** a resource group name or resource name in a resource ID. Provider namespaces and resource types are public and pass.
- **Tags:** a tag name or tag value, in a body or a header.
- **Free text:** the value of `displayName`, `description`, or metadata, and an error message. A listed error message can mark where a name goes, and only a placeholder or a listed value passes there. A suite's rules can name more free-text fields.

As with the rest of the check, a refused recording isn't written, and the error names the place and not the value. The rules need no value from a run, so the [test of committed recordings](../../xtask/src/acceptance_suite/tests.rs) applies them too. Free text in a field that no rule names still passes, so a person reads the recording's changes before committing them.

## Run every suite

`cargo xtask acceptance-suite --all --azure <subscription> --test-tenant <tenant-id>` runs every suite that can run against Azure, one at a time. It names the suites that it leaves out.

- It builds every program before it creates anything in Azure.
- Each suite runs as it does alone, with the same tenant check, cleanup, report, and recording.
- A failed test doesn't stop the other suites. A failed deletion stops the command, so that leftover resources don't pile up.
- It ends with each suite's result, and fails if a suite that can run against Azure failed or didn't run. It lists the suites that can't run against Azure separately, and they don't fail it.

The [requirements of every suite](../run-suites-against-azure.md#before-you-begin) apply, including a dedicated test tenant for `managed-identity`.

## Cost estimate

One file, `docs/real-azure-costs.toml`, holds a figure for each suite: its resources, region, estimated cost of one run in US dollars, and the date and [Azure Pricing Calculator](https://azure.microsoft.com/en-us/pricing/calculator/) options that a person used. `cargo xtask pages` refuses a figure in another currency, so the total adds like amounts. It generates the cost page, `docs/real-azure-costs.md`, from that file. The page says that prices vary by region and change over time.

Before a run creates anything, the command prints the estimate for each suite it runs, and their total. A missing figure, or one older than 90 days, prints a warning and the run goes on. A total with a missing figure is marked as incomplete. The estimate isn't a bill or a spending limit.

## Build order

Each addition is a small pull request, in this order. Tests use synthetic data and a fake Azure CLI, and none calls Azure.

| Addition | Tests that prove it |
|---|---|
| Privacy rules | A recording with an unlisted resource name, tag, or free text is refused. A listed one passes. |
| `--all` | Every suite with an Azure client runs. A failed test doesn't stop the next suite, and a failed deletion does. |
| Cost estimate | The estimate prints before the first create call. A missing or old figure warns, and the run goes on. A figure in another currency fails `cargo xtask pages`. |
