# Run acceptance suites against Azure

`cargo xtask acceptance-suite <suite> --azure <subscription> --test-tenant <tenant-id>` runs an acceptance suite's client tests against Azure instead of Azure Double. A case that passes shows that Azure gives the answer the suite expects from Azure Double. The expected answers are the same in both runs, and a run against Azure skips a case when Azure's rule is unresolved or when no run recorded Azure's answer. The setup and a few waits differ, and in Azure the Event Hubs suite repeats a canceled send up to four times.

Run it yourself, with your own Azure sign-in. First get the authorization that the [evidence instructions](../.github/instructions/evidence.md#azure-runs) require, because a working sign-in isn't enough. Continuous integration doesn't run it and holds no Azure credential.

## Before you begin

You need:

- A Microsoft Entra tenant for tests, never one that holds real people or groups. Every run requires its ID in `--test-tenant`, and creates nothing unless the subscription is in that tenant. The task can't check that the tenant really is for tests.
- An Azure subscription in that tenant, in which you may create and delete resource groups and what the suite creates in them, which the table in [Run a suite](#run-a-suite) lists. Azure can bill the subscription for what a run uses.
- For the `key-vault` suite, also the right to create and permanently delete key vaults, to assign roles in the subscription, and to create and permanently delete app registrations and service principals in the subscription's Microsoft Entra tenant.
- For the `event-hubs` and `service-bus` suites, also the right to assign roles in the subscription, and to create and permanently delete app registrations and service principals in the subscription's Microsoft Entra tenant.
- For the `managed-identity` suite, also the right to create and delete virtual machines, virtual networks, managed identities, and App Service plans and apps, to run commands on a virtual machine, to change an app's files, to create and permanently delete key vaults, to assign roles in the subscription, and to read service principals in the subscription's Microsoft Entra tenant. In West US 3, the subscription needs a quota of two Dsv4-family vCPUs and of one B1 instance of App Service. Run this suite only in a dedicated test tenant. Never run it in a production tenant or a Microsoft-owned corporate test tenant.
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

3. Check that the suite's resource provider is registered in the subscription. A Graph suite has none, so skip this step and the next one for it. Replace `<provider>` with `Microsoft.KeyVault` for the `key-vault` suite, with `Microsoft.EventHub` for the `event-hubs` suite, with `Microsoft.ServiceBus` for the `service-bus` suite, or with `Microsoft.Storage` for a storage suite. The `managed-identity` suite has five, so do this step and the next one for each of `Microsoft.Compute`, `Microsoft.KeyVault`, `Microsoft.ManagedIdentity`, `Microsoft.Network`, and `Microsoft.Web`. The command prints `Registered` when it is:

   ```bash
   az provider show --namespace "<provider>" --query registrationState --output tsv --subscription "<subscription>"
   ```

4. If the command printed something else, register the resource provider. `--wait` returns when the registration is finished:

   ```bash
   az provider register --namespace "<provider>" --wait --subscription "<subscription>"
   ```

## Run a suite

1. If you added a file to the suite, run `git add` on it. The run uses only the files that Git tracks, and stops if one of them, or a folder above it, is a symbolic link. Your other local files stay on your machine.

2. If you want to cite the run, commit your change first. The report holds the commit, and says whether tracked files had uncommitted changes. The [evidence instructions](../.github/instructions/evidence.md#azure-runs) say what to cite, and what to say about a case that you didn't check.

3. From the repository root, run one of the suites in the table:

   ```bash
   cargo xtask acceptance-suite storage/blob --azure "<subscription>" --test-tenant "<tenant-id>"
   ```

   | Suite | Clients | Creates in Azure |
   |---|---|---|
   | `event-hubs` | `Azure.Messaging.EventHubs` and `Azure.ResourceManager.EventHubs` for .NET | A resource group with three Event Hubs namespaces plus one temporary namespace for each of the three cases that delete one, and an app registration with a service principal |
   | `graph` | `Microsoft.Graph` for .NET | 2 users, 20 security groups, 2 Microsoft 365 groups, and 2 app registrations with service principals |
   | `graph/python` | `msgraph-sdk` for Python | The same objects as `graph` |
   | `key-vault` | `Azure.Security.KeyVault.Secrets` for .NET and `azure-keyvault-secrets` for Python | A resource group with one key vault, and an app registration with a service principal |
   | `managed-identity` | `Azure.Identity` and `Azure.Security.KeyVault.Secrets` for .NET, and `azure-identity` for Python | A resource group with one virtual machine, its disk and network, a user-assigned managed identity, one App Service plan and app, and one key vault |
   | `service-bus` | `Azure.Messaging.ServiceBus` and `Azure.ResourceManager.ServiceBus` for .NET | A resource group with three Service Bus namespaces, and an app registration with a service principal |
   | `storage` | `Azure.Storage.Queues` for .NET | A resource group with one storage account |
   | `storage/blob` | `Azure.Storage.Blobs` for .NET | A resource group with one storage account |
   | `storage/javascript` | `@azure/storage-blob` and `@azure/storage-queue` for Node.js | A resource group with one storage account |

4. Read the result. The task prints a line for each case, then the path of the report, and for a suite that saves one the path of [the recording](#the-recording). This run is shortened, `<checkout>` replaces the path of the repository, and `<tag>` replaces the run's tag:

   ```console
   ...
   Creating the resource group azure-double-acceptance-107fa19375a85621, tagged <tag>, which this run deletes when it ends. If you stop the run, check that the group has this tag, and then delete it with: az group delete --name azure-double-acceptance-107fa19375a85621 --subscription <subscription>
   skipped arm-create-storage-account: The case calls Resource Manager, and the Azure run gives the driver only the key of a temporary account.
   skipped arm-list-storage-account-keys: The case calls Resource Manager, and the Azure run gives the driver only the key of a temporary account.
   passed container-create: The released Blob client matched the expected result.
   passed container-list-finds-created: The released Blob client matched the expected result.
   ...
   passed common-shared-key-blob-flow: The released Blob client matched the expected result.
   Report: <checkout>/target/acceptance-suite/storage-blob/azure-report.json
   Recording: <checkout>/tests/acceptance/storage/blob/azure-exchanges.json
   ```

## Read the result

Each case has one of three outcomes:

| Outcome | Meaning |
|---|---|
| `passed` | Azure gave the expected answer. |
| `failed` | Azure gave another answer, or the case couldn't finish. The line gives the reason. |
| `skipped` | The run against Azure leaves the case out, and the line gives the reason. It shows nothing about Azure's answer. |

The task exits with status 0 when every case that the suite's `suite.toml` requires passed or was skipped with a reason, at least one case passed, each case that passed has a recorded exchange, and everything that the run created is deleted. Otherwise it exits with status 1. A suite that [isn't compared](#compared-suites) needs no exchange. The task also lists the cases that the `service-bus` suite may skip, and exits with status 1 when the driver skips another case or runs one of those.

The report is `target/acceptance-suite/<suite>/azure-report.json`, with a `/` in the suite's name written as `-`. The next `--azure` run of the same suite deletes it at the start, and writes a new one only if every test program of the suite finishes. Copy a report that you want to keep. The report holds:

- the commit, and whether tracked files had uncommitted changes
- the region, if the run had a resource group
- the date from one of Azure's answers before the first case, and the client versions
- each case's outcome, with the status and error code of each response to the case's own calls (the Python cases of the `managed-identity` suite have only the status)
- for the `event-hubs` and `service-bus` suites, instead of the responses, the HTTP status of each Resource Manager response
- for the `event-hubs` suite, also how each send, read, and property lookup ended, with the client's failure reason if it gives one
- for the `service-bus` suite, also how each messaging call that the case records ended. A failed call has the exception's type, the client's failure reason, or both. A case doesn't record every call, so a send that the report doesn't show may still have been made.

It leaves out the requests that wait for the account, the vault, or the directory objects, wait for the application's role, delete a case's event hubs, empty the vault between tests, wait for Azure to purge a secret, or read Azure's clock. For the .NET Key Vault cases, it also leaves out Azure's refusals to set or restore a secret whose name was just purged. For the `event-hubs` and `service-bus` suites, it includes the client's own requests that wait for a namespace. It doesn't hold the subscription, the tenant, the name of the account, vault, or namespace, or the key or secret.

When a case fails, first find out which side is wrong. Azure's answer can show that the expected answer is wrong, and then Azure Double can have the same error.

## The recording

A successful run of a [compared suite](#compared-suites) rewrites `azure-exchanges.json` in the suite's directory and prints its path after the report's. The compared suites are `key-vault`, `storage`, `storage/blob`, and `storage/javascript`. [Read the result](#read-the-result) lists what a successful run needs. A run that fails only because it can't delete what it created rewrites the file too. The file is the recording. It holds each exchange of a case that passed, and the reason of each case the run skipped. The comparison leaves a skipped case out. An exchange is one request that one of the suite's clients sent and Azure's response to it, with the method, the path and query, the headers, and the body of both. A run of the suite against Azure Double [compares its own requests and responses with the recording](../factory/checks/acceptance/README.md#exchanges).

The test program writes each exchange as the client saw it, without the value of `Authorization`, to a results file that is the container's standard output. What the program prints goes to standard error, so the two don't mix. The task keeps the results in memory, and the container engine keeps no log, so no file holds an exchange before the task has checked it. A [test with a container](local-checks.md#azure-runs-container-test) checks this, also for a run that is refused or interrupted. The task replaces these values before it writes the recording, by the rules in `exchange-rules.json` beside it. For `storage/blob`:

| Value | Replaced by |
|---|---|
| The `Authorization` header, and the copy source and encryption key headers | `{redacted}` |
| The account's address and name | `{endpoint}` and `{account}` |
| Dates, request IDs, and ETag values | `{date}`, `{time}`, `{guid}`, and `{etag}` |
| The signature that Azure quotes when it refuses a request, and a shared access signature in an address | `{signature}` |
| The client's `User-Agent` header | `{user-agent}` |
| The account's name twice at the start of a path, as a path-style address is signed | The name once |
| A body that isn't UTF-8 | Its length and SHA-256 |

It doesn't record the `Transfer-Encoding` header, and it records the `Content-Length` of a text body as the body's length after these replacements. A `Content-Length` that doesn't state the length of the body that was received stays as it is. Each pattern matches the exact form that Azure sends, such as 15 digits for an ETag, so a value in another form stays as it is and shows as a difference.

For `key-vault`:

| Value | Replaced by |
|---|---|
| The `Authorization` header | `{redacted}` |
| The vault's address and host, and the tenant | `{endpoint}`, `{vault}`, and `{tenant}` |
| Dates, request IDs, version IDs, and times in seconds | `{date}`, `{guid}`, `{id}`, and `{seconds}` |
| A backup's content | `{backup}` |
| The caller's address, which Azure names in each answer | `{address}` |
| The authority and the resource of a challenge, and the service's version | `{authority}`, `{resource}`, and `{service-version}` |
| The client's `User-Agent` header | `{user-agent}` |

For `storage`, the Queue Storage suite:

| Value | Replaced by |
|---|---|
| The `Authorization` header | `{redacted}` |
| The account's address and name | `{endpoint}` and `{account}` |
| Dates and request IDs | `{date}`, `{time}`, and `{guid}` |
| The signature that Azure quotes when it refuses a request | `{signature}` |
| A message's pop receipt, in a header, an address, or a body | `{pop-receipt}` |
| The client's `User-Agent` header | `{user-agent}` |
| The account's name twice at the start of a path, as a path-style address is signed | The name once |

For `storage/javascript`:

| Value | Replaced by |
|---|---|
| The `Authorization` header | `{redacted}` |
| The addresses of the account's Blob and Queue Storage, and the account's name | `{blob}`, `{queue}`, and `{account}` |
| Dates, request IDs, and ETag values | `{date}`, `{time}`, `{guid}`, and `{etag}` |
| The 18 digits that end each name or text a test makes up, such as a container's name | `{unique}` |
| The MD5 and the CRC64 of content that holds those digits | `{md5}` and `{crc64}` |
| A message's pop receipt, in a header, an address, or a body | `{pop-receipt}` |
| The signature that Azure quotes when it refuses a request | `{signature}` |
| The sign-in address of the `WWW-Authenticate` challenge | `{authority}` |
| The clients' `User-Agent` header | `{user-agent}` |
| The account's name twice at the start of a path, as a path-style address is signed | The name once |

The JavaScript recording also holds the request headers that Node.js sent, without `Host` and `Connection`, which belong to one connection. Both storage suites' rules have `"bodiless": [204]`, so the `Content-Length` of a `204` answer isn't recorded: Azure Storage states `Content-Length: 0` there, and Azure Double's HTTP library leaves the header out.

The Key Vault client asks again while a deletion or a recovery completes, and Azure chooses where a page of a list ends. So the `key-vault` rules keep only the last answer to a request that the client asks again, and join the pages of one list into one exchange with every item. Azure lists a secret's versions by their identifiers, which it makes up, so the items of that list are compared in the order of their text. Azure Double lists them oldest first, and this rule keeps that difference out of the comparison. The [acceptance check](../factory/checks/acceptance/README.md#exchanges) describes these rules.

A `key-vault` run records the exchanges of the .NET cases and of the Python cases that run against Azure, under the same rules.

The recordings name Azure's tenant only by a placeholder: `{tenant}` in the Key Vault challenge, and `{guid}` in the JavaScript suite's.

The recording is public, so the run fails and writes none when it can't show that a value is safe. The error names the place and doesn't repeat the value. Each of these stops the run:

- An exchange that holds the account's key or the application's secret, also in a header or a request that the recording leaves out. The task looks before it replaces any value.
- A subscription, tenant, resource group, account, or other name of the run, anywhere in the recording.
- A header with a value that isn't in the rules' `headers`, unless the value is only a placeholder.
- A value in one of these forms that isn't in the rules' `fixed`: a GUID, an IP or email address, a name with dots whose last part is letters, such as a host name, the host of a URL, and an encoded value. An encoded value is 12 or more hexadecimal digits with a decimal digit among them, 16 or more letters and digits with both cases, or Base64 with its padding.
- An exchange that isn't one request and its response.

The task looks for the key and the names in any case, and through percent-encoding, JSON and XML escapes, Base64, and hexadecimal, also one inside another or split by spaces, line breaks, or hyphens. An identifier that the task doesn't know and that has none of these forms, such as a computer's name without a dot, doesn't stop the run, so look for one when you read the changes. When a value is the same in every run and is no secret, such as the MD5 of a body or the name of a blob that the suite sends, add it to `fixed` with what it is, and run the suite again.

Read the recording's changes before you commit them, and remove nothing by hand: add a rule and run the suite again. Commit the recording with the change that needs it. A change to the suite's client calls needs a new recording, because the run against Azure Double fails until the recording matches. A change to its client versions doesn't: nobody has to run tests against Azure, so the run against Azure Double [reports that client's cases as not compared](../factory/checks/acceptance/README.md#exchanges) until someone records the suite again.

### Compared suites

A suite that runs against Azure is compared with Azure's recorded answers, unless this table lists it. Runs against Azure are opt-in, so a new suite without one needs no recording, reason, or entry in a list. A maintainer decides whether a suite can be an exception:

| Exception | Reason |
|---|---|
| `event-hubs` and `service-bus` | The client sends and receives over AMQP. A recording holds HTTP requests. |
| `graph` and `graph/python` | The program doesn't record headers and bodies. |
| `managed-identity` | The programs don't record headers and bodies. Most answers hold access tokens. |

The sign-in and management requests of the `event-hubs` and `service-bus` clients are HTTP, and aren't compared either.

A [test of the task](../xtask/src/acceptance_suite/tests.rs) fails when any other suite that runs against Azure lacks one of these:

- `exchange-rules.json` and `azure-exchanges.json` in the suite's directory, with at least one exchange of each case in the recording.
- `exchanges = true` on each `[[client]]` in the suite's `suite.toml`.

Each exception also gives its reason in the [task's list of suites](../xtask/src/acceptance_suite.rs). A second test fails when a suite is an exception and isn't in the test's own list, or is in it and has rules, a recording, or a client that sets `exchanges`.

The run itself fails before it builds an image or creates a resource in Azure when a compared suite has no `exchange-rules.json`. It also fails, and writes no recording, when a compared suite's test program passes a case and records no exchange for it. A case that the run skips isn't compared, and the recording gives its reason.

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

For the `event-hubs` suite, the task creates an empty resource group, and an app registration with the group's name, with a client secret, and its service principal. The service principal gets one role, `Azure Event Hubs Data Owner`, on that group only. The test program creates the suite's three namespaces, plus one temporary namespace for each of the three cases that delete one, and their event hubs in the group. The task deletes the app registration permanently after it deletes the group.

For the `managed-identity` suite, the group holds a Linux virtual machine and an App Service app, because only a program inside Azure can reach the endpoints that give out a managed identity's tokens. The machine has a system-assigned and a user-assigned identity. It has no public IP address, so nothing on the internet can connect to it. The group also holds a key vault, and only the system-assigned identity gets a role on it, `Key Vault Secrets Officer`. The task deletes the vault permanently after it deletes the group. Azure deletes the identities' service principals with the identities.

The App Service app has a system-assigned identity of its own, which gets no role. The app has a public address while the run lasts, and answers every request there with an empty page, because App Service stops an app that doesn't answer. Only a signed-in user or application with rights on the app can change its files, because the task turns off the app's publishing passwords. App Service [keeps a deleted app for 30 days](https://learn.microsoft.com/en-us/azure/app-service/app-service-undelete), so that its owner can restore it. The task doesn't remove that copy, which holds the suite's programs, the test results, and the IDs that a program gets, and no secret.

For the `service-bus` suite, the task creates the same as for the `event-hubs` suite, and the service principal's one role is `Azure Service Bus Data Owner`. The test program creates three Service Bus namespaces in the Standard tier, and the queues, topics, subscriptions, and rules that the cases need.

For a Graph suite, the task creates objects whose names start with `azure-double-acceptance-` and 16 random hexadecimal digits. The two users are disabled, so nobody can sign in as them. The groups have at most one member each, a user or another group of the run. One application gets the Microsoft Graph permission `Directory.Read.All`, and the other gets no permission. The test program can't change the directory. Microsoft Entra ID keeps a deleted object for a time, so the task deletes each object, and then deletes it permanently. It deletes the applications first.

A Graph run signs in only as applications. Some cases of the `graph` suite use a signed-in user's token on Azure Double, and on Azure they use the token of the application that can read the directory. A pass in such a case doesn't show what Azure answers to a signed-in user.

The test program runs in a container, in the .NET SDK, Node.js, or Python image that the suite's Containerfile pins. It gets the account's addresses and key in environment variables, and no other credential. For the `key-vault` suite, it gets the vault's address, the tenant's ID, and the application's ID and secret instead. For the `event-hubs` and `service-bus` suites, it gets the subscription's ID, the group's name and region, the name for its namespaces, the tenant's ID, and the application's ID and secret. For a Graph suite, it gets the tenant's ID, the IDs and names of the run's objects, and the two applications' secrets. Your Azure CLI sign-in stays outside the container, so the program can use only the temporary account, vault, namespace, resource group, or applications. The task doesn't print or save a key or a secret. The `key-vault` suite has a .NET and a Python program, which run one after the other on the same vault and share one report.

The programs of the `managed-identity` suite run on the virtual machine instead, one after the other, in the same pinned images. The task sends each program's source to the machine through Azure Resource Manager, and the machine downloads Podman, the image, and the packages from the internet. Each program then runs in the App Service app too, which runs the same image. The task uploads the program's source to the app's own management site. The Azure CLI sends that site a token of your sign-in with each request, but the task doesn't pass the token to the program. A program gets the tenant's ID, the vault's address, and the IDs of the identities. The task gives it no secret, and neither the machine nor the app gets your Azure CLI sign-in. App Service itself gives the app the value of `IDENTITY_HEADER`, which the program doesn't print or report. The .NET SDK on the virtual machine and in the app runs with its telemetry turned off.

The task passes the subscription to every Azure CLI command, so it doesn't use the CLI's default subscription. It creates users, groups, and app registrations in the tenant of the subscription you pass. It turns off the CLI's telemetry and version check for those commands.

A case that waits for a time limit, such as a message's expiration, fails if the wait takes more than two minutes. The `event-hubs` case `signature-expires-on-open-links` waits five and a half minutes after its signature expires before it opens new links, because Azure [accepts a signature for about five minutes after its expiry](services/event-hubs/README.md#differences-from-azure). The task stops each test program that runs for more than an hour.

## Clean up after an interrupted run

When you stop the task with Ctrl+C, it can't delete what it created. Delete it yourself, but only what has the run's tag, because a matching name alone doesn't show that the run created something. After a Graph run, follow only steps 6 and 7. After another run, start with the resource group:

1. Find the group's name and the run's tag, which is `acceptance-run=` and 16 hexadecimal digits. The task prints both before it creates the group. If you no longer have that output, delete nothing, and ask an administrator of the subscription and its tenant to find out what the run left. That applies to every step below.

2. Check the group's tag:

   ```bash
   az group show --name "<group>" --query 'tags."acceptance-run"' --output tsv --subscription "<subscription>"
   ```

   Go on to step 3 only if this prints exactly the 16 digits of the run's tag. If the command says that the group doesn't exist, skip step 3. If it prints anything else, or nothing, leave the group alone, and ask an administrator of the subscription about it.

3. Delete the group. The command asks you to confirm, and returns when the group is deleted:

   ```bash
   az group delete --name "<group>" --subscription "<subscription>"
   ```

4. After an `event-hubs`, `key-vault`, or `service-bus` run, also delete the application permanently. It has the group's name. In the [Microsoft Entra admin center](https://entra.microsoft.com/), switch to the subscription's tenant, open **App registrations**, and search **All applications** for the group's full name. Delete the application only if `tags` in its **Manifest** has the run's tag. Then delete it permanently on the **Deleted applications** tab. The run may already have deleted the application, so look on that tab also when the search finds nothing. Permanently delete an application that you find this way only if you can see that it has the run's tag. If a tag differs or you can't see it, leave the application alone, and ask an administrator of the tenant about it.

5. After a `key-vault` or `managed-identity` run, also purge the vault. The task prints its name, `double` and the 16 digits at the end of the group's name. Check the deleted vault's tag:

   ```bash
   az keyvault list-deleted --resource-type vault --query "[?name=='<vault>'].properties.tags.\"acceptance-run\"" --output tsv --subscription "<subscription>"
   ```

   If this prints nothing, Azure lists no deleted vault with this name and tag, so don't purge anything. If it prints other digits, leave the vault alone, and ask an administrator of the subscription about it. Purge the vault only if it prints exactly the 16 digits of the run's tag:

   ```bash
   az keyvault purge --name "<vault>" --subscription "<subscription>"
   ```

6. After a Graph run, delete the run's users, groups, and app registrations permanently. Before the task creates them, it prints how their names start, which is `azure-double-acceptance-` and 16 hexadecimal digits, and the run's tag, which is `acceptance-run=` and 16 other digits. You need both, because a matching name alone doesn't show that the run created an object. If you no longer have that output, delete nothing, and ask an administrator of the tenant to find out whose objects these are. Tell them that one of the applications may still be able to read the whole directory.

   1. In the [Microsoft Entra admin center](https://entra.microsoft.com/), switch to the subscription's tenant. Search **All applications** under **App registrations**, then **All groups** and **All users**, for the start of the names that the task printed, with all 16 digits.
   2. Delete each object that has the run's tag, applications first, because one of them can read the whole directory. The tag is a value of `tags` in an application's **Manifest**, a group's description, or a user's job title. If an object's tag differs or you can't see it, leave the object alone, and ask an administrator of the tenant about it.
   3. On **Deleted applications**, **Deleted groups**, and **Deleted users**, permanently delete the objects that you just deleted. Leave everything else there alone. The run may already have deleted some of its objects, so also look on these tabs for the start of the names that the task printed. A tab shows only objects that are still soft-deleted, so an object that was already deleted permanently isn't there. Permanently delete an object that you find this way only if its name starts as the task printed and you can see that it has the run's tag. Otherwise, ask an administrator of the tenant about it.

7. After an `event-hubs`, `key-vault`, `service-bus`, or Graph run, also delete the applications' service principals permanently. Deleting an application deletes its service principal too, but Microsoft Entra ID keeps the deleted service principal until you delete it permanently with the Azure CLI. First check the tenant of the run's subscription:

   ```bash
   az account show --subscription "<subscription>" --query tenantId --output tsv
   ```

   Go on only if this prints the test tenant's ID, the one you passed as `--test-tenant`. On its own, `az rest` signs in to the tenant of the CLI's default subscription, which another terminal can change at any time. Define a function that gets a token for the run's subscription for each request instead, and use the same terminal for the rest of this step:

   ```bash
   graph() {
     az account get-access-token --resource-type ms-graph --subscription "<subscription>" --query "join('', ['Authorization=Bearer ', accessToken])" --output tsv |
       az rest --skip-authorization-header --headers @- "$@"
   }
   ```

   List the service principals that are left. Replace `<name>` with the group's name after an `event-hubs`, `key-vault`, or `service-bus` run, or with the start of the names that the task printed after a Graph run. Include all 16 digits:

   ```bash
   graph --method get --url "https://graph.microsoft.com/v1.0/directory/deletedItems/microsoft.graph.servicePrincipal?\$filter=startswith(displayName,'<name>')&\$select=id,displayName,tags" --query "value[].{name:displayName, id:id, tags:tags}" --output json
   ```

   Each service principal of the run has exactly the tag that the task printed before it created anything, `acceptance-run=` and 16 hexadecimal digits. Another run's tag starts the same way. If the tag is missing or differs in any digit, or you no longer have the task's output, leave the service principal alone, and ask an administrator of the tenant about it. [Delete each of the others permanently](https://learn.microsoft.com/en-us/graph/api/directory-deleteditems-delete?view=graph-rest-1.0). You can't restore it afterwards:

   ```bash
   graph --method delete --url "https://graph.microsoft.com/v1.0/directory/deletedItems/<id>"
   ```

   Then list them again. The command prints `[]` when none is left. Azure can take a while to list a deleted service principal, so if the first list was already empty, look again a few minutes later.

The task also exits with status 1 and prints the group's name when it can't delete the group, or can't tell whether it created it. It tags the group with a random value of its own. When creating the group fails, it deletes a group of that name only if the group has that tag. The same is true for an `event-hubs`, `key-vault`, or `service-bus` run's application and service principal, for a `key-vault` or `managed-identity` run's vault, and for everything a Graph run creates. The tag is in a user's job title and a group's description, because users and groups have no tags.

## Fix common errors

| Problem | Fix |
|---|---|
| An Azure CLI command fails and asks you to sign in | Run `az login`, and then run the suite again. |
| The task says that a resource provider's registration state isn't `Registered` | Run the `az provider register` command that the task prints. The task created nothing. |
| `podman` can't connect | Start Podman. On macOS, run `podman machine start`. |

The task replaces the subscription you passed with `<subscription>` in an error, but the Azure CLI's own message can still hold the subscription's ID. Remove it before you share the output.
