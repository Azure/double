# Run acceptance suites against Azure

`cargo xtask acceptance-suite <suite> --azure <subscription>` runs an acceptance suite's client tests against Azure instead of Azure Double. A case that passes shows that Azure gives the answer the suite expects from Azure Double. The client calls and the expected answers are the same in both runs, and only the setup differs.

Run it yourself, with your own Azure sign-in. Continuous integration doesn't run it and holds no Azure credential.

## Before you begin

You need:

- An Azure subscription in which you may create and delete resource groups and storage accounts. Azure can bill the subscription for what a run uses.
- The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/install-azure-cli).
- [Podman](https://podman.io/docs/installation). On macOS, start its virtual machine with `podman machine start`.
- Rust, which [rustup](https://rustup.rs/) installs, and a clone of this repository. A run against Azure needs neither an x86-64 processor nor a build of Azure Double.

Set up the subscription once:

1. Sign in to Azure. The command opens a browser:

   ```bash
   az login
   ```

2. Find the subscription's name or ID. Use it in place of `<subscription>` in the commands on this page:

   ```bash
   az account list --output table
   ```

3. Check that `Microsoft.Storage`, the resource provider that creates storage accounts, is registered in the subscription. The command prints `Registered` when it is:

   ```bash
   az provider show --namespace Microsoft.Storage --query registrationState --output tsv --subscription "<subscription>"
   ```

4. If the command printed something else, register the resource provider. `--wait` returns when the registration is finished:

   ```bash
   az provider register --namespace Microsoft.Storage --wait --subscription "<subscription>"
   ```

## Run a suite

1. If you want to cite the run, commit your change first. The report holds the commit, and says whether tracked files had uncommitted changes.

2. From the repository root, run one of the suites in the table:

   ```bash
   cargo xtask acceptance-suite storage/blob --azure "<subscription>"
   ```

   | Suite | Clients | Creates in Azure |
   |---|---|---|
   | `storage` | `Azure.Storage.Queues` for .NET | A resource group with one storage account |
   | `storage/blob` | `Azure.Storage.Blobs` for .NET | A resource group with one storage account |
   | `storage/javascript` | `@azure/storage-blob` and `@azure/storage-queue` for Node.js | A resource group with one storage account |

3. Read the result. The task prints a line for each case and then the path of the report. This run is shortened, and `<checkout>` replaces the path of the repository:

   ```console
   ...
   Creating the resource group azure-double-acceptance-107fa19375a85621, which this run deletes when it ends. If you stop the run, delete the group with: az group delete --name azure-double-acceptance-107fa19375a85621 --subscription <subscription>
   skipped arm-create-storage-account: The case calls Resource Manager, and the Azure run gives the driver only the key of a temporary account.
   skipped arm-list-storage-account-keys: The case calls Resource Manager, and the Azure run gives the driver only the key of a temporary account.
   passed container-create: The released Blob client matched the expected result.
   passed container-list-finds-created: The released Blob client matched the expected result.
   ...
   passed common-shared-key-blob-flow: The released Blob client matched the expected result.
   Report: <checkout>/target/acceptance-suite/storage-blob/azure-report.json
   ```

## Read the result

Each case has one of three outcomes:

| Outcome | Meaning |
|---|---|
| `passed` | Azure gave the expected answer. |
| `failed` | Azure gave another answer, or the case couldn't finish. The line gives the reason. |
| `skipped` | The run against Azure leaves the case out, and the line gives the reason. It shows nothing about Azure's answer. |

The task exits with status 0 when every case that the suite's `suite.toml` requires passed or was skipped, at least one case passed, and the resource group is deleted. Otherwise it exits with status 1.

The report is `target/acceptance-suite/<suite>/azure-report.json`, with a `/` in the suite's name written as `-`. The next `--azure` run of the same suite deletes it at the start, and writes a new one only if the test program finishes. Copy a report that you want to keep. The report holds:

- the commit, and whether tracked files had uncommitted changes
- the region, the date from Azure's first answer, and the client versions
- each case's outcome, with the status and error code of each response to the case's own calls

It leaves out the requests that wait for the account or read Azure's clock. It doesn't hold the subscription, the account's name, or the key.

When a case fails, first find out which side is wrong. Azure's answer can show that the expected answer is wrong, and then Azure Double can have the same error.

## What a run creates and deletes

The diagram shows a run. The task creates the resource group only after the test program is built, and deletes it also when a later step fails:

```mermaid
sequenceDiagram
    participant T as cargo xtask
    participant C as Azure CLI
    participant A as Azure
    participant P as Test program
    T->>T: Build the test program
    T->>C: Create a resource group and a storage account
    C->>A: Create them with your sign-in
    T->>P: Start with the account's addresses and key
    P->>A: Make the suite's client calls
    P-->>T: Each case's outcome
    T->>C: Delete the resource group
    alt Azure deletes the group
        T->>T: Exit with the suite's result
    else The deletion fails
        T->>T: Print the group's name and exit with status 1
    end
```

The resource group is in East US. Its name is `azure-double-acceptance-` and 16 random hexadecimal digits. The storage account in it is Standard_LRS.

The test program runs in a container, in the .NET SDK or Node.js image that the suite's Containerfile pins. It gets the account's addresses and key in environment variables, and no other credential. Your Azure CLI sign-in stays outside the container, so the program can use only the temporary account. The task doesn't print or save the key.

The task passes the subscription to every Azure CLI command, so it doesn't use the CLI's default subscription. It turns off the CLI's telemetry and version check for those commands.

A case that waits for a time limit, such as a message's expiration, fails if the wait takes more than two minutes. The task stops a test program that runs for more than 30 minutes.

## Clean up after an interrupted run

When you stop the task with Ctrl+C, it can't delete the resource group. Delete the group yourself:

1. Find the group's name. The task prints it, with the command that deletes it, before it creates the group. If you no longer have that output, list the groups that are left:

   ```bash
   az group list --query "[?starts_with(name, 'azure-double-acceptance-')].name" --output tsv --subscription "<subscription>"
   ```

2. Check that no other run is using the group. A run that hasn't ended has a group in this list too.

3. Delete the group. The command asks you to confirm, and returns when the group is deleted:

   ```bash
   az group delete --name "<group>" --subscription "<subscription>"
   ```

The task also exits with status 1 and prints the group's name when it can't delete the group, or can't tell whether it created it. It tags the group with a random value of its own. When creating the group fails, it deletes a group of that name only if the group has that tag.

## Fix common errors

| Problem | Fix |
|---|---|
| An Azure CLI command fails and asks you to sign in | Run `az login`, and then run the suite again. |
| The task says that the `Microsoft.Storage` registration state isn't `Registered` | Run the `az provider register` command that the task prints. The task created nothing. |
| `podman` can't connect | Start Podman. On macOS, run `podman machine start`. |

The task replaces the subscription you passed with `<subscription>` in an error, but the Azure CLI's own message can still hold the subscription's ID. Remove it before you share the output.
