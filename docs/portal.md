# Azure Double portal

The Azure Double portal is the local browser view of Azure Double. Use it to inspect runtime status and work with the emulated services. [Start only the portal](#start-the-portal) to open its local pages, or [start Azure Double](start-azure-double.md) to run the portal and the service listeners together.

The [portal README](../portal/README.md) explains how to build the embedded assets and run the browser checks. The [emulator architecture](architecture.md#workspace) links the server and its embedded assets to their source files.

## Start the portal

`azure-double portal start` runs only the portal listener, with no other Azure Double service. It binds only to `127.0.0.1`, chooses a free port by default, and prints its URL when the listener is ready. Open that URL in a browser. Press Ctrl+C, or send SIGINT or SIGTERM on Unix, to stop the server; the command then exits with status `0`.

The command serves the portal pages and scripts embedded in the executable. It reads no portal files at run time, contacts no CDN, and makes no outbound calls. Browser navigation stays on the loopback origin.

| Command | Behavior |
|---|---|
| `azure-double portal start` | Choose a free port and print a human-readable readiness line. |
| `azure-double portal start --port <port>` | Bind the selected local port. Use `0` to let the operating system choose one. |
| `azure-double portal start --output json` | Print one JSON readiness object containing `url` and `ready: true`. |

If the selected port is already in use, the command prints an error to standard error and exits with status `1`. Choose a different port or omit `--port` to let the operating system choose one.

In this run, the portal starts on a free port, which differs on each run:

```console
$ ./target/debug/azure-double portal start
Portal ready at http://127.0.0.1:34449/ (press Ctrl+C to stop)
```

With `--output json`, the readiness line is one JSON object:

```console
$ ./target/debug/azure-double portal start --output json
{"url":"http://127.0.0.1:39373/","ready":true}
```

In this run, a second command asks for the port that the first portal already uses. Standard output stays empty, and the error names the port:

```console
$ ./target/debug/azure-double portal start --port 34449
Port 34449 is already in use. Stop the program that uses it, or choose another port with --port.
$ echo "exit $?"
exit 1
```

## Pages, navigation, and status

The portal has eight built-in pages: **Overview**, **Services**, **Management**, **Directory**, **Faults**, **Feature flags**, **Azure DevOps**, and **About**. Each page has the same top bar, Workspace navigation, test-double notice, and live runtime status. Selecting a built-in page loads its document. Direct requests to `/`, `/about`, and each page's file name, such as `/directory.html`, open the matching page. Providers can add pages, such as [Observability](#observe-services), that open without loading a new document. [Manage the emulated services](#manage-the-emulated-services) describes the management pages. See [Install and run Request Review](services/azure-devops/extensions.md) for local VSIX installation and the reviewer tab.

The runtime status shows the product version, the loopback address, and available CLI capabilities. It comes from `GET /api/status`, which returns JSON with `status`, `version`, `portal.status`, `portal.address`, `capabilities`, `addressing`, `endpoints`, and `bindAddresses` fields. `addressing` is `named` when the instance serves Azure Double's own cloud and `localhost` under the default. `endpoints` maps each running listener, such as `resourceManager` or `keyVault`, to the origin it serves at. `bindAddresses` maps the same listener names to their bound IP addresses. [`azure-double status`](cli.md#check-readiness) reads these fields to check each name and certificate without sending a DNS lookup. When Resource Manager, sign-in, and Microsoft Graph are running, a `cloud` field gives the cloud they make up: its `name`, the `resourceManager`, `authority`, and `graph` addresses the running instance serves, the `resourceManagerAudience`, and, when the Key Vault origin is a wildcard such as `https://*.vault.azure-double.localhost:7404/`, the `keyVaultDnsSuffix`. `azure-double cloud register` reads this field, so it registers the addresses of the instance that is running. The endpoint reports **ready** only after the listener accepts requests. It reports `directory check` as an available capability; it does not claim that a service emulator is running.

For portal pages and built assets, `GET` serves the content and `HEAD` returns the same status and headers without the body. Unknown paths return `404`; other methods return `405` with `Allow: GET, HEAD`.

What the installed providers add to the portal, such as a button in the header, comes from the same origin: `GET /api/portal/extensions` lists each provider's additions and the providers left out, and `GET /extensions/{path}` serves the extension host and each provider's files. Every page loads the host, which adds only what that list names, so an executable whose providers add nothing shows the pages above unchanged. The [portal extensions design](design/portal-extensions.md) describes what a provider can add.

The portal's origin also serves the [management API](management.md) under `/api/management`. `GET /api/management` lists every management operation with its HTTP request, its `azure-double` command, and its inputs. A portal page that reads or changes Azure Double's data sends the same request as the matching command, so a change made in the portal can also be made from the command line or a script, and each sees the result of the other. The API refuses a change sent from any other origin, as [who can call it](management.md#who-can-call-it) describes.

The screenshots show a 1280-pixel-wide window after the live status request succeeds. The port in each portal address is an example; each run picks a free port.

To reproduce them, run `azure-double portal start --port 0`, open its reported URL, and wait for **Local runtime** to show **Ready**. Capture Overview, select **About** and capture it, then return to Overview, press Tab once, and capture the focused skip link. For the [Appearance](#appearance) screenshots, set the operating system to dark mode or a contrast theme, or start Microsoft Edge with `--force-dark-mode` or `--force-high-contrast`, and capture Overview again. The running executable supplies both the pages and `/api/status`. [`capture-docs-screenshots.mjs`](../portal/scripts/capture-docs-screenshots.mjs) takes these five screenshots and draws the numbered callouts that the lists under them describe.

![Portal Overview page in the light theme, with callouts on the top bar link, navigation, notice, heading, management areas, and runtime status.](images/portal-overview-light-1280.png)

1. **Azure Double** in the top bar returns to **Overview** from any page.
2. **Workspace** labels the navigation, which lists every page.
3. The current page has a tinted background and a bar on its left edge. Screen readers announce it as the current page.
4. The **Test double** notice appears on every page. Screen readers announce it as a note named Test double.
5. The heading names the page.
6. **Management areas** lists the areas of the management operations the running instance declares, such as **Tenant** and **Fault**, each with its number of operations, and links to the [Management](#management) page. It says **No management areas** only when the instance declares no operation.
7. **Local runtime** shows the responding version, loopback address, and available CLI capability.

Select **About** to open the About page. The navigation marks **About** as the current page.

![Portal About page in the light theme, with callouts on the current About link, heading, and live runtime status.](images/portal-about-light-1280.png)

1. **About** is now the current page.
2. The heading and the sentence under it describe Azure Double.
3. **Local runtime** displays the same status as Overview.

## See what runs and why

The **Services** page shows what the running instance of Azure Double runs and why. Azure Double always starts the platform core, then the services you ask for with `--service`, and then the services those need, as [the service registry](registry.md) describes. The page reads the `providers` field of `GET /api/status`, the same report `azure-double service show` prints, and shows it in three tables:

| Section | What each row shows |
|---|---|
| **Running services** | The service, what it does, why it started, and the hosts it serves. **Platform core** marks a service that always runs. **Asked for** marks a service you named with `--service` or `AZURE_DOUBLE_SERVICES`, or, when you named none, one that runs because every service starts. **Needed by** names the service that needs it and shows the chain that pulled it in, such as `key-vault → directory`. **No listener of its own** marks a service with no host. Some listeners, such as App Configuration's, run only with their port or origin option, as [Start Azure Double](start-azure-double.md) lists; the page shows their hosts either way. |
| **Integrations** | Each optional integration a running service declares: the service, the handle it looks for, whether the handle is **Present** or **Absent**, and the running service that offers it. |
| **Services not running** | Each declared service that isn't running and the exact option that starts it, such as `--service graph`. A request to its management operations, or to its listener when no running service serves that listener, answers `503` with the `ServiceNotStarted` code. When a running service serves the same listener, a request that no running service handles answers `501` with the `NotImplemented` code. **Copy** copies the option so you can add it to your `azure-double start` command, and the page confirms the copy. |

The platform core always runs, so **Running services** always has rows. **Integrations** says **No integrations** when no running service declares one, and **Services not running** says **Every service is running** when the instance runs every service, as it does with no `--service` option.

## Observe services

Run `azure-double start`, open the portal URL it prints and select **Observe services** in the header, or **Monitoring** > **Observability** in the navigation. Blue boxes are running services. Dashed gray boxes say **Not loaded**. Turn on **Hide services that are not loaded** to see only the services in this run. A line runs to each service from **Resource Manager** for Resource Manager requests, and from **Clients** for the rest.

Send a request from your application after the graph appears. A dot travels out and returns. It ends at the running service that the request log entry names, or else at the only running service on its listener, or else at **Unrouted**. The recorded status sets its color: green below 400, and red otherwise. With reduced motion, the dot stays at the receiver. The portal's own requests don't appear.

Select a dot, or **Open trace** on a recent request, to see its entry in the [request log](management.md#request-log): its method, path, status, timing and, when the log has them, the service, the client and the correlation ID. It omits the query string, headers and bodies. Press Escape to return to the graph or table.

To link to one request's trace, add its sequence number to the page's address, such as `<portal>/index.html#page?provider=observability&id=view&sequence=42`. When the log no longer holds that request, the pane says so.

Expand a service with **+** to see resources from successful writes in the Activity Log. This isn't an inventory: a resource with no recorded write doesn't appear. A resource deleted with a `202 Accepted` answer stays until a client reads it again and gets 404. The [observability design](design/portal-observability.md#attribution) explains how the page connects a write to its request.

## Manage the emulated services

**Management**, **Directory**, **Storage accounts**, and **Faults** work with what the emulated services hold, and **Feature flags** turns functionality in preview on or off. Every change sends the same management request as an `azure-double` command. [Portal actions and their commands](#portal-actions-and-their-commands) pairs each action with its request and command, and the [management reference](management-reference.md) lists each command's options and output.

On **Directory**, **Faults**, and **Feature flags**, an edit of a versioned resource sends the `etag` the page read as `If-Match`; on **Faults**, **Edit** fills it in under **Version (if-match)**. On **Management**, enter the version yourself under **Version (if-match)**: the `etag` that a list or show returned. If the resource changed since that read, Azure Double refuses the edit with 412 Precondition Failed, and the page shows the message. If the resource still exists, the message names its current version: read the resource again and repeat the edit. If someone deleted it, the message says so and names no version: leave **Version (if-match)** empty only if you mean to create it again.

### Storage accounts

When [Storage](services/storage/README.md) runs, open **Storage accounts** to see accounts across local subscriptions. Choose a tag name and, optionally, a value. **Edit columns** changes which details appear. The name always stays visible.

Select individual rows or use the checkbox above them to select all visible accounts. Changing the filter or refreshing clears the selection. **Delete** shows the names for review. Confirming removes the accounts and their data, one account at a time. If an account changes before deletion, Azure Double keeps it and reports the error. Review the refreshed list before trying again. **Move** is unavailable because Resource Manager doesn't move resources between groups or subscriptions here.

Select the account name for **Overview**. The menu keeps the account in view as you move between its pages. A **Not available** label and tooltip mark features Azure Double doesn't serve. Use **All storage accounts** to return to the list.

- **Activity log** shows this account's Resource Manager writes from [Monitor](management-reference.md), oldest first. **Load more** reads another page of events for its resource group and shows only this account's events.
- **Tags** lets you add, rename, change and remove tags. **Save tags** replaces the tag set. Saving an empty set clears the tags. If another change intervenes, the editor keeps your draft and displays the error. **Reload tags** discards the draft and reads the current values.
- **Containers** lists the account's blob containers and when each one last changed. Select **New container**, enter a name, and choose **Create**. To delete a container and all its blobs, select the trash icon in its row and confirm **Delete**. Reopen the account if it changes before a request finishes.
- Select a container name to see its **blobs**, sizes in bytes and modification times. Select **Upload**, choose a file, and enter a name such as `reports/sales.csv`. Upload never overwrites a blob. Use **Download** to save a copy or the trash icon to delete the listed version. Return to **All containers** if the container changes.
- **Queues** shows each queue and the number of messages that have not expired, including invisible messages. Use **New queue** to create one. The trash icon deletes the queue and its messages after confirmation. If a message arrives before deletion, select **Cancel**, then **Refresh** and review the updated count.
- Open a queue to peek at up to 32 visible messages. **Add message** sends text with a seven-day lifetime. **Dequeue message** permanently removes the first visible message after confirmation. **Clear queue** removes every message, including invisible ones. Neither action deletes the queue.
- **Tables** lists the account's tables. Select **New table** to create one, or open a table and enter a partition key and row key. **Find entity** reads that exact pair. **Add entity** inserts a new pair with string and Boolean properties. **Delete entity** removes the displayed version after confirmation. The trash icon in the table list deletes the entire table and all its entities. Azure Double does not list or edit existing entities.
- **Redundancy** changes the reported replication setting between locally redundant storage (LRS) and geo-redundant storage (GRS). Other settings are read-only. No data moves between regions. **Endpoints** shows the primary addresses that this account publishes for local clients.

### Management

The **Management** page lists every management operation the running instance declares. The **Management operations** table shows each operation's command, its request, and whether it changes state. Below the table, each service has a heading with one form per operation:

- Each input has a field named after it. A JSON document input has a text area and a file picker. The hint between a field's name and its box gives the input's command option, which stays on one line in a narrow window.
- An operation that keeps versions also has **Version (if-match)**. Leave it empty to create something new. An operation that keeps no versions, such as `azure-double example item import`, has no such box and its **Command** line never has `--if-match`.
- **Command** shows the command line that sends the same request, and updates as you type.
- **Run** sends the request and shows the answer: a table for a list, and names and values for one item. **Run** puts path fields in the URL path and sends the other filled-in fields of a read operation as query parameters, in the order the operation declares them, as its command does. For example, **Run** on `azure-double request list` with **status** `404` and **limit** `5` sends `GET /api/management/requests?status=404&limit=5`.
- A list's table shows its columns in the order the operation declares its fields, as the command's table does, so `azure-double request list` with **after** shows `sequence` first. A value wraps only at a space or after `&`, `=`, or `/`, so `api-version=2021-04-01` never breaks at a hyphen. A table wider than its card scrolls sideways inside it.

The fault rule's **header** input takes a JSON object of header names and text values, which is what the request sends. **Command** shows each header as its own `--header name=value`, which is what `azure-double fault set` takes, and **Run** refuses text that isn't such an object before sending anything.

For JSON documents in **Management**, **Directory**, and **Faults**, use integers from `-9007199254740991` through `9007199254740991`. Outside that range, the portal refuses the document before sending it or shows an error instead of a rounded answer. Use the CLI to send the original JSON file or read the answer with `--output json`. If a field takes a text identifier, you can keep all its digits by quoting it, as in `"9007199254740993"`.

A service that declares new operations appears on this page without portal changes. The request log is one: `azure-double request list` and `azure-double request show` have no page of their own. The list form on this page filters the recent requests by host, status, time, and count, or reads them forward from a sequence, and the show form returns one request by its sequence.

To reproduce the screenshots below, request two pages the portal doesn't have, `/favicon.ico` and `/missing.html`, so the request log holds two 404s. Then, on the `azure-double request list` form, enter **status** `404` and **limit** `2`, and select **Run**. `portal/scripts/capture-management-screenshots.mjs` takes these screenshots and the two after them.

Both pictures of the form, light and dark, show made-up requests to a local instance.

![The Request section of the Management page in the light theme: the azure-double request list form after Run with status 404 and limit 2, with callouts on the form's command, its request, the status field, the Command line, the Run button, and the result table, which holds the requests for /missing.html and /favicon.ico.](images/portal-management-light-1280.png)

1. The form's heading is the command it runs.
2. The request the form sends, `GET /api/management/requests`.
3. Each input has a field named after it. **status** holds `404`.
4. **Command** shows `azure-double request list --status 404 --limit 2`, which sends the same request.
5. **Run** sends the request.
6. **Result** lists the answer, one row per matching request, here the requests for `/missing.html` and `/favicon.ico`.

The dark theme keeps the same layout.

![The same Request section of the Management page in the dark theme, with the same form, command, and result.](images/portal-management-dark-1280.png)

To see when a write needs a version, start a fresh instance with `azure-double start --devops-port 0`. Compare two forms on **Management**:

1. In `azure-double devops scenario import`, enter `fabrikam` and project ID `10000000-0000-4000-8000-000000000001`. Choose a [scenario file](services/azure-devops/fixtures.md) to preview the command. Import takes no **Version** and the command has no `--if-match`. Stop at the preview. Running the import requires an existing project.
2. Create a fault with `azure-double fault set --name orchard --path /v1.0/users --count 1`. Read its version with `azure-double fault show --name orchard`. In the `fault set` form, enter the same name and path, set **count** to `3` and enter the version under **Version (if-match)**. The command includes `--if-match 1` for version 1. Select **Run**. The updated rule has count 3 and version 2.

![Fictional data: the import command (1) follows the file picker. The fault update (2) checks version 1.](images/portal-management-versions-light.png)

![The same fictional import (1) and version check (2) in the dark theme.](images/portal-management-versions-dark.png)

### Directory

The **Directory** page manages the Microsoft Entra ID directory that Azure Double emulates: tenants, and the users, groups, applications, service principals, app role assignments, and permission grants in them. It also manages the Azure Resource Manager subscriptions whose home is each tenant. It shows each directory resource in its Microsoft Graph shape: [user](https://learn.microsoft.com/en-us/graph/api/resources/user), [group](https://learn.microsoft.com/en-us/graph/api/resources/group), [application](https://learn.microsoft.com/en-us/graph/api/resources/application), [servicePrincipal](https://learn.microsoft.com/en-us/graph/api/resources/serviceprincipal), [appRoleAssignment](https://learn.microsoft.com/en-us/graph/api/resources/approleassignment), [oAuth2PermissionGrant](https://learn.microsoft.com/en-us/graph/api/resources/oauth2permissiongrant), and [organization](https://learn.microsoft.com/en-us/graph/api/resources/organization). It shows each subscription in its Azure Resource Manager [subscription](https://learn.microsoft.com/en-us/rest/api/resources/subscriptions/get?view=rest-resources-2022-12-01) shape, which [Subscriptions](management.md#subscriptions) describes.

1. Under **Import a tenant**, choose a tenant document file and select **Import**. A tenant document is the JSON object that `azure-double tenant import` takes, with `organization`, `users`, `groups`, `applications`, `servicePrincipals`, `appRoleAssignments`, `oauth2PermissionGrants`, and `subscriptions`. The page selects the tenant it imported.
2. Choose a **Tenant**. Its panel shows the tenant's name, its ID, and how many resources of each kind it holds.
3. Choose a **Collection**. The table lists its resources. Select **Edit** on a row, or **New** above the table, to open the editor below it.
4. Change the fields and select **Save**. **Resource file** shows the JSON that Save sends, and **Command** shows the command that sends the same file.

The pictures in this section come from [`capture-directory-screenshots.mjs`](../portal/scripts/capture-directory-screenshots.mjs), which loads a fictional tenant. To retake them, run `node portal/scripts/capture-directory-screenshots.mjs` from the repository root, with the [portal dependencies](../portal/README.md) installed, `AZURE_DOUBLE` set to the built `azure-double` executable, and Microsoft Edge installed or `PORTAL_BROWSER` set to another browser.

![Directory page in the light theme, showing the Users collection of the Contoso Harness tenant, with callouts on the tenant picker, tenant panel, collection picker, New user button, and user table.](images/portal-directory-light-1280.png)

1. **Tenant** chooses the tenant to manage.
2. The tenant panel shows the tenant's name, ID, and resource counts, and **Delete tenant**.
3. **Collection** chooses the kind of resource to list.
4. **New user** opens an empty editor. Its label names the chosen collection's kind of resource.
5. The table lists the collection's resources, each with an **Edit** button. In the Users table, each user principal name is also a link to the user's address.

Every resource has an address that opens the page on it: `directory.html?tenant=<tenant>&collection=<collection>&id=<id>`, where `<collection>` is one of the names `azure-double tenant resource list` takes, such as `users`. Opening the address, from the Users table or from a bookmark, chooses that tenant and collection and opens the resource's editor; a user's editor starts with **Display name**, and **Save** sends the change. If the tenant doesn't hold a resource with that ID, the page says so and opens no editor.

The editor changes these fields. It keeps everything else in the resource as it was, such as a user's `jobTitle`.

| Collection | What the editor changes |
|---|---|
| Users | Display name, user principal name, mail nickname, member or guest, a guest's home tenant, whether the account is enabled, and the password. Leave **Password** empty to keep the current one. |
| Groups | Display name, mail nickname, description, **Kind**, and **Direct members**: users, groups, and service principals. A group can be a direct member of another group. Groups can share a display name, so each member choice also shows its ID. |
| Applications | Display name, application (client) ID, supported account types, redirect URIs for the web, single-page applications, and mobile and desktop apps, one per line, and certificates. |
| Service principals | Display name, application ID, whether it's enabled, and whether callers need an app role assignment. The editor lists the service principal's app roles. |
| App role assignments | The principal, and the app role, chosen from each service principal's roles. |
| Permission grants | The client, the resource, consent for all users or for one user, and the scopes, separated by spaces. |
| Subscriptions | Display name and state. A new subscription's **Subscription ID** names it, in place of **Id**; Azure Double fills in its resource ID, `/subscriptions/<subscriptionId>`, and its tenant ID. A subscription ID belongs to one tenant, so saving a subscription whose ID another tenant holds is refused. |
| Tenant settings | The tenant's display name and verified domains, one per line. |

To add a certificate to an application, choose a PEM or DER certificate file under **Add a certificate**. The editor gives it a new key ID and shows it; **Save** uploads it, and Azure Double computes its thumbprint. A file that holds a private key is refused before anything is sent.

**Resource file** shows a user's password as the tenant document holds it, so use only test passwords.

To check a group's type, choose **Groups** under **Collection** and select **Edit** beside the group.

![The editor for the fictional Portal Readers group shows Security in the Kind selector (1) and the help text about Microsoft 365 groups (2).](images/portal-directory-group-kind-light.png)

1. **Kind** shows the group's current type. For a new group, choose **Security**, **Security, mail-enabled**, or **Distribution**.
2. The help text distinguishes the editor from the Microsoft Entra admin center. To edit a [Microsoft 365 group](https://learn.microsoft.com/en-us/entra/fundamentals/concept-learn-about-groups#group-types) in Azure Double, import it with the tenant.

![Directory page in the light theme, showing the Subscriptions collection of the Contoso Harness tenant with two subscriptions, one enabled and one disabled, and the editor open on Contoso Test with its Subscription ID, Display name, State, and command.](images/portal-directory-subscriptions-light-1280.png)

The Subscriptions collection lists each subscription's display name, state, and subscription ID. Its editor shows the same `azure-double tenant resource set` command as every other collection, with `--collection subscriptions` and `subscription.json`.

**Delete** in the editor deletes the resource. Azure Double refuses to delete a resource that another one still refers to, such as a service principal with app role assignments, and the editor shows its message. **Delete tenant** deletes the tenant and everything in it. After either, **Undo** puts back what was deleted.

A resource set with the CLI or the API can hold an integer outside `-9007199254740991` through `9007199254740991`, which the portal would round. The page still lists every collection. Such a resource's row, and its address, name it and give the `azure-double tenant resource show` command that reads it exactly, with no **Edit**, because saving would change the number. **Delete tenant** leaves a tenant that holds such a resource unchanged, because **Undo** needs an exact copy, and shows the `azure-double tenant delete` command instead.

### Faults

The **Faults** page sets rules that make a listener answer the next matching requests with an error, or hold them for a delay before the service answers, so a test can check how an application backs off, retries, and copes with a slow service. Without more, a rule makes the Microsoft Graph listener answer with 429 Too Many Requests and the body that [Microsoft Graph throttling](https://learn.microsoft.com/en-us/graph/throttling) documents. Add a `Retry-After` header with **Retry after (seconds)**.

1. Under **Set a rule**, enter a **Name**, the **Path** to answer, such as `/v1.0/users/*`, and the **Requests to match**. To narrow the rule, choose a **Method** or enter a **Caller object ID**.
2. To answer another service's requests, choose its **Service**. To answer with another error, enter an **Answer status** from 400 to 599. An error rule for anything other than Microsoft Graph's 429 needs an **Answer body (JSON)**. **Answer headers (JSON)** adds headers, as a JSON object of names and text values. To slow requests down instead of answering them, enter a **Delay (milliseconds)** from 1 to 60000 and leave the answer fields empty: each matching request waits that long, and then the service answers it as usual.
3. Select **Save rule**. The rule appears under **Rules**.

The pictures in this section come from `node portal/scripts/capture-faults-screenshots.mjs`.

![Faults page in the light theme with a rule that answers 429 and a rule that delays writes by 1500 ms, with callouts on the rule form, its command, the Save rule button, and the rule's remaining requests.](images/portal-faults-light-1280.png)

1. **Set a rule** holds the rule's fields.
2. **Command** shows the `azure-double fault set` command that saves the same rule.
3. **Save rule** creates the rule, or replaces it when **Version (if-match)** is filled in.
4. **Requests left** counts down as the listener answers or holds matching requests.

Each refused or held request lowers **Requests left**. When it reaches 0, matching requests go through again. Select **Refresh** to see the current count. **Answer** shows the status the rule answers with, or the delay, such as **Delay 1500 ms**, for a rule that slows requests down, and **Retry after** shows **None** for a rule without a `Retry-After` header. **Edit** reads the rule as it is now and fills in every field, including those set by a command, and **Save rule** then replaces the rule and resets its count. **Delete** reads the rule and deletes it. Both read first because every request the rule answers or holds changes its version.

**Command** shows each answer header as its own `--header name=value`, which is what `azure-double fault set` takes.

To see how the portal handles a large integer, enter `sample-users` for **Name**, `/v1.0/users` for **Path** and `2` for **Requests to match**.

![Fictional fault rule with callouts on a large numeric ID, Save rule and the integer range error.](images/portal-fault-integer-refusal.png)

1. In **Answer body (JSON)**, enter `{"error":{"id":9007199254740993}}`.
2. Select **Save rule**.
3. The error explains why the portal cannot send the number. The portal leaves the rule list unchanged. For a text ID, enter `{"error":{"id":"9007199254740993"}}` instead. Save the rule and select **Edit** to see all the digits.

A rule set with the CLI or the API can still hold such a number. **Rules** lists it, and **Delete** deletes it, because neither shows nor sends its JSON. **Edit** shows the integer range error instead of filling in the form, so **Save rule** can't round the number. Use `azure-double fault show --name <name> --output json` to read the rule, and `azure-double fault set` to change it.

### Feature flags

The **Feature flags** page lists the flags that keep functionality in preview off until a test turns it on. Functionality in preview is experimental: it can change or go away in any release. Each row shows the flag's name, what it guards, the version that added it, **Since** and the version that turned it on by default or **No** when it's off by default, the version by which it's removed, and a switch that shows whether it's on. [Feature flags](design/feature-flags.md) explains how long a flag lives.

1. Under **Flags**, find the flag. The hint under its switch in the **On** column says what selecting the switch does, and a screen reader reads that hint when the switch has focus.
2. Select the switch, or Tab to it and press Space. The switch changes the flag in this running instance until the instance stops. The row describes what the flag guards, if anything, and **Command** shows the `azure-double flag set` command that makes the same change.

Each switch sends the version of the flag that the page read. The page reads every flag after a change attempt, even if Azure Double refuses the change because the version no longer matches. The switches and **Refresh** do not start another action while that request is in progress. If the read fails, the page keeps the last values it read and marks them as unconfirmed. If Azure Double refused the change, **Command** still shows the rejected `azure-double flag set` command alongside its refusal. A failed **Refresh** reports its own error separately as a failure of `azure-double flag list`. Only a successful **Refresh** confirms the values, replaces the rejected command and refusal with the list command and result, and enables editing again.

### Portal actions and their commands

Each portal action sends the request in the **Request** column, which is the request the command in the **Command** column sends. `<tenant>`, `<id>`, `<name>`, `<version>`, a fault rule's `<header>` and `<value>`, and the request log's `<host>`, `<status>`, `<time>`, `<count>`, and `<sequence>` stand for the values the page fills in; the page shows the exact command.

| Page | Portal action | Request | Command |
|---|---|---|---|
| Management | **Run** on an operation's form | The operation's request, as the **Management operations** table lists it | The command under **Command** |
| Management | **Run** on the `azure-double request list` form | `GET /api/management/requests?host=<host>&status=<status>&since=<time>&limit=<count>&after=<sequence>`, with only the fields filled in | `azure-double request list --host <host> --status <status> --since <time> --limit <count> --after <sequence>` |
| Management | **Run** on the `azure-double request show` form | `GET /api/management/requests/<sequence>` | `azure-double request show --sequence <sequence>` |
| Directory | Open the page, or choose a **Tenant** | `GET /api/management/tenants`, then the collection lists in the next row | `azure-double tenant list`, then the next row's command |
| Directory | Choose a **Collection** | `GET /api/management/tenants/{tenant}/{collection}`, for the chosen collection and for the users, groups, and service principals that the editors offer | `azure-double tenant resource list --tenant <tenant> --collection users` |
| Directory | Open a resource's address, such as a user principal name link | `GET /api/management/tenants`, then `GET /api/management/tenants/{tenant}/{collection}` for the address's tenant and collection; the editor starts from the listed item | `azure-double tenant list`, then `azure-double tenant resource list --tenant <tenant> --collection users` |
| Directory | **Import** | `POST /api/management/tenants` | `azure-double tenant import --document tenant.json` |
| Directory | **New**, then **Save** | `PUT /api/management/tenants/{tenant}/{collection}/{id}` | `azure-double tenant resource set --tenant <tenant> --collection users --id <id> --resource user.json` |
| Directory | **Edit**, then **Save** | `PUT /api/management/tenants/{tenant}/{collection}/{id}` with `If-Match` | `azure-double tenant resource set --tenant <tenant> --collection users --id <id> --resource user.json --if-match <version>` |
| Directory | **Delete** in the editor | `DELETE /api/management/tenants/{tenant}/{collection}/{id}` with `If-Match` | `azure-double tenant resource delete --tenant <tenant> --collection users --id <id> --if-match <version>` |
| Directory | **Undo** after **Delete** | `PUT /api/management/tenants/{tenant}/{collection}/{id}` with the deleted resource | `azure-double tenant resource set --tenant <tenant> --collection users --id <id> --resource user.json` |
| Directory | **Delete tenant** | `GET /api/management/tenants/{tenant}`, then `DELETE /api/management/tenants/{tenant}` with `If-Match` | `azure-double tenant show --tenant <tenant>`, then `azure-double tenant delete --tenant <tenant> --if-match <version>` |
| Directory | **Undo** after **Delete tenant** | `POST /api/management/tenants` with the deleted tenant's document | `azure-double tenant import --document tenant.json` |
| Storage accounts | Open the page, or **Refresh** | `GET /api/management/storage/accounts` | `azure-double storage account list` |
| Storage accounts | Confirm **Delete** | `DELETE /api/management/storage/accounts/{name}` with `If-Match` for each selection | `azure-double storage account delete --name <name> --if-match <version>` |
| Storage accounts | **Save tags** | `PUT /api/management/storage/accounts/{name}/tags` with `If-Match` | `azure-double storage account set-tags --name <name> --tags <file> --if-match <version>` |
| Storage accounts | **Save replication** | `PUT /api/management/storage/accounts/{name}/replication` with `If-Match` | `azure-double storage account set-replication --name <name> --sku <sku> --if-match <version>` |
| Storage accounts | **Activity log** | `GET /api/management/monitor/activity-log` | `azure-double monitor activity-log list --subscription-id <id> --resource-group-name <name> --limit 100` |
| Storage accounts | **Containers** | `GET /api/management/storage/accounts/{name}/containers` | `azure-double storage container list --name <name> --account-version <version>` |
| Storage accounts | **New container** | `PUT /api/management/storage/accounts/{name}/containers/{container}` | `azure-double storage container create --name <name> --container <container> --account-version <version>` |
| Storage accounts | Delete a container | `DELETE /api/management/storage/accounts/{name}/containers/{container}` with `If-Match` | `azure-double storage container delete --name <name> --container <container> --account-version <version> --if-match <container-version>` |
| Storage accounts | Open a container | `GET /api/management/storage/accounts/{name}/containers/{container}/blobs` | `azure-double storage blob list` |
| Storage accounts | **Upload** | `PUT /api/management/storage/accounts/{name}/containers/{container}/blob` | `azure-double storage blob upload` |
| Storage accounts | **Download** | `GET /api/management/storage/accounts/{name}/containers/{container}/blob` | `azure-double storage blob download` |
| Storage accounts | Delete a blob | `DELETE /api/management/storage/accounts/{name}/containers/{container}/blob` with `If-Match` | `azure-double storage blob delete` |
| Storage accounts | **Queues** | `GET /api/management/storage/accounts/{name}/queues` | `azure-double storage queue list` |
| Storage accounts | **New queue** | `PUT /api/management/storage/accounts/{name}/queues/{queue}` | `azure-double storage queue create` |
| Storage accounts | Delete a queue | `DELETE /api/management/storage/accounts/{name}/queues/{queue}` with `If-Match` | `azure-double storage queue delete` |
| Storage accounts | Open a queue | `GET /api/management/storage/accounts/{name}/queues/{queue}/messages` | `azure-double storage message peek` |
| Storage accounts | **Add message** | `PUT /api/management/storage/accounts/{name}/queues/{queue}/messages` with `If-Match` | `azure-double storage message send` |
| Storage accounts | **Dequeue message** | `DELETE /api/management/storage/accounts/{name}/queues/{queue}/messages/front` with `If-Match` | `azure-double storage message dequeue` |
| Storage accounts | **Clear queue** | `DELETE /api/management/storage/accounts/{name}/queues/{queue}/messages` with `If-Match` | `azure-double storage message clear` |
| Storage accounts | **Tables** | `GET /api/management/storage/accounts/{name}/tables` | `azure-double storage table list` |
| Storage accounts | **New table** | `PUT /api/management/storage/accounts/{name}/tables/{table}` | `azure-double storage table create` |
| Storage accounts | Delete a table | `DELETE /api/management/storage/accounts/{name}/tables/{table}` with `If-Match` | `azure-double storage table delete` |
| Storage accounts | **Find entity** | `GET /api/management/storage/accounts/{name}/tables/{table}/entity` | `azure-double storage entity show` |
| Storage accounts | **Add entity** | `PUT /api/management/storage/accounts/{name}/tables/{table}/entity` | `azure-double storage entity insert` |
| Storage accounts | **Delete entity** | `DELETE /api/management/storage/accounts/{name}/tables/{table}/entity` with `If-Match` | `azure-double storage entity delete` |
| Faults | Open the page, or **Refresh** | `GET /api/management/faults` | `azure-double fault list` |
| Faults | **Save rule** | `PUT /api/management/faults/{name}`, with `If-Match` when **Version (if-match)** is filled in | `azure-double fault set --name <name> --path '/v1.0/users/*' --count 3 --retry-after 2`, with `--header <header>=<value>` for each answer header and `--if-match <version>` to replace a rule |
| Faults | **Edit** | `GET /api/management/faults/{name}` | `azure-double fault show --name <name>` |
| Faults | **Delete** | `GET /api/management/faults/{name}`, then `DELETE /api/management/faults/{name}` with `If-Match` | `azure-double fault show --name <name>`, then `azure-double fault delete --name <name> --if-match <version>` |
| Feature flags | Open the page, or **Refresh** | `GET /api/management/flags` | `azure-double flag list` |
| Feature flags | A flag's switch | `PUT /api/management/flags/{name}` with `If-Match` | `azure-double flag set --name <name> --on <true\|false> --if-match <version>` |

The Directory commands use `users` and `user.json` as an example; the page fills in the chosen collection and the file name **Resource file** shows. Before any of these, each page reads the listing at `GET /api/management` to find the operations it uses, and Overview reads it to list them under **Management areas**. `azure-double management reference --output json` prints the same listing from the executable, without sending a request. After a change, the page reads its lists again with the list requests above.

## Service catalog

The running portal does not offer a service catalog. The [service catalog design](design/portal-service-catalog.md) describes the extension, its coverage labels, and the version selector that the browser tests exercise with sample data.

## Use the keyboard

The skip link spares keyboard users the top bar and navigation on every page.

1. Press Tab once. **Skip to content** appears at the top left.
2. Press Enter. Focus moves to the page content, which is outlined inside its edge.
3. Press Tab to move to the next link, or Shift+Tab to move back.

![Portal Overview page in the light theme, with keyboard focus on Skip to content, marked by callout 1.](images/portal-skip-link-focus.png)

1. **Skip to content** appears only while it has keyboard focus.

Every focus outline has at least 3:1 contrast with the color behind it. The browser check composites a translucent outline over the background at each edge before calculating its contrast.

A table wider than the window, such as a request list result in a narrow window, scrolls sideways within the page. Tab reaches the table, and the arrow keys scroll it.

## Appearance

The portal follows the operating system's light or dark setting and has no theme switch of its own. When the setting changes, the open page changes with it, without a reload. Both themes use [Fluent 2](https://fluent2.microsoft.design/) design tokens, the named colors, strokes, and sizes that Microsoft's Fluent design system defines.

| Operating system setting | Portal theme |
|---|---|
| Light | Fluent light theme |
| Dark | Fluent dark theme |
| A contrast theme, such as a Windows contrast theme | The contrast theme's colors, which the browser applies in its forced-colors mode |

In the dark theme, the page keeps the light theme's layout and markers on darker backgrounds.

![Portal Overview page in the dark theme, with callouts on the current page, the test-double notice, and the Management areas section.](images/portal-overview-dark-1280.png)

1. The current page keeps its tinted background and the bar on its left edge.
2. The **Test double** notice has a dark blue background and a bright left border.
3. **Management areas** lists the declared areas, and **Open Management** is underlined in the dark theme's link color.

In a contrast theme, the browser's forced-colors mode replaces every color with one the theme sets and removes the background tints. Borders take the tints' place, so each part still stands out.

![Portal Overview page in a light contrast theme, with callouts on the top bar line, current page, notice, and Management areas section.](images/portal-overview-high-contrast-1280.png)

1. A line separates the top bar from the page.
2. The bar on the current page's left edge uses the theme's highlight color.
3. The **Test double** notice keeps its left border.
4. **Management areas** lists the same areas, and **Open Management** is underlined in the theme's link color.

Focus outlines are 2 pixels wide in every theme. In a contrast theme, the browser chooses their color.

When the window is narrower than 38rem, 608 pixels at the browser's default text size, the Workspace links sit in a row above the page content.

`navigation.js` defines the [Fluent UI](https://github.com/microsoft/fluentui) link and switch components before the page draws: the Workspace links use the link, and the **Feature flags** page uses the switch. The local `portal.js` shows the runtime status. If `navigation.js` is missing, rebuild the portal as the [portal README](../portal/README.md) describes and check that `dist/navigation.js` exists.
