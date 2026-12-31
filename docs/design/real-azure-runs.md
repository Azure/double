# Runs against real Azure

This proposal describes one opt-in way to run any test or check against real Azure: one switch, one set of limits, one cost page, one place in the code that starts such runs, and one set of privacy rules for what a run writes. These tools are for contributors. The `azure-double` product never calls Azure ([Stay on the machine](principles.md#p1-stay-on-the-machine)).

The parts that are built are the [`--azure` option of the suite command](../run-suites-against-azure.md) and the [recording rules and privacy check](../../factory/exchanges/src/lib.rs). [Paths to Azure](#paths-to-azure) describes them. Everything else on this page is design.

## Limits

These limits apply to every run that this design covers.

- A run starts only when the person who starts it asks for it on the command line. No environment variable, configuration file, default, or continuous integration job turns it on.
- A run uses only a test subscription that Microsoft doesn't own and that holds no production resources. Its Microsoft Entra tenant is a tenant for tests that holds no real people or groups.
- A person authorizes runs in the subscription by name. An agent can't authorize itself, and a signed-in Azure CLI authorizes nothing, as the [evidence rules](../../.github/instructions/evidence.md#azure-runs) state.
- A run deletes what it creates, and purges what Azure keeps after deletion where Azure allows it.
- The run shows its estimated cost before it creates anything. A run whose estimate is unknown doesn't start.
- Nothing from a run is written to a file or the terminal until secrets are removed and identifiers are replaced.

Code can check some of these limits and not others. The tenant check, the confirmation, the cleanup, and the privacy rules are checked. Code can't tell who owns a subscription or whether a resource is production, so the confirmation asks the person to state both.

## Paths to Azure

| Path | What calls Azure | What turns it on |
|---|---|---|
| Suite command | The host's Azure CLI and each suite's test programs | `--azure` and `--test-tenant` |
| Test program run by hand | The program, with credentials from the environment | Environment variables |
| Factory reference run | An operator, with their own Azure tools | A written authorization |
| One-off check | A person, with their own tools | Nothing shared |

### The suite command

`cargo xtask acceptance-suite <suite> --azure <subscription> --test-tenant <tenant-id>` is the only code that creates Azure resources. It accepts `--azure` only for a suite that has an Azure client ([acceptance_suite.rs:430](../../xtask/src/acceptance_suite.rs#L430)). Nine suites have one: `graph`, `graph/python`, `event-hubs`, `key-vault`, `managed-identity`, `service-bus`, `storage`, `storage/javascript`, and `storage/blob` ([acceptance_suite.rs:113-379](../../xtask/src/acceptance_suite.rs#L113)). The `app-configuration` suite has none ([acceptance_suite.rs:379](../../xtask/src/acceptance_suite.rs#L379)).

The command works as follows.

- It runs the Azure CLI as a child process, with CLI telemetry and the version check turned off ([azure.rs:34-39](../../xtask/src/acceptance_suite/azure.rs#L34), [azure.rs:817](../../xtask/src/acceptance_suite/azure.rs#L817)).
- It checks that the subscription is in the named tenant before it creates anything ([azure.rs:613](../../xtask/src/acceptance_suite/azure.rs#L613)).
- It creates resources in `westus3` ([azure.rs:42](../../xtask/src/acceptance_suite/azure.rs#L42)). The four committed recordings state `eastus`, as in the [Key Vault recording](../../tests/acceptance/key-vault/azure-exchanges.json).
- It tags what it creates with `acceptance-run` ([azure.rs:57](../../xtask/src/acceptance_suite/azure.rs#L57)), and deletes it, also after a failure ([azure.rs:850](../../xtask/src/acceptance_suite/azure.rs#L850), [azure.rs:1100](../../xtask/src/acceptance_suite/azure.rs#L1100)).
- It creates a storage account with the `Standard_LRS` SKU ([azure.rs:1070](../../xtask/src/acceptance_suite/azure.rs#L1070)), a virtual machine of size `Standard_D2s_v4` ([machine.rs:198](../../xtask/src/acceptance_suite/azure/machine.rs#L198)), and a `B1` App Service plan ([app.rs:96](../../xtask/src/acceptance_suite/azure/app.rs#L96)).
- It gets tokens for Microsoft Graph and for App Service sites with `az account get-access-token` ([azure.rs:750](../../xtask/src/acceptance_suite/azure.rs#L750)), runs programs on the virtual machine with `az vm run-command` ([machine.rs:250](../../xtask/src/acceptance_suite/azure/machine.rs#L250)), and runs each test program in a container that receives keys or application secrets in environment variables ([azure.rs:1182](../../xtask/src/acceptance_suite/azure.rs#L1182)).
- It prints what it creates ([azure.rs:955](../../xtask/src/acceptance_suite/azure.rs#L955)). It shows no cost estimate and asks for no confirmation.

### Test programs run by hand

Each test program chooses Azure from environment variables, so a person who sets them can run a program against Azure without the suite command and its checks:

- Graph: [Azure.cs:90](../../tests/acceptance/graph/Azure.cs#L90) and [run_azure.py:159](../../tests/acceptance/graph/python/run_azure.py#L159).
- Key Vault: [Azure.cs:315](../../tests/acceptance/key-vault/dotnet/Azure.cs#L315) and [run_azure.py:44](../../tests/acceptance/key-vault/run_azure.py#L44).
- Managed identity: [Azure.cs:39](../../tests/acceptance/managed-identity/dotnet/Azure.cs#L39) and [run_azure.py:35](../../tests/acceptance/managed-identity/python/run_azure.py#L35).
- Event Hubs and Service Bus: [event-hubs/Program.cs:940](../../tests/acceptance/event-hubs/Program.cs#L940) and [service-bus/Program.cs:2873](../../tests/acceptance/service-bus/Program.cs#L2873).
- Storage: [Program.cs:115](../../tests/acceptance/storage/Program.cs#L115), [blob/Program.cs:149](../../tests/acceptance/storage/blob/Program.cs#L149), and [fixture.mjs:17](../../tests/acceptance/storage/javascript/fixture.mjs#L17).

### Factory reference runs and one-off checks

The factory has no code that runs a reference check. An operator authorizes one with a target and spending and runs it with their own Azure tools ([principles.md:13](principles.md#p1-stay-on-the-machine), [references.schema.json](../../factory/workflows/schemas/references.schema.json), [write-and-validate-scenarios.md:9](../../factory/prompts/service-build/write-and-validate-scenarios.md)). The App Configuration questions in [#1117](https://github.com/Azure/double/issues/1117) are one-off checks with no tool.

Two things look like Azure calls and aren't. The CI workflow signs the Azure CLI in to Azure Double ([ci-github-action.yml:105-107](../../.github/workflows/ci-github-action.yml#L105)). The client endpoint probes run in a pod with no network ([client_endpoints.rs:5](../../xtask/src/client_endpoints.rs#L5), [client_endpoints.rs:170](../../xtask/src/client_endpoints.rs#L170)).

### What a run writes

- The command keeps exchanges in memory until it has checked them, and the container engine keeps no log ([azure.rs:1155](../../xtask/src/acceptance_suite/azure.rs#L1155), [azure.rs:1182](../../xtask/src/acceptance_suite/azure.rs#L1182)).
- A test program's standard error goes to the terminal unchanged ([azure.rs:1160](../../xtask/src/acceptance_suite/azure.rs#L1160)).
- The report has the names and settings of the run replaced ([azure.rs:328](../../xtask/src/acceptance_suite/azure.rs#L328)) and is written before the recording is checked ([azure.rs:551](../../xtask/src/acceptance_suite/azure.rs#L551)).
- The recording is written only when [`Recording::check`](../../factory/exchanges/src/lib.rs#L527) accepts it ([azure.rs:351](../../xtask/src/acceptance_suite/azure.rs#L351)). The check refuses the run's private values in the encodings that [`Search::holds`](../../factory/exchanges/src/private.rs#L99) reads, headers that the suite's rules don't list, and unlisted values with the form of a GUID, IP address, email address, host name, or encoded value ([private.rs:214](../../factory/exchanges/src/private.rs#L214)).
- A name with none of these forms, such as a resource group that the run didn't create or a tag value, passes.
- Only the capture and the unit tests call `Recording::check`. No lint or test runs it on the committed recordings.
- Other committed Azure captures aren't recordings: [public-locations.json](../../crates/azure-double-arm/src/public-locations.json), [cloud-metadata.json](../../tests/acceptance/client-endpoints/python/cloud-metadata.json), and response text in [stand_in.py](../../tests/acceptance/client-endpoints/python/stand_in.py).

## One opt-in and one gate

A new module, `xtask/src/real_azure/`, is the gate: the only code that runs the Azure CLI against Azure or hands Azure credentials to a test program ([Don't repeat yourself (DRY)](principles.md#p14-dont-repeat-yourself-dry)). The function that starts the Azure CLI is private to the module, so other code can't call it.

The switch is `--azure <subscription> --test-tenant <tenant-id>`, the same on every command that can reach Azure ([Least astonishment](principles.md#p15-least-astonishment)). The gate takes a list of declared items, each a suite or a check, and does the following in order.

```mermaid
flowchart TD
    A["Command with --azure and --test-tenant"] --> B["Read each item's declared resources"]
    B --> C["Build images and compute the estimate"]
    C --> D{"Every figure filled in?"}
    D -- no --> X["Stop: nothing is created"]
    D -- yes --> E["Print limits, plan, estimate, and confirmation code"]
    E --> F{"Confirmed?"}
    F -- no --> X
    F -- yes --> G["Check the subscription's tenant"]
    G -- wrong tenant --> X
    G --> H["Create resources, run the item, delete resources"]
    H --> I["Scrub and anonymize"]
    I --> J["Write output, report, and recording"]
```

In a terminal, the person types the confirmation code. Without a terminal, the command takes `--confirm <code>`, and without that option it prints the estimate and code and exits. The code is a digest of the plan and the cost figures, so a code from another plan or price list is refused. This gives agents and scripts the same steps as people ([Ergonomic for agents, clear to people](principles.md#p6-ergonomic-for-agents-clear-to-people)). The code proves that the caller saw this estimate. It doesn't replace a person's authorization.

Each item declares its resources in an `azure-resources.toml` file beside its `suite.toml` or `check.toml`: resource type, SKU, region, count, and the longest time the resource exists. The gate creates only declared resources. The Key Vault items declare `eastus`, as [#1176](https://github.com/Azure/double/issues/1176) asks.

A factory reference run or a one-off check becomes a declared item: a folder with `check.toml`, `azure-resources.toml`, and a program that the gate runs in a container. A reference run's result cites the gate's report.

## Detect a call that bypasses the gate

No check can find every bypass: a person with an Azure sign-in can call Azure with any tool. Three checks cover the paths in this repository.

| Check | What it refuses | What it can't see |
|---|---|---|
| Module privacy | Rust code outside the gate calling its CLI runner | A new process that another module starts |
| Source rule in `cargo xtask lint` | New code outside the gate that starts Azure tools | A command built from pieces |
| Test program guard | Azure settings without the gate's run ID | A person who also sets the run ID |

- The source rule reads tracked Rust, script, and test program files, like the [cloud name rule](../../xtask/src/content/cloud_names.rs#L1) reads Rust literals. It reports a process start of `az` or `azd`, and an Azure credential type, outside an allow list. The list names the gate, the test programs, and the container scripts that sign in to Azure Double. Each entry states why.
- The gate sets `AZURE_DOUBLE_REAL_AZURE_RUN` to a new run ID in each container, virtual machine, and app that it starts. A test program that has Azure settings and no run ID exits before its first request.
- Dev containers and continuous integration hold no Azure credential, as the [evidence rules](../../.github/instructions/evidence.md#azure-runs) state.

## Cost page

The page is `docs/real-azure-costs.md`. `cargo xtask pages` generates it from the `azure-resources.toml` files and one figures file, `docs/real-azure-costs.toml`, and `cargo xtask pages --check` fails when it is stale ([pages.rs](../../xtask/src/pages.rs#L1)).

A person fills the figures file from the [Azure Pricing Calculator](https://azure.microsoft.com/en-us/pricing/calculator/). Each figure has the resource type, SKU, region, unit (per hour or per run), amount, currency, the date the person read it, and a link to the saved calculator estimate. The repository holds no price that a person didn't read from the calculator.

An item's estimate is the sum over its resources of the figure times the count, and times the declared longest time for an hourly figure. A resource with no charge still has a figure of zero with a date, so a missing figure is never read as free. The page has one row for each suite and check and a total for all of them:

| Item | Resources | Region | Estimate per run | Figures read on |
|---|---|---|---|---|
| _suite or check_ | _type, SKU, count, longest time_ | _region_ | _fill in_ | _fill in_ |
| All items | | | _fill in_ | _oldest date_ |

The estimate is an upper bound on the declared resources, not a bill. It leaves out charges that the figures don't list, and resources that a failed deletion leaves behind. The run's last lines say how long each resource existed and name each one that may remain.

## Run everything

`cargo xtask azure-runs --azure <subscription> --test-tenant <tenant-id>` runs every declared suite and check. `--only <name>` selects some of them.

1. The command builds every program and image. A build failure stops it before Azure.
2. It prints each item, its resources, region, and estimate, the total, the age of the oldest figure, the limits, and the confirmation code. It lists the suites with no Azure client and why.
3. After confirmation, it runs the items one at a time. Each item deletes its resources before the next starts.
4. A failed item doesn't stop the others. A failed deletion stops the run, so that leftover resources don't accumulate.
5. It prints each item's result, the resources that may remain, and the report paths, and exits with status 1 if any item failed.

The suite command keeps running one suite, through the same gate.

## Privacy

Everything that a run writes to a file or the terminal goes through one writer in the gate: program output, errors, reports, and recordings. It removes secrets first, then replaces identifiers, then checks the result. When a check fails, the writer writes nothing and names the place, not the value ([The repository is sacred](principles.md#p17-the-repository-is-sacred)).

### Secrets

The writer refuses a secret of the run in any encoding, as `Search::holds` reads it. It redacts the headers that the rules list, and replaces the values of secret fields and query parameters, such as `connectionString`, `primaryKey`, `access_token`, and the `sig` of a shared access signature, with `{secret}`. A value that looks like a secret and that no rule covers stops the write.

### Placeholder map

The writer builds one map for each case, from the value to a numbered placeholder such as `{subscription-1}`, `{resource-group-1}`, or `{name-2}`. The map holds:

- every name and ID that the run created or was given;
- every value that the resource ID, tag, host name, and free-text rules find.

A value keeps its placeholder everywhere in the case. Numbers follow first appearance in exchange order: target, then headers by name, then body. Runs against Azure and against Azure Double apply the same rules, so the two get the same numbers ([Evidence decides](principles.md#p13-evidence-decides)). A rules file turns on numbering, so a committed recording with unnumbered placeholders stays comparable until it is recorded again.

The map applies to the path, query string, header names and values, host names, and bodies. It matches without regard to case, longest value first. A name that someone chose, unlike a random run name, matches only as a whole path segment, host label, or field value, so a name such as `data` doesn't change other words.

For a percent-encoded value or a JSON or XML escape, the writer replaces the value and keeps the encoding. It also decodes Base64 and hexadecimal. When it finds a mapped value only inside one of them, it replaces the whole encoded token with `{encoded-n}`. When it can't isolate the token, it writes nothing.

### Resource ID segments

The writer reads each resource ID, also one inside a query string, a header, or a JSON string.

| Segment | Rule |
|---|---|
| Value after `subscriptions` or `tenants` | `{subscription-n}` or `{tenant-n}` |
| Value after `resourceGroups` | The name convention, or `{resource-group-n}` |
| `providers/<namespace>` | Kept |
| Resource type | Kept |
| Resource name | The name convention, or `{name-n}` |
| Fixed name that a provider defines, such as `default` | Kept when the rules list it |
| Built-in role definition ID | Kept when the rules list it as public |
| Any other GUID | `{guid-n}` |

Public values include [Azure's built-in role IDs](https://learn.microsoft.com/en-us/azure/role-based-access-control/built-in-roles) and region names.

### Tags

[Azure tags](https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/tag-resources) are free text that anyone can set.

- Every tag value is replaced with `{tag-value-n}`, unless the value is in the map, which then applies.
- Every tag name is replaced with `{tag-name-n}`, unless it is on an allow list.
- The allow list holds the run's `acceptance-run` tag and tag names that a provider applies, each with its documentation link. For [AKS](https://learn.microsoft.com/en-us/azure/aks/use-tags), an entry is the prefix `aks-managed-`.
- An allowed name keeps only the name. Its value follows the value rules, unless the entry lists public values for it.
- A resource ID inside a tag name or value follows the resource ID rules first.

### Names built by convention

Some services build a name from other names. AKS names its node resource group [`MC_{resourceGroupName}_{clusterName}_{location}`](https://learn.microsoft.com/en-us/azure/aks/faq). The rules hold each such template with its source link. The writer fills the template from mapped names, so the recording keeps the form: `MC_{resource-group-1}_{name-1}_eastus`. The region stays because it is public.

The writer matches filled templates against text. It doesn't split a name at `_`, because a resource group or cluster name can hold `_`. A name that doesn't match a filled template is an ordinary name.

Host names work the same way. A rule lists each public suffix, such as `.queue.core.windows.net` or `.vault.azure.net`, and the writer keeps it and replaces the label before it. A host name under no listed suffix stops the write unless the rules list it.

### Free text

Pattern checks can't find a person's name or a project's name in a sentence. The writer therefore limits what it records:

- A recording holds only responses about what the run created. A list response with any other item stops the write.
- The writer applies the map and the pattern checks to every string, including error messages.
- A field that holds free text, such as `description`, `displayName`, or a metadata value, is kept only when its text is one that the suite sent in the same case or one that the rules list. Otherwise it becomes `{text-n}`.
- Error messages from Azure stay, because Azure Double reproduces them. A person reads them before the recording is committed.

A person reads every changed recording before committing it.

## Check committed recordings

A rule in `cargo xtask lint` reads every tracked file recorded from Azure, with no private values of a run:

- each `azure-exchanges.json` with the `exchange-rules.json` beside it, through `Recording::check`;
- each other capture that a list in the rule names, through the same pattern, tag, and resource ID checks;
- `azure-report.json` files and unlisted files under a `captures` folder are refused.

The rule fails on a GUID, address, email address, host name, encoded value, resource ID name, tag, or secret field that no rule allows. It can't find a capture that follows no naming rule and isn't listed, or a private word with no recognizable form. Captures that are text in a program, such as those in `stand_in.py`, move to JSON files so the rule can read them.

## Build order

Each step is one small pull request. Its tests run the code and check what it does.

| Step | Change | Tests that prove it |
|---|---|---|
| 1 | Check committed recordings | A planted GUID, email, or secret field fails |
| 2 | One writer for output and reports | A fake program prints the subscription; none shows |
| 3 | Placeholder map and resource ID rules | Two runs with other values give equal recordings |
| 4 | Tag, name convention, and free-text rules | `MC_` names, `aks-managed-` tags, encodings |
| 5 | Resource declarations and cost page | Fixture figures total; a missing one is reported |
| 6 | Gate module with estimate and confirmation | A fake CLI sees no call without a valid code |
| 7 | Bypass rule and test program guard | Planted sources fail; a program with no ID exits |
| 8 | `cargo xtask azure-runs` | Fake CLI: all items listed; failed deletion stops |
| 9 | Checks for [#1117](https://github.com/Azure/double/issues/1117) | Each check runs against Azure Double |

Step 6 refuses a run with an empty figure, so a person fills the figures file in step 5. The tests use a fake CLI and synthetic data, and no test calls Azure.

## Open questions

1. Which person fills and refreshes the figures file, and how old can a figure be before the gate refuses it?
2. Should the gate refuse a subscription that holds a resource group without the `acceptance-run` tag, as a sign of other use? This needs an allow list for resource groups that Azure services create, such as an AKS node resource group.
3. Should the gate refuse Microsoft's own tenant IDs by a list, in addition to the person's statement?
4. Which region does each item other than Key Vault declare?
5. Should a subscription also need a marker that a person sets on it once, such as a tag, before any run?
6. Is replacing free text with `{text-n}` acceptable where a suite compares that text?
7. Are one-off checks worth committing as `check.toml` items, or is a report from a single run enough?
