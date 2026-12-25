# Run acceptance suites against Azure

`cargo xtask acceptance-suite <suite> --azure <subscription> --test-tenant <tenant-id>` runs an acceptance suite's client tests against Azure instead of Azure Double. A case that passes shows that Azure gives the answer the suite expects from Azure Double. The client calls and the expected answers are the same in both runs, and only the setup differs.

Run it yourself, with your own Azure sign-in. Continuous integration doesn't run it and holds no Azure credential.

## Before you begin

You need:

- A Microsoft Entra tenant for tests, never one that holds real people or groups. Every run requires its ID in `--test-tenant`, and creates nothing unless the subscription is in that tenant. The task can't check that the tenant really is for tests.
- An Azure subscription in that tenant, in which you may create and delete resource groups and storage accounts. Azure can bill the subscription for what a run uses.
- For the `key-vault` suite, also the right to create and permanently delete key vaults, to assign roles in the subscription, and to create and permanently delete app registrations and service principals in the subscription's Microsoft Entra tenant.
- For the `managed-identity` suite, also the right to create and delete virtual machines, virtual networks, managed identities, and App Service plans and apps, to run commands on a virtual machine, to change an app's files, to create and permanently delete key vaults, to assign roles in the subscription, and to read service principals in the subscription's Microsoft Entra tenant. In West US 3, the subscription needs a quota of two Dsv4-family vCPUs and of one B1 instance of App Service.
- For a Graph suite, which is `graph` or `graph/python`, instead the right to create and permanently delete users, groups, app registrations, and service principals in the subscription's Microsoft Entra tenant, and to [grant tenant-wide admin consent](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/grant-admin-consent) to an application permission of Microsoft Graph. While such a suite runs, one of its applications can read the tenant's whole directory, also the people and groups that aren't the run's.
- The [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/install-azure-cli).
- [Podman](https://podman.io/docs/installation). On macOS, start its virtual machine with `podman machine start`.
- Rust, which [rustup](https://rustup.rs/) installs, and a clone of this repository. A run against Azure doesn't need a build of Azure Double. The Python image of the `key-vault` and `graph/python` suites is for x86-64 only, so on another processor Podman must be able to emulate x86-64.

Set up the subscription once:

1. Sign in to Azure. The command opens a browser:

   ```bash
   az login
   ```

2. Get the ID of your tenant for tests from whoever set it up, or from the **Overview** page of that tenant in the [Microsoft Entra admin center](https://entra.microsoft.com/). Don't take it from the subscription that you plan to use, because a wrong subscription then passes the check. Use it in place of `<tenant-id>` in the commands on this page.

   Then list the subscriptions of that tenant. Use the name or ID of one of them in place of `<subscription>`. If the list is empty, stop: don't use a subscription of another tenant.

   ```bash
   az account list --query "[?tenantId=='<tenant-id>'].{name:name, id:id}" --output table
   ```

3. Check that the suite's resource provider is registered in the subscription. A Graph suite has none, so skip this step and the next one for it. Replace `<provider>` with `Microsoft.KeyVault` for the `key-vault` suite, or with `Microsoft.Storage` for a storage suite. The `managed-identity` suite has five, so do this step and the next one for each of `Microsoft.Compute`, `Microsoft.KeyVault`, `Microsoft.ManagedIdentity`, `Microsoft.Network`, and `Microsoft.Web`. The command prints `Registered` when it is:

   ```bash
   az provider show --namespace "<provider>" --query registrationState --output tsv --subscription "<subscription>"
   ```

4. If the command printed something else, register the resource provider. `--wait` returns when the registration is finished:

   ```bash
   az provider register --namespace "<provider>" --wait --subscription "<subscription>"
   ```

## Run a suite

1. If you added a file to the suite, run `git add` on it. The run uses only the files that Git tracks, and stops if one of them, or a folder above it, is a symbolic link. Your other local files stay on your machine.

2. If you want to cite the run, commit your change first. The report holds the commit, and says whether tracked files had uncommitted changes. The [evidence instructions](../.github/instructions/evidence.md#azure-runs) say when a pull request needs a run, and what to cite.

3. From the repository root, run one of the suites in the table:

   ```bash
   cargo xtask acceptance-suite storage/blob --azure "<subscription>" --test-tenant "<tenant-id>"
   ```

   | Suite | Clients | Creates in Azure |
   |---|---|---|
   | `graph` | `Microsoft.Graph` for .NET | 2 users, 20 security groups, 2 Microsoft 365 groups, and 2 app registrations with service principals |
   | `graph/python` | `msgraph-sdk` for Python | The same objects as `graph` |
   | `key-vault` | `Azure.Security.KeyVault.Secrets` for .NET and `azure-keyvault-secrets` for Python | A resource group with one key vault, and an app registration with a service principal |
   | `managed-identity` | `Azure.Identity` and `Azure.Security.KeyVault.Secrets` for .NET, and `azure-identity` for Python | A resource group with one virtual machine, its disk and network, a user-assigned managed identity, one App Service plan and app, and one key vault |
   | `storage` | `Azure.Storage.Queues` for .NET | A resource group with one storage account |
   | `storage/blob` | `Azure.Storage.Blobs` for .NET | A resource group with one storage account |
   | `storage/javascript` | `@azure/storage-blob` and `@azure/storage-queue` for Node.js | A resource group with one storage account |

4. Read the result. The task prints a line for each case and then the path of the report. This run is shortened, and `<checkout>` replaces the path of the repository:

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

The task exits with status 0 when every case that the suite's `suite.toml` requires passed or was skipped, at least one case passed, and everything that the run created is deleted. Otherwise it exits with status 1.

The report is `target/acceptance-suite/<suite>/azure-report.json`, with a `/` in the suite's name written as `-`. The next `--azure` run of the same suite deletes it at the start, and writes a new one only if every test program of the suite finishes. Copy a report that you want to keep. The report holds:

- the commit, and whether tracked files had uncommitted changes
- the region, if the run had a resource group
- the date from one of Azure's answers before the first case, and the client versions
- each case's outcome, with the status and error code of each response to the case's own calls (the Python cases of the `managed-identity` suite have only the status)

It leaves out the requests that wait for the account, vault, or directory objects, empty the vault between tests, wait for Azure to purge a secret, or read Azure's clock. For the .NET Key Vault cases, it also leaves out Azure's refusals to set or restore a secret whose name was just purged. It doesn't hold the subscription, the tenant, the name of the account or vault, or the key or secret.

When a case fails, first find out which side is wrong. Azure's answer can show that the expected answer is wrong, and then Azure Double can have the same error.

## What a run creates and deletes

The diagram shows a run of a storage suite. The task creates the resource group only after the test program is built, and deletes it also when a later step fails:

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

A Graph suite needs no resource group. All it creates is in the tenant. For the other suites, the resource group is in West US 3. Its name is `azure-double-acceptance-` and 16 random hexadecimal digits. The storage account in it is Standard_LRS.

For the `key-vault` suite, the group holds a key vault instead of a storage account. The task also creates an app registration with the group's name, with a client secret, and its service principal. The service principal gets one role, `Key Vault Secrets Officer`, on that vault only. Azure keeps a deleted vault and a deleted app registration for a time, so the task deletes both permanently after it deletes the group.

For the `managed-identity` suite, the group holds a Linux virtual machine and an App Service app, because only a program inside Azure can reach the endpoints that give out a managed identity's tokens. The machine has a system-assigned and a user-assigned identity. It has no public IP address, so nothing on the internet can connect to it. The group also holds a key vault, and only the system-assigned identity gets a role on it, `Key Vault Secrets Officer`. The task deletes the vault permanently after it deletes the group. Azure deletes the identities' service principals with the identities.

The App Service app has a system-assigned identity of its own, which gets no role. The app has a public address while the run lasts, and answers every request there with an empty page, because App Service stops an app that doesn't answer. Only a signed-in user or application with rights on the app can change its files, because the task turns off the app's publishing passwords. App Service [keeps a deleted app for 30 days](https://learn.microsoft.com/en-us/azure/app-service/app-service-undelete), so that its owner can restore it. The task doesn't remove that copy, which holds the suite's programs, the test results, and the IDs that a program gets, and no secret.

For a Graph suite, the task creates objects whose names start with `azure-double-acceptance-` and 16 random hexadecimal digits. The two users are disabled, so nobody can sign in as them. The groups have at most one member each, a user or another group of the run. One application gets the Microsoft Graph permission `Directory.Read.All`, and the other gets no permission. The test program can't change the directory. Microsoft Entra ID keeps a deleted object for a time, so the task deletes each object, and then deletes it permanently. It deletes the applications first.

A Graph run signs in only as applications. Some cases of the `graph` suite use a signed-in user's token on Azure Double, and on Azure they use the token of the application that can read the directory. A pass in such a case doesn't show what Azure answers to a signed-in user.

The test program runs in a container, in the .NET SDK, Node.js, or Python image that the suite's Containerfile pins. It gets the account's addresses and key in environment variables, and no other credential. For the `key-vault` suite, it gets the vault's address, the tenant's ID, and the application's ID and secret instead. For a Graph suite, it gets the tenant's ID, the IDs and names of the run's objects, and the two applications' secrets. Your Azure CLI sign-in stays outside the container, so the program can use only the temporary account, vault, or applications. The task doesn't print or save a key or a secret. The `key-vault` suite has a .NET and a Python program, which run one after the other on the same vault and share one report.

The programs of the `managed-identity` suite run on the virtual machine instead, one after the other, in the same pinned images. The task sends each program's source to the machine through Azure Resource Manager, and the machine downloads Podman, the image, and the packages from the internet. Each program then runs in the App Service app too, which runs the same image. The task uploads the program's source to the app's own management site, with a token of your sign-in that stays on your machine. A program gets the tenant's ID, the vault's address, and the IDs of the identities. The task gives it no secret, and neither the machine nor the app gets your Azure CLI sign-in. App Service itself gives the app the value of `IDENTITY_HEADER`, which the program doesn't print or report.

The task passes the subscription to every Azure CLI command, so it doesn't use the CLI's default subscription. It creates users, groups, and app registrations in the tenant of the subscription you pass. It turns off the CLI's telemetry and version check for those commands.

A case that waits for a time limit, such as a message's expiration, fails if the wait takes more than two minutes. The task stops each test program that runs for more than 30 minutes.

## Clean up after an interrupted run

When you stop the task with Ctrl+C, it can't delete what it created. After a Graph run, follow only step 6. After another run, delete the resource group yourself:

1. Find the group's name. The task prints it, with the command that deletes it, before it creates the group. If you no longer have that output, list the groups that are left:

   ```bash
   az group list --query "[?starts_with(name, 'azure-double-acceptance-')].name" --output tsv --subscription "<subscription>"
   ```

   An empty list doesn't mean that a `key-vault` or `managed-identity` run left nothing. A deleted vault can outlast the group, and so can the application of a `key-vault` run, so also follow the steps for that suite.

2. Check that no other run is using the group. A run that hasn't ended has a group in this list too.

3. Delete the group. The command asks you to confirm, and returns when the group is deleted:

   ```bash
   az group delete --name "<group>" --subscription "<subscription>"
   ```

4. After a `key-vault` run, also delete the application permanently. It has the group's name. In the [Microsoft Entra admin center](https://entra.microsoft.com/), switch to the subscription's tenant, open **App registrations**, and search **All applications** for the group's full name. Delete the application, and then delete it permanently on the **Deleted applications** tab. Look on that tab also when the search finds nothing. Microsoft Entra ID permanently deletes a leftover deleted service principal after 30 days.

   If you don't know the group's name, leave the applications and the deleted vaults alone, and ask an administrator of the tenant to find out whose they are. A name that you find in a list can be another run's.

5. After a `key-vault` or `managed-identity` run, also purge the vault. Its name is `double` and the 16 digits at the end of the group's name. List the deleted vaults that are left:

   ```bash
   az keyvault list-deleted --resource-type vault --query "[?starts_with(name, 'double')].name" --output tsv --subscription "<subscription>"
   ```

   Then purge the run's vault:

   ```bash
   az keyvault purge --name "<vault>" --subscription "<subscription>"
   ```

6. After a Graph run, delete the run's users, groups, and app registrations permanently. Before the task creates them, it prints how their names start, which is `azure-double-acceptance-` and 16 hexadecimal digits, and the run's tag, which is `acceptance-run=` and 16 other digits. You need both, because a matching name alone doesn't show that the run created an object. If you no longer have that output, delete nothing, and ask an administrator of the tenant to find out whose objects these are. Tell them that one of the applications may still be able to read the whole directory.

   1. In the [Microsoft Entra admin center](https://entra.microsoft.com/), switch to the subscription's tenant. Search **All applications** under **App registrations**, then **All groups** and **All users**, for the start of the names that the task printed, with all 16 digits.
   2. Delete each object that has the run's tag, applications first, because one of them can read the whole directory. The tag is a value of `tags` in an application's **Manifest**, a group's description, or a user's job title. If an object's tag differs or you can't see it, leave the object alone, and ask an administrator of the tenant about it.
   3. On **Deleted applications**, **Deleted groups**, and **Deleted users**, permanently delete the objects that you just deleted. Leave everything else there alone. If the run had already deleted some of its objects, Microsoft Entra ID [permanently deletes those after 30 days](https://learn.microsoft.com/en-us/entra/architecture/recover-from-deletions).

The task also exits with status 1 and prints the group's name when it can't delete the group, or can't tell whether it created it. It tags the group with a random value of its own. When creating the group fails, it deletes a group of that name only if the group has that tag. The same is true for a `key-vault` run's application, service principal, and vault, for a `managed-identity` run's vault, and for everything a Graph run creates. The tag is in a user's job title and a group's description, because users and groups have no tags.

## Fix common errors

| Problem | Fix |
|---|---|
| An Azure CLI command fails and asks you to sign in | Run `az login`, and then run the suite again. |
| The task says that a resource provider's registration state isn't `Registered` | Run the `az provider register` command that the task prints. The task created nothing. |
| `podman` can't connect | Start Podman. On macOS, run `podman machine start`. |

The task replaces the subscription you passed with `<subscription>` in an error, but the Azure CLI's own message can still hold the subscription's ID. Remove it before you share the output.
