# Azure Double CLI

The `azure-double` command-line program lets people and scripts work with Azure Double from a terminal. Command groups use the form `azure-double <group> [<subgroup>] <command> [arguments]`.

Run `azure-double --help` to see the available command groups and options. Running `azure-double` without arguments shows the same help. Neither invocation starts an emulator or waits for input.

For scripts, use `azure-double --version`. It writes one line to standard output: the package name, a space, and the package version. Help and version both exit with status `0` on success.

An unknown command, unknown option, or extra argument exits with status `2`. The CLI names the unexpected argument on standard error and leaves standard output empty. Run `azure-double --help` to check the spelling and syntax.

## Install the CLI

A release of Azure Double for Linux on x86-64 has three files, which [cargo xtask package](xtask.md#cargo-xtask-package) builds:

| File | What it holds |
|---|---|
| `azure-double-<version>-x86_64-unknown-linux-gnu-install.sh` | The installer: a shell script followed by the files it installs |
| `azure-double-<version>-x86_64-unknown-linux-gnu.tar.gz` | The same files in a `tar.gz` archive |
| `SHA256SUMS` | The SHA-256 checksum of the other two files |

Both install the same files under a prefix: the executable `bin/azure-double`, and `share/doc/azure-double/LICENSE` and `share/doc/azure-double/THIRD-PARTY-NOTICES.txt`.

To install, check the files and run the installer with `sh`. The installer needs no network, compiler, or container engine. It needs only `sh` and the core utilities `id`, `mkdir`, `tail`, `head`, `wc`, `chmod`, `mv`, `rm`, `rmdir`, and `cat`, so it also works where `tar` and `gzip` aren't installed, as in the [Azure Linux](https://learn.microsoft.com/en-us/azure/azure-linux/) 4 core image. Then run `azure-double` in the same shell. In this run, `--name-resolution no` skips the question that [Point Azure's host names at Azure Double](#point-azures-host-names-at-azure-double) describes, so the installer prints the command that makes that change later:

```console
$ sha256sum --check SHA256SUMS
azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh: OK
azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz: OK
$ sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh --name-resolution no
Installed azure-double 0.1.0 in /home/dev/.local/bin/azure-double.
To point Azure's host names at Azure Double later, run: sudo '/home/dev/.local/bin/azure-double' hosts apply
$ azure-double --version
azure-double 0.1.0
```

Where the installer puts the files depends on the account that runs it:

- As root, it installs under `/usr/local`, so `azure-double` is in `/usr/local/bin`, which is on the default `PATH` of every account.
- As any other account, it installs under `~/.local`, so `azure-double` is in `~/.local/bin`. On Azure Linux, the `~/.bashrc` that a new account gets from `/etc/skel` puts `~/.local/bin` on the `PATH` of every Bash login shell.

The installer installs only into a directory that's already on `PATH`, so the command works by name right away. When `~/.local/bin` isn't on `PATH`, it installs nothing, names the directory, and exits with status `1`:

```console
$ sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
azure-double: /home/dev/.local/bin is not on PATH, so nothing was installed.
Add /home/dev/.local/bin to PATH and run this installer again, or run it as root to install into /usr/local/bin.
$ echo "exit $?"
exit 1
```

Run the installer from a file, as `sh <file>`. It reads the files it installs from itself, so it refuses to run from standard input, as in `sh < <file>` or a pipe. It writes each file beside its destination and checks its length, and it replaces the installed files only when every one is complete. An incomplete installer exits with status `1`, says that nothing was installed, and leaves an installed `azure-double` as it was. Running a complete installer again replaces the installed files.

To uninstall, run the installer again with `--uninstall`, as the account that installed it. It first undoes the change from [Point Azure's host names at Azure Double](#point-azures-host-names-at-azure-double) with `azure-double hosts remove`, through `sudo` when that change needs it, then removes the files. When the change can't be undone, it removes nothing, says why, and exits with status `1`, so `azure-double` stays to undo it with. After the archive, delete `bin/azure-double` and the `share/doc/azure-double` directory under the prefix.

On a machine with `tar`, the archive unpacks into a prefix in one command. It holds one directory, named like the archive without `.tar.gz`, and `--strip-components=1` drops that directory's name:

```shell
tar -xzf azure-double-0.1.0-x86_64-unknown-linux-gnu.tar.gz -C /usr/local --strip-components=1
```

[cargo xtask artifact-check](xtask.md#cargo-xtask-artifact-check) checks the files and runs the installer in a clean Azure Linux 4 container, as root and as another account, and checks where it installs, what it prints, what it asks, and that `--uninstall` leaves `/etc/hosts` byte for byte as it was.

### Point Azure's host names at Azure Double

Released clients have Azure's host names built in, such as `graph.microsoft.com`. After it installs the files, the installer offers to make those names reach Azure Double on this machine. It makes the change that [`azure-double hosts apply`](#reach-azure-double-at-public-host-names) makes before the first start: it adds entries for `management.azure.com`, `login.microsoftonline.com`, and `graph.microsoft.com` to `/etc/hosts`, and lets `azure-double` listen on port 443, where the clients connect. While the change is in place, the real Azure endpoints at those names are unreachable from this machine, so the installer says so before it asks, and names the command that undoes it.

The question needs a terminal and the privilege to make the change: the root user, or an account that can run `sudo`. The installer shows the change first, as `azure-double hosts show` prints it, and makes it only when the answer is `y` or `yes`. Any other answer leaves the machine as it was, and the installer prints the one command that makes the change later. `azure-double` works at once either way. These options answer for a script, a container build, or CI:

| Option | What the installer does after installing the files |
|---|---|
| None, on a terminal | Shows the change and asks whether to make it. When there's nothing to add, it says why and doesn't ask. |
| None, without a terminal, or without `sudo` as an account other than root | Makes no change and prints the command for later. |
| `--name-resolution yes` | Makes the change without asking, through `sudo` for an account other than root. Without `sudo` or the root user, it makes no change, says so, and exits with status `1`. |
| `--name-resolution no` | Makes no change and prints the command for later. |

In this run on Azure Linux 4, the account `dev`, which may use `sudo`, answered `y`:

```console
$ sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh
Installed azure-double 0.1.0 in /home/dev/.local/bin/azure-double.

Released Azure clients have Azure's host names built in, such as graph.microsoft.com. To make those names reach Azure Double on this machine, the installer can add entries for them to /etc/hosts, the file the system reads before it asks a DNS server, and let azure-double listen on port 443, where the clients send them. This is the change, as 'azure-double hosts show' prints it:
No Azure Double answered at http://127.0.0.1:7400/, so the command uses the host names that released clients have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph, and keeps the entries the block has. After Azure Double creates or deletes a vault, run 'azure-double hosts apply' again while it runs.
Hosts file: /etc/hosts
+ 127.0.0.1 management.azure.com
+ 127.0.0.1 login.microsoftonline.com
+ 127.0.0.1 graph.microsoft.com
Program: /home/dev/.local/bin/azure-double
+ cap_net_bind_service=ep (may listen on ports below 1024, such as 443)

After this change, the real Azure endpoints at these names are unreachable from this machine until you undo it. To undo it, run: sudo '/home/dev/.local/bin/azure-double' hosts remove
Uninstalling with 'sh azure-double-0.1.0-x86_64-unknown-linux-gnu-install.sh --uninstall' undoes it too.
Make this change now? sudo may ask for your password. [y/N] y
No Azure Double answered at http://127.0.0.1:7400/, so the command uses the host names that released clients have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph, and keeps the entries the block has. After Azure Double creates or deletes a vault, run 'azure-double hosts apply' again while it runs.
Hosts file: /etc/hosts
+ 127.0.0.1 management.azure.com
+ 127.0.0.1 login.microsoftonline.com
+ 127.0.0.1 graph.microsoft.com
Program: /home/dev/.local/bin/azure-double
+ cap_net_bind_service=ep (may listen on ports below 1024, such as 443)
Gave /home/dev/.local/bin/azure-double the permission to listen on ports below 1024. Wrote the Azure Double block in /etc/hosts. Restart programs that were already running, because they may keep connections they opened before. To undo it, run 'azure-double hosts remove' with the same privilege.
To undo this, run: sudo '/home/dev/.local/bin/azure-double' hosts remove
```

`getent hosts graph.microsoft.com` then answers `127.0.0.1`, and `getcap` shows `cap_net_bind_service=ep` on the program, so the first `azure-double start` with an origin on port 443 at those names listens there with no other setup step.

When the change fails, the installer prints the error, the command that undoes any part of the change that was made, and the command that makes it later, and exits with status `1`. `azure-double` is installed and works. Before the first start, `hosts apply` writes `/etc/hosts` only after it gives the port permission, so a permission it can't give leaves `/etc/hosts` as it was.

Before it asks, the installer checks what `hosts apply` would change, so installing again, as for an upgrade, asks only when something is missing:

- When `/etc/hosts` has the entries and the program may listen on port 443, nothing would change. The installer doesn't ask. It prints `Name resolution is already set up: /etc/hosts has the entries Azure Double needs, and 'azure-double hosts apply' would change nothing.` and the command that undoes it. This is the case where every program may listen on port 443, as in a container that Docker starts with its default settings.
- Installing again replaces the program file, and the port permission belongs to that file, so a new copy doesn't have it. Where port 443 needs the permission, the installer shows the entries as kept and the permission as added, and asks. Answering `y` gives the permission and leaves `/etc/hosts` as it is.
- While an Azure Double runs whose listeners use only `localhost` or IP addresses, it lists no host names. When `/etc/hosts` has no Azure Double block, nothing would change, so the installer prints the sentence from `hosts show` that says so, and the command for later.
- When `/etc/hosts` has the block while such an Azure Double runs, `hosts apply` would only take the entries that Azure Double doesn't use out of the block, and the question offers to add entries. So the installer doesn't ask and leaves `/etc/hosts` as it is. It says that name resolution needs nothing added for the Azure Double running now, lists those entries, and prints the command that undoes the setup.

In each case the installer still prints the warning from `hosts show` for a line outside the block that maps one of the names to another address.

`sh <installer> --help` describes the options. [Set up on Azure Linux 4](#set-up-on-azure-linux-4) describes the change, what clears the port permission, and how to undo it.

## Build the CLI

The [Rust workspace](../CONTRIBUTING.md#build-and-check-the-rust-workspace) builds the executable. From the repository root:

1. Build the package.

   ```console
   $ cargo build --locked -p azure-double
       Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.01s
   $ echo "exit $?"
   exit 0
   ```

   The first build also prints a `Compiling` line for each crate.

2. Run the executable from `target/debug`, as the examples on this page do. To run it by name, add `target/debug` to your `PATH`.

## Show help

The help starts with a notice that Azure Double never stands in for Azure in production. `Usage` lists the options, `Commands` lists the commands that stand alone, `Command groups` lists the groups and the syntax that each one uses, `Management commands` lists the commands that read or change a running Azure Double, and `Options` describes each option.

```console
$ ./target/debug/azure-double --help
Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  certificate  Manage the installation root for HTTPS certificates.
  directory    Check a tenant document.
  hosts        Point public host names at this machine's listeners in the hosts file.
  management   Print the reference for the management commands and API.
  portal       Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a path with an error, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  request list            List the requests the listeners answered, oldest first, with what answered each.
  host name list          List the host names that clients on this machine resolve to Azure Double's listeners with azure-double hosts apply.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

## Check a tenant document

A *tenant document* is the JSON file that `azure-double tenant import` reads: one Microsoft Entra tenant, written as the Microsoft Graph v1.0 resources it holds. [Tenants](management.md#tenants) lists its keys and the Graph resource page each one follows. `azure-double directory check <file>` checks a tenant document with the same check the import makes, in [azure-double-directory](../crates/azure-double-directory/src/lib.rs), so a document that passes imports into an empty Azure Double. The command only reads the file: it doesn't change the file, start Azure Double, or contact Azure. Run `azure-double directory --help` to list the command and its syntax.

Check a document after you write or change it, and in a script before you import it. The exit status says whether the document is valid, and the report names the field to fix and the published page that describes it. Use fictional data only; never put a real password or secret in a tenant document.

1. Save this fictional tenant document as `tenant.json`:

   ```json
   {
     "organization": {
       "id": "784a16c7-f35a-4302-aea4-6f8c3619f42c",
       "displayName": "Home",
       "verifiedDomains": [{ "name": "home.test", "isDefault": true, "isInitial": true }]
     },
     "users": [
       {
         "id": "e89b2e30-8b27-434e-886e-ab6c6ded30cb",
         "displayName": "Member",
         "userPrincipalName": "member@home.test",
         "accountEnabled": true,
         "passwordProfile": { "password": "Not-a-real-password-1" }
       }
     ],
     "groups": [
       {
         "id": "3b200c10-c256-4a6e-ab17-77b4b5825602",
         "displayName": "Administrators",
         "mailNickname": "administrators",
         "mailEnabled": false,
         "securityEnabled": true,
         "members@odata.bind": [
           "https://graph.microsoft.com/v1.0/directoryObjects/e89b2e30-8b27-434e-886e-ab6c6ded30cb"
         ]
       }
     ]
   }
   ```

2. Check the document. A valid document prints one line with the tenant ID and how many resources of each kind it holds, and exits with status `0`:

   ```console
   $ ./target/debug/azure-double directory check tenant.json
   {"appRoleAssignments":0,"applications":0,"groups":1,"oauth2PermissionGrants":0,"servicePrincipals":0,"subscriptions":0,"tenant":"784a16c7-f35a-4302-aea4-6f8c3619f42c","users":1,"valid":true}
   $ echo "exit $?"
   exit 0
   ```

On success, the command writes one JSON object to standard output with `valid: true`, the `tenant` ID, and a count for each key of the document other than `organization`, then exits with status `0`. If the file can't be read, isn't JSON, isn't a JSON object, is larger than the 16 MiB a management request can send as `tenant import` sends it, or breaks a rule that `tenant import` enforces, the command writes a JSON object with `valid: false` and an `errors` array to standard error, then exits with status `1`. The check stops at the first problem, as the import does, so the array holds one error with three fields:

| Field | Holds |
|---|---|
| `path` | Where the problem is, such as `users[0].id`. `file` means the file couldn't be read, and `document` means a problem with the document as a whole: it isn't valid JSON, isn't a JSON object, or is too large for `tenant import` to send. |
| `message` | The message `tenant import` gives for the same document, with how to fix it. |
| `doc` | The page that describes the field: the Microsoft Graph reference for the resource or property, or [Tenants](management.md#tenants) for the document as a whole. |

A message can name an ID or sign-in name from the document, as the import's does, but never a password or a client secret. For invalid JSON, it gives the line and column instead of the text. Unknown directory commands and missing or extra arguments exit with status `2` and show the command syntax.

In this run, `bad-id.json` is `tenant.json` with the user's `id` changed to `member`, which isn't a GUID:

```console
$ ./target/debug/azure-double directory check bad-id.json
{"errors":[{"doc":"https://learn.microsoft.com/en-us/graph/api/resources/user","message":"users[0].id is \"member\", which isn't a GUID. Write it as 32 hexadecimal digits in the form 00000000-0000-0000-0000-000000000000.","path":"users[0].id"}],"valid":false}
$ echo "exit $?"
exit 1
```

In this run, the file doesn't exist, so the report names the file as the problem:

```console
$ ./target/debug/azure-double directory check missing.json
{"errors":[{"doc":"https://github.com/Azure/double/blob/main/docs/management.md#tenants","message":"The file can't be read. Check that it exists and that you can read it.","path":"file"}],"valid":false}
$ echo "exit $?"
exit 1
```

The [directory tests](../crates/azure-double/tests/directory.rs) run the check on every document in the [tenant document corpus](../crates/azure-double-directory/tests/corpus.json), which the [import tests](../crates/azure-double-directory/tests/import.rs) also import, and check that both give the same answer.

## Start Azure Double

`azure-double start` runs Azure Double in the foreground: the portal and each emulated Azure service, each on its own listener unless HTTPS services [share a port](#share-a-port-among-https-services). A *listener* is one TCP port that accepts connections. By default, every listener binds `127.0.0.1`, the loopback address that only programs on the same machine can reach, except the [managed identity listener](#run-the-managed-identity-listener), which runs only when asked for and binds the address its origin names. [Choose the addresses that listeners bind](#choose-the-addresses-that-listeners-bind) describes how to bind other addresses. By default each one speaks plain HTTP, which needs no certificate; [Serve a listener over HTTPS](#serve-a-listener-over-https) describes how to make a listener speak HTTPS instead. When every listener accepts connections, the command lists each endpoint and the Azure CLI commands that register those endpoints as a cloud, then waits. Press Ctrl+C, or send SIGINT or SIGTERM, to stop every listener; the command then exits with status `0`.

The following table lists the listeners. Each one uses a fixed port by default, so a cloud registered with the Azure CLI keeps working each time Azure Double starts. Set a port to `0` to let the operating system choose a free one.

| Listener | Serves | Default port | Option |
|---|---|---|---|
| Portal | The [portal](portal.md) pages and `/api/status` | 7400 | `--portal-port <port>` |
| Resource Manager | Azure Resource Manager, the control plane that creates and manages resources | 7401 | `--resource-manager-port <port>` |
| Sign-in authority | The Microsoft Entra sign-in authority, which signs users and applications in and issues their tokens | 7402 | `--authority-port <port>` |
| Microsoft Graph | Microsoft Graph, the API for directory objects such as users, groups, and applications | 7403 | `--graph-port <port>` |
| Key Vault | Azure Key Vault, which stores secrets, keys, and certificates. A client reaches each vault at its own host name, as [Register with the Azure CLI](#register-with-the-azure-cli) describes | 7404 | `--key-vault-port <port>` |

Each listener serves the routes of the [providers](providers.md) built into the executable for its service. A path that no route matches gets `501` on every listener but the portal, which serves its own pages for it, as the [provider guide](providers.md#matching-order) describes.

By default every service starts. `--service <name>` starts only that service and the services it needs, and can repeat. `azure-double service show` lists what is running, and why. A request for a service that isn't running gets an error that names the `--service` option that would start it. A name that isn't a service, a need nothing offers, and conflicting services fail before any listener binds. [Services](registry.md) describes the registry.

Every listener records each request it answers in a log that `azure-double request list` shows, keeping the newest 1,000 in memory. `--request-log <path>` also appends each entry to a file as JSON Lines. [Request log](management.md#request-log) describes the entries and how to read them when a client fails.

In this run, `timeout` sends SIGINT after two seconds, as Ctrl+C does:

```console
$ timeout --preserve-status -s INT 2 ./target/debug/azure-double start
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   http://127.0.0.1:7401/
  Sign-in authority  http://127.0.0.1:7402/
  Microsoft Graph    http://127.0.0.1:7403/
  Key Vault          http://127.0.0.1:7404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager http://127.0.0.1:7401/ --endpoint-active-directory http://127.0.0.1:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id http://127.0.0.1:7403/ --suffix-keyvault-dns .vault.localhost:7404 --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
$ echo "exit $?"
exit 0
```

For scripts, `--output json` writes one JSON object when every listener is ready, instead of the banner:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --output json
{"endpoints":{"authority":"http://127.0.0.1:43229/","graph":"http://127.0.0.1:43167/","keyVault":"http://127.0.0.1:33551/","portal":"http://127.0.0.1:45957/","resourceManager":"http://127.0.0.1:34489/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":45957,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":34489,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":43229,"scheme":"http","service":"authority"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":43167,"scheme":"http","service":"graph"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":33551,"scheme":"http","service":"keyVault"}],"ready":true}
```

`endpoints` maps each service to the address that clients use. `hosts` holds one entry for each service, in the order of the listener table, with these fields:

| Field | Value |
|---|---|
| `service` | `portal`, `resourceManager`, `authority`, `graph`, `keyVault`, or `managedIdentity` |
| `scheme` | `http` or `https` |
| `host` | The host name that clients use. For a plain-HTTP listener, it's the first address that the listener binds, in the form a URL writes it, such as `127.0.0.1`, `[::1]`, or the managed identity listener's `169.254.169.254`; `127.0.0.1` stands for `0.0.0.0`, and `[::1]` for `::`. For an HTTPS listener, it's the origin's host, which can be a wildcard such as `*.vault.azure.net` |
| `port` | The port that the listener accepts connections on, the same for each of its addresses |
| `bind` | The addresses that the listener binds, such as `127.0.0.1` and `::1` |

Services that [share a port](#share-a-port-among-https-services) each have their own entry, with the same port. The [managed identity listener](#run-the-managed-identity-listener) adds an entry last, and a `managedIdentity` object, when it runs.

The command binds every listener before it prints anything. If one can't bind, it closes the listeners it already bound, writes the reason and the options that move that listener to standard error, and exits with status `1`. When services share the port, the error names each of them and each option that sets the port. In this run, another `azure-double start` already uses the default ports:

```console
$ ./target/debug/azure-double start --portal-port 0 --authority-port 0 --graph-port 0
Port 7401 is already in use, so the Resource Manager listener can't start. Stop the program that uses it, or choose another port with --resource-manager-port.
$ echo "exit $?"
exit 1
```

When the Resource Manager and sign-in authority origins share port 18443 and another program holds it, the error names both:

```text
Port 18443 is already in use, so the listener that Resource Manager and sign-in authority share can't start. Stop the program that uses it, or choose another port with --resource-manager-origin and --authority-origin.
```

On Linux, when a listener can't listen on a port below 1024 for lack of the permission, the message names the command that gives it, as [Reach Azure Double at public host names](#reach-azure-double-at-public-host-names) describes.

An unknown option, a missing value, an invalid port, two listeners given the same port other than `0` (unless both are HTTPS services that [share the port](#share-a-port-among-https-services)), or an output format other than `json` exits with status `2`, as other [usage errors](#usage-errors) do. Run `azure-double start --help` to list the options. The defaults count, so `--graph-port 7400` clashes with the portal:

```text
--portal-port and --graph-port both choose port "7400". Run 'azure-double start --help' for usage.
```

### Run the managed identity listener

A managed identity lets code on an Azure resource get tokens without a secret of its own: the code asks an endpoint on the resource, and the Azure SDKs' managed identity credentials find that endpoint the way the resource's documentation describes. `--managed-identity-origin <origin>` runs a plain-HTTP listener that serves both endpoints that the [Azure SDKs](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/overview) use:

| Endpoint | Path | Where a client finds it |
|---|---|---|
| The Azure Instance Metadata Service (IMDS) token endpoint of a virtual machine | `/metadata/identity/oauth2/token` | `http://169.254.169.254` ([How to use managed identities on a VM to get a token](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http)), unless `AZURE_POD_IDENTITY_AUTHORITY_HOST` is set, as the [client table](#use-app-service-managed-identity) shows |
| The App Service and Azure Functions token endpoint | `/MSI/token` | `IDENTITY_ENDPOINT`, with the secret `IDENTITY_HEADER` sent as the `X-IDENTITY-HEADER` request header ([REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference)) |

The listener's host is `managedIdentity`, the name that [fault rules](management.md#fault-rules) and the [request log](management.md#request-log) use. A [provider](providers.md) serves the token paths with routes on `Host::ManagedIdentity`; without one, they get `501 Not Implemented` with a JSON error body, like any path that no route serves on a service listener.

Before a provider sees an IMDS token request, the listener checks its `Metadata` header. A request without `Metadata: true`, in lowercase, gets the `400` that IMDS documents for it, `bad_request_102` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), and the request log records it as answered by `metadata-header`:

```json
{"error":"bad_request_102","error_description":"Required metadata header not specified"}
```

The origin is `http://<address>` or `http://<address>:<port>`, with no path. The port defaults to `80`, IMDS's port, and `0` lets the operating system choose one. `<address>` is an IPv4 loopback address, such as `127.0.0.1`, or `169.254.169.254`. Any other origin is a usage error.

#### Serve the IMDS address

Released clients send IMDS requests to `169.254.169.254` port `80`, and none of the IMDS documentation describes a way to send them elsewhere. MSAL.NET and MSAL Python send them to the address in `AZURE_POD_IDENTITY_AUTHORITY_HOST` when it's set, as the [client table](#use-app-service-managed-identity) shows, so leave it unset. To serve those clients unchanged, the listener binds that address, so the address must belong to a network interface where Azure Double runs. Azure Double never adds it: when no interface has it, `start` exits with status `1`:

```text
The managed identity listener can't listen on 169.254.169.254, because no network interface here has that address. Add the address first, as 'azure-double start --help' describes, or choose a loopback origin with --managed-identity-origin.
```

In a container, give the address to Azure Double's container on an internal network, and run the clients in containers on the same network. Nothing changes on the host. With Podman:

```console
$ podman network create --internal --subnet 169.254.169.0/24 imds
$ podman run -d --name azure-double --network imds --ip 169.254.169.254 <image> azure-double start --managed-identity-origin http://169.254.169.254 --output json
$ podman run --rm --network imds <client image> <client command>
```

`--internal` keeps the network off every other network, including the internet. A client container on the network reaches `http://169.254.169.254/metadata/identity/oauth2/token` as it would on a virtual machine. Port `80` is below 1024, so Azure Double's process needs root inside its container, as above, or the `CAP_NET_BIND_SERVICE` capability.

On an Azure Linux 4 host without containers, an administrator adds the address to the loopback interface with `sudo ip address add 169.254.169.254/32 dev lo`, from the `iproute` package (`sudo tdnf install iproute`), and removes it with `sudo ip address del 169.254.169.254/32 dev lo`. This step was checked only in a container: as root, with the `NET_ADMIN` capability, in the Azure Linux 4 core image `mcr.microsoft.com/azurelinux/core:4-2026120601`, where it let the listener start on `169.254.169.254`. Don't add the address on an Azure virtual machine, where it would hide the real IMDS.

#### Use App Service managed identity

The listener checks every request to `/MSI/token` before any provider sees it. A request whose `X-IDENTITY-HEADER` isn't the listener's secret gets `401`, which the request log records as answered by `identity-header`. App Service documents no error body, so the body is the managed identity token error that Microsoft documents for a malformed request, `invalid_request` ([HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference)), in the OAuth 2.0 error fields ([RFC 6749, section 5.2](https://www.rfc-editor.org/rfc/rfc6749#section-5.2)):

```json
{"error":"invalid_request","error_description":"The X-IDENTITY-HEADER header doesn't match IDENTITY_HEADER."}
```

The secret is 32 random hexadecimal digits, new each start, unless `--managed-identity-header <secret>` gives one: printable ASCII with no spaces. A test that sets its client's environment before Azure Double starts gives the value it set. The banner prints the two settings after the Azure CLI commands, and `--output json` gives them as `managedIdentity.appService`:

```console
$ ./target/debug/azure-double start --portal-port 0 --resource-manager-port 0 --authority-port 0 --graph-port 0 --key-vault-port 0 --managed-identity-origin http://127.0.0.1:0 --managed-identity-header synthetic-secret --output json
{"endpoints":{"authority":"http://127.0.0.1:37691/","graph":"http://127.0.0.1:40603/","keyVault":"http://127.0.0.1:46585/","managedIdentity":"http://127.0.0.1:36675/","portal":"http://127.0.0.1:38485/","resourceManager":"http://127.0.0.1:41845/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":38485,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":41845,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":37691,"scheme":"http","service":"authority"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":40603,"scheme":"http","service":"graph"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":46585,"scheme":"http","service":"keyVault"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":36675,"scheme":"http","service":"managedIdentity"}],"managedIdentity":{"appService":{"IDENTITY_ENDPOINT":"http://127.0.0.1:36675/MSI/token","IDENTITY_HEADER":"synthetic-secret"}},"ready":true}
```

Set `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` to those values in the client's environment. Leave `IDENTITY_SERVER_THUMBPRINT`, `MSI_ENDPOINT`, `MSI_SECRET`, and `IMDS_ENDPOINT` unset: with them, the clients choose Service Fabric, Cloud Shell, or Azure Arc instead of App Service. For IMDS, leave all of these unset, and `AZURE_POD_IDENTITY_AUTHORITY_HOST` too: with it, the clients send IMDS requests to its address instead of `169.254.169.254`. The banner says the same. The clients read these variables:

| Client | Managed identity source | Reads |
|---|---|---|
| Azure.Identity for .NET, through MSAL.NET 4.93.0 (`Microsoft.Identity.Client`) | [`AppServiceManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/AppServiceManagedIdentitySource.cs), [`ImdsManagedIdentitySource.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |
| azure-identity 1.27.1 for Python | [`_credentials/managed_identity.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/managed_identity.py), [`_credentials/imds.py`](https://github.com/Azure/azure-sdk-for-python/blob/azure-identity_1.27.1/sdk/identity/azure-identity/azure/identity/_credentials/imds.py) | The same, through MSAL Python |
| MSAL Python 1.40.0 (`msal`) | [`managed_identity.py`](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py) | `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` for App Service; `AZURE_POD_IDENTITY_AUTHORITY_HOST` for IMDS, in place of `http://169.254.169.254` |

Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0 get a token from IMDS at `169.254.169.254` on this network. Azure.Identity also gets one from App Service.

#### What the listener supports

Each behavior of the listener, whether Azure Double supports it, the source it follows, and the released clients that it was run with. A provider route issues the tokens themselves.

| Behavior | Status | Source | Released clients |
|---|---|---|---|
| Serves IMDS token requests at `http://169.254.169.254/metadata/identity/oauth2/token` | Implemented and tested | [Get a token using HTTP](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#get-a-token-using-http) | Azure.Identity 1.21.0 with MSAL.NET 4.93.0; azure-identity 1.27.1 with MSAL Python 1.40.0 |
| Answers an IMDS token request without `Metadata: true` with `400` and `bad_request_102` | Implemented and tested | [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) | None |
| Serves App Service token requests at `IDENTITY_ENDPOINT` that carry `IDENTITY_HEADER` as `X-IDENTITY-HEADER` | Implemented and tested | [REST endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference) | Azure.Identity 1.21.0 with MSAL.NET 4.93.0 |
| The status and body of an App Service token request with a missing or wrong `X-IDENTITY-HEADER` | Unresolved: App Service documents no error response. The listener answers `401` with `invalid_request`, the VM page's [HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference) | None for App Service | Azure.Identity 1.21.0 with MSAL.NET 4.93.0, which reads `error` and `error_description` from [`ManagedIdentityErrorResponse.cs`](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ManagedIdentityErrorResponse.cs) |
| IMDS requests sent to the address in `AZURE_POD_IDENTITY_AUTHORITY_HOST` | Unsupported: Microsoft Learn doesn't document the variable | [MSAL.NET 4.93.0](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs), [MSAL Python 1.40.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/v1.40.0/msal/managed_identity.py) | None |

### Serve a listener over HTTPS

Some released clients refuse plain HTTP. They ask for sign-in metadata, keys, and tokens only over HTTPS. The Microsoft Graph .NET client takes a base address from the application ([`GraphServiceClient` constructors at 5.99.0](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/5.99.0/src/Microsoft.Graph/GraphServiceClient.cs#L30-L93)), but when the application's code passes none, it calls `https://graph.microsoft.com/v1.0` ([`BaseGraphServiceClient.cs`](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/5.99.0/src/Microsoft.Graph/Generated/BaseGraphServiceClient.cs#L477-L480)). Such an application reaches Azure Double only through a listener at `graph.microsoft.com` with a certificate for that name. [Clients that refuse HTTP](design/values.md#clients-that-refuse-http) describes them. For these clients, give a listener an *origin*, the scheme, host, and port that clients use to reach it, in place of its port option. The listener then speaks HTTPS, and each listener without an origin keeps speaking plain HTTP. The portal has no origin option, because the [management commands](#manage-a-running-azure-double) reach it only over plain HTTP.

| Listener | Option |
|---|---|
| Resource Manager | `--resource-manager-origin <origin>` |
| Sign-in authority | `--authority-origin <origin>` |
| Microsoft Graph | `--graph-origin <origin>` |
| Key Vault | `--key-vault-origin <origin>` |

An origin is `https://<host>` or `https://<host>:<port>`. The host can also be a *wildcard*: `*.` followed by a DNS name, such as `*.vault.azure.net`. A wildcard covers each name exactly one label below that DNS name, such as `contoso.vault.azure.net`, but not `vault.azure.net` or `a.b.vault.azure.net` ([RFC 9525, section 6.3](https://www.rfc-editor.org/rfc/rfc9525#section-6.3)). Quote an origin with a wildcard, so that the shell passes the `*` through. Without a port, the listener uses 443, the HTTPS default. A port of `0` lets the operating system choose a free one, and the endpoint that the command reports names the port it chose. Azure Double doesn't resolve the host name, so a client must resolve it to an address that the listener binds, such as `127.0.0.1`, for example through the hosts file entries that `azure-double hosts apply` writes, or `curl --resolve`. When the host is `localhost` or a name under it, such as `*.vault.localhost`, the listener binds `::1` as well as `127.0.0.1`, because a client can resolve `localhost` to either address and try `::1` first. On a machine without the IPv6 loopback address, such as a container started with IPv6 turned off, it binds only `127.0.0.1`. Linux lets only privileged programs listen on a port below 1024, such as 443, unless the system lowers that limit. [Reach Azure Double at public host names](#reach-azure-double-at-public-host-names) describes the one-time setup that does both.

In each TLS handshake, the client names the host it wants, through *server name indication* (SNI). Each HTTPS listener presents the certificate for that name:

- An operator's certificate, when its name is the name the client asks for, or a wildcard that covers that name. A certificate for the exact name wins over a wildcard. `--host-certificate <name>=<certificate>,<key>` supplies one from a PEM certificate file and a PEM key file. The name is a DNS name, including `localhost` and names under it, or a wildcard such as `*.vault.azure.net` or `*.vault.localhost`, and the certificate must then list that same wildcard. The name can't be an IP address, because TLS clients never send one as the server name ([RFC 6066, section 3](https://www.rfc-editor.org/rfc/rfc6066#section-3)). Repeat the option for each name. The [certificates design](design/certificates.md#host-certificates) lists the checks a host certificate must pass.
- Otherwise, a certificate from the installation root. Each time the command starts, it issues a new certificate for `localhost`, every name one label below `vault.localhost`, `127.0.0.1`, and `::1`. A client accepts that certificate once it trusts the root, for example through the settings that `azure-double certificate env` prints or the file that `azure-double certificate export` writes.

When some name that an HTTPS listener serves has no operator's certificate, the command creates the installation root if it doesn't exist, as [Manage the installation root](#manage-the-installation-root) describes, and every service trusts it. The names an HTTPS listener serves are its origins' hosts, `login.microsoftonline.com` for the sign-in authority, and, when the Key Vault origin isn't a wildcard, each `<vault>.vault.localhost`, which only the installation root's certificate covers. So a Key Vault origin that isn't a wildcard always needs the installation root. When operator certificates cover all the other names, the command neither creates nor reads the installation root, and no service trusts it. The certificate that a listener then presents to a client that connects to an IP address, or that sends no server name, comes from a root that exists only in that process, so no client accepts it. [Serve every listener from your own certificate authority](#serve-every-listener-from-your-own-certificate-authority) shows such a run.

Azure Double never issues a certificate for any other name, such as `graph.microsoft.com`, and the root's name constraints make clients reject any certificate for another name that the root signs. An origin with another host therefore needs the operator's certificate for that host, issued by a certificate authority that the client trusts, such as a root that a test run creates for itself. Each HTTPS listener presents an operator's certificate only for the hosts of its own services. The sign-in authority also has the host `login.microsoftonline.com`, whatever its origin, so with a certificate for that name, the authority's listener completes a handshake for it on the authority's own port. A client that reaches a listener through another listener's host gets the certificate for `localhost` instead, and rejects it if it checks the name. A listener with one service serves that service's routes, whatever name the client connects with, such as `localhost`, a name under `vault.localhost`, or an IP address. A listener that several services share chooses the service by name, as [Share a port among HTTPS services](#share-a-port-among-https-services) describes.

In this run, the root user starts Azure Double in a Linux container. `login.pem` and `graph.pem` are certificates for `login.microsoftonline.com` and `graph.microsoft.com` that the test run's own root, `run-root.pem`, issued, and `login-key.pem` and `graph-key.pem` hold their keys:

```console
# azure-double certificate export > root.pem
# azure-double start --authority-origin https://localhost:18443 --graph-origin https://graph.microsoft.com --key-vault-origin https://localhost:18444 --host-certificate login.microsoftonline.com=login.pem,login-key.pem --host-certificate graph.microsoft.com=graph.pem,graph-key.pem
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   http://127.0.0.1:7401/
  Sign-in authority  https://localhost:18443/
  Microsoft Graph    https://graph.microsoft.com/
  Key Vault          https://localhost:18444/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager http://127.0.0.1:7401/ --endpoint-active-directory https://localhost:18443 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://graph.microsoft.com/ --suffix-keyvault-dns .vault.localhost:18444 --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
```

From another shell in the same container, curl reaches each HTTPS listener and checks its certificate against the root that issued it. `--resolve` sends a name to `127.0.0.1` without a hosts file entry. This build has no providers, so each listener answers `501` with an Azure error body that names the method and path. The last request trusts only the installation root, which never certifies `graph.microsoft.com`, so curl refuses the connection and exits with status `60`:

```console
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem https://localhost:18443/
501
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve login.microsoftonline.com:18443:127.0.0.1 https://login.microsoftonline.com:18443/
501
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve graph.microsoft.com:443:127.0.0.1 https://graph.microsoft.com/v1.0/me
501
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert root.pem --resolve contoso.vault.localhost:18444:127.0.0.1 https://contoso.vault.localhost:18444/
501
# curl -sS --cacert run-root.pem --resolve graph.microsoft.com:443:127.0.0.1 https://graph.microsoft.com/v1.0/me
{"error":{"code":"NotImplemented","message":"Azure Double doesn't emulate GET /v1.0/me."}}
# curl -sS -o /dev/null --cacert root.pem --resolve graph.microsoft.com:443:127.0.0.1 https://graph.microsoft.com/v1.0/me
curl: (60) SSL certificate problem: unable to get local issuer certificate
More details here: https://curl.se/docs/sslcerts.html

curl failed to verify the legitimacy of the server and therefore could not
establish a secure connection to it. To learn more about this situation and
how to fix it, please visit the webpage mentioned above.
# echo $?
60
```

For scripts, `--output json` reports each HTTPS endpoint by its origin, such as `"authority":"https://localhost:18443/"`.

These problems are usage errors, which exit with status `2`:

- An origin that isn't `https://` followed by a host and an optional port. The host is a DNS name, a wildcard, or an IPv4 address. An IPv6 address such as `[::1]` is refused; use `localhost`, whose listener binds `::1` too.
- A port option and an origin option for the same listener.
- An origin whose host is neither `localhost` nor `127.0.0.1` and has no `--host-certificate` whose name is that host or a wildcard that covers it. A wildcard origin needs a `--host-certificate` with the same wildcard.
- A `--host-certificate` when no listener has an origin.
- Two HTTPS origins with the same host and port, or an HTTPS origin and a plain-HTTP listener on the same port. The sign-in authority also serves `login.microsoftonline.com` on its port, because MSAL.NET sends instance discovery to that host, so no other origin can name that host on the same port.

```text
The Microsoft Graph origin https://graph.microsoft.com names a host Azure Double has no certificate for. Give its certificate with --host-certificate graph.microsoft.com=<certificate>,<key>, or use localhost or 127.0.0.1. Run 'azure-double start --help' for usage.
--authority-origin and --graph-origin both serve localhost on port "18443". Run 'azure-double start --help' for usage.
--authority-origin and --graph-origin both serve login.microsoftonline.com on port "18443". Run 'azure-double start --help' for usage.
--authority-origin and --graph-port both choose port "18443". Run 'azure-double start --help' for usage.
```

When the command can't create or read the installation root, or can't load a host certificate, it names the problem on standard error before any listener binds, and exits with status `1`. It loads the host certificates first, so a start refused for one leaves the state directory as it was. Here, `graph.pem` doesn't exist in the current directory:

```console
# azure-double start --graph-origin https://graph.microsoft.com --host-certificate graph.microsoft.com=graph.pem,graph-key.pem
Azure Double can't serve HTTPS: host certificate for graph.microsoft.com: cannot read graph.pem: I/O error: No such file or directory (os error 2)
```

#### What Azure Double trusts

Azure Double's own services, such as an emulator that reads the sign-in authority's signing keys to check a token, call HTTPS servers with no trust setting of their own. Every service trusts the same things, and nothing else, not even the system trust store:

- The installation root, which issues the certificates for `localhost` that the listeners present, as [Manage the installation root](#manage-the-installation-root) describes, when some name that an HTTPS listener serves has no operator's certificate.
- Each certificate given with `--host-certificate`, for the names it lists. A server that presents exactly that certificate is trusted, whoever issued it, such as a test issuer outside Azure Double that presents the same certificate at `localhost`.
- Each certificate that follows the first in a `--host-certificate` certificate file. To add a root, put it after the host certificate in that file. Every service then trusts any server certificate that root issued, on any port, including servers outside Azure Double.

A service refuses any other server during the TLS handshake, before it sends a request. Azure Double reads these files and the installation root when `start` runs, so a change, such as `azure-double certificate rotate`, applies at the next start. When every listener serves plain HTTP, Azure Double records nothing to trust, and a service refuses every HTTPS server.

In this run, `graph.pem` holds the certificate for `graph.microsoft.com` and then `run-root.pem`, the test run's root that issued it. That certificate covers the only name an HTTPS listener serves, so every service trusts the certificate for `graph.microsoft.com` and every certificate that `run-root.pem` issued, and not the installation root:

```console
# cat graph-leaf.pem run-root.pem > graph.pem
# azure-double start --graph-origin https://graph.microsoft.com --host-certificate graph.microsoft.com=graph.pem,graph-key.pem
```

#### Share a port among HTTPS services

Released clients reach Microsoft Graph at `https://graph.microsoft.com` and each vault at `https://<vault>.vault.azure.net`, so both need port 443. HTTPS services whose origins give the same port share one listener on that port. Each service on it needs its own host. A plain-HTTP listener can't use the port, and port `0` is never shared, because the operating system chooses a different port for each listener.

The shared listener presents the certificate for the name in the handshake, as every HTTPS listener does. It then sends each request to the service whose host the request names. A request names its host in the `Host` header, or in the request target when the target is an absolute URL, which takes precedence ([RFC 9112, section 3.2.2](https://www.rfc-editor.org/rfc/rfc9112#section-3.2.2)). A service whose host is the exact name wins over a service whose wildcard covers it. The listener answers `421 Misdirected Request`, with the body `Misdirected request.`, in either of these cases ([RFC 9110, section 15.5.20](https://www.rfc-editor.org/rfc/rfc9110#section-15.5.20)):

- No service on the listener has the host that the request names.
- The request names a host other than the one the client named in the handshake, because the certificate that the client accepted might not cover it. A client that connects to an IP address names no host in the handshake ([RFC 6066, section 3](https://www.rfc-editor.org/rfc/rfc6066#section-3)), so on such a connection the request must name an IP address too.

A handshake for a name that no service on the listener has gets the certificate for `localhost`, even when another listener has an operator's certificate for that name. A client that checks the name rejects it before it sends a request. When operator certificates cover every name, that certificate comes from a root that exists only in the running process, so a client rejects it for its issuer instead. The [request log](management.md#request-log) records each `421`, with `misdirected` as what answered it. A client that sends `Expect: 100-continue` gets the `421` without sending its body.

To serve the sign-in authority on a shared port, give it an origin on that port, such as `https://login.microsoftonline.com`. The authority also has the host `login.microsoftonline.com` when its origin names another host, so on its own port, a request for `login.microsoftonline.com` reaches the authority, and an authority at `https://localhost:18443` answers `login.microsoftonline.com` on port 18443. No other listener presents the certificate for `login.microsoftonline.com`.

MSAL.NET needs the authority on port 443 even when the authority has another origin. MSAL.NET 4.90.1 and later versions, such as 4.93.0, send the instance discovery request for an authority whose host isn't a Microsoft cloud's, such as `localhost`, to `https://login.microsoftonline.com/common/discovery/instance` on port 443, whatever the authority's port. For an authority at `login.microsoftonline.com`, they send it to the authority's own port ([`NetworkMetadataProvider.cs`, 4.90.1](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/2e5ecc708f00ff3db93d823cf3d802cba945090f/src/client/Microsoft.Identity.Client/Instance/Discovery/NetworkMetadataProvider.cs#L117-L127)). So for an application that uses MSAL.NET, serve the authority at `https://login.microsoftonline.com` on the port that Microsoft Graph and Key Vault share. With the authority at `https://localhost:18443`, the request goes to port 443, where the authority isn't. The listener there, whether Microsoft Graph has it alone or shares it with Key Vault, presents the certificate for `localhost` to a client that asks for `login.microsoftonline.com`, so MSAL.NET refuses the connection.

In this run, `vault.pem` is a certificate for `*.vault.azure.net` that `run-root.pem` issued, and `vault-key.pem` holds its key. The other files are the ones from the previous run. Azure Double serves the sign-in authority, Microsoft Graph, and every vault on port 443:

```console
# azure-double start --authority-origin https://login.microsoftonline.com --graph-origin https://graph.microsoft.com --key-vault-origin 'https://*.vault.azure.net' --host-certificate login.microsoftonline.com=login.pem,login-key.pem --host-certificate graph.microsoft.com=graph.pem,graph-key.pem --host-certificate '*.vault.azure.net=vault.pem,vault-key.pem'
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   http://127.0.0.1:7401/
  Sign-in authority  https://login.microsoftonline.com/
  Microsoft Graph    https://graph.microsoft.com/
  Key Vault          https://*.vault.azure.net/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager http://127.0.0.1:7401/ --endpoint-active-directory https://login.microsoftonline.com --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://graph.microsoft.com/ --suffix-keyvault-dns .vault.azure.net --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
```

From another shell, each name reaches its own service. This build has no providers for these services, so each one answers `501`. A request whose `Host` header names a vault, on a connection that the client made for `graph.microsoft.com`, gets `421`. Operator certificates cover every name these listeners serve, so the command neither creates nor trusts the installation root. No certificate covers `localhost` or a name two labels below `vault.azure.net`, so for those names the listener presents a certificate from a root that exists only in the running process, and curl refuses it and exits with status `60`:

```console
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve login.microsoftonline.com:443:127.0.0.1 'https://login.microsoftonline.com/common/discovery/instance?api-version=1.1'
501
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve graph.microsoft.com:443:127.0.0.1 https://graph.microsoft.com/v1.0/me
501
# curl -sS -o /dev/null -w '%{http_code}\n' --cacert run-root.pem --resolve contoso.vault.azure.net:443:127.0.0.1 https://contoso.vault.azure.net/secrets
501
# curl -sS -w '%{http_code}\n' --cacert run-root.pem --resolve graph.microsoft.com:443:127.0.0.1 -H 'Host: contoso.vault.azure.net' https://graph.microsoft.com/secrets
Misdirected request.
421
# curl -sS -o /dev/null --cacert run-root.pem --resolve a.b.vault.azure.net:443:127.0.0.1 https://a.b.vault.azure.net/
curl: (60) SSL certificate problem: unable to get local issuer certificate
More details here: https://curl.se/docs/sslcerts.html

curl failed to verify the legitimacy of the server and therefore could not
establish a secure connection to it. To learn more about this situation and
how to fix it, please visit the webpage mentioned above.
```

With `--output json`, the `hosts` array gives each service on the shared port its own entry:

```json
{"endpoints":{"authority":"https://login.microsoftonline.com/","graph":"https://graph.microsoft.com/","keyVault":"https://*.vault.azure.net/","portal":"http://127.0.0.1:7400/","resourceManager":"http://127.0.0.1:7401/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7400,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7401,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"login.microsoftonline.com","port":443,"scheme":"https","service":"authority"},{"bind":["127.0.0.1"],"host":"graph.microsoft.com","port":443,"scheme":"https","service":"graph"},{"bind":["127.0.0.1"],"host":"*.vault.azure.net","port":443,"scheme":"https","service":"keyVault"}],"ready":true}
```

#### Serve every listener from your own certificate authority

A user running several local emulators can give them all certificates from one certificate authority, so a client trusts that one root for every emulator. Azure Double takes such a certificate and its key for every HTTPS listener, as other servers take a default certificate path and key path. When the certificates cover every name the listeners serve, Azure Double neither creates nor trusts its installation root, so the run leaves nothing in the state directory.

In this run, `chain.pem` holds a certificate for `localhost`, `*.vault.localhost`, and `login.microsoftonline.com`, followed by `ca.pem`, the root that issued it, and `key.pem` holds its key. The sign-in authority serves `login.microsoftonline.com` on its own port too, so the certificate names it:

```console
$ azure-double start --resource-manager-origin https://localhost:17401 --authority-origin https://localhost:17402 --graph-origin https://localhost:17403 --key-vault-origin 'https://*.vault.localhost:17404' --host-certificate localhost=chain.pem,key.pem --host-certificate '*.vault.localhost=chain.pem,key.pem' --host-certificate login.microsoftonline.com=chain.pem,key.pem
Azure Double is running on this machine. It never stands in for Azure in production.

  Portal             http://127.0.0.1:7400/
  Resource Manager   https://localhost:17401/
  Sign-in authority  https://localhost:17402/
  Microsoft Graph    https://localhost:17403/
  Key Vault          https://*.vault.localhost:17404/

To use the Azure CLI with Azure Double, register it as a cloud and select it:

  az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:17401/ --endpoint-active-directory https://localhost:17402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:17403/ --suffix-keyvault-dns .vault.localhost:17404 --skip-endpoint-discovery
  az cloud set --name AzureDouble

Press Ctrl+C to stop.
```

From another shell, curl trusts only `ca.pem` and reaches every listener. The authority answers its discovery document, Microsoft Graph asks for a token, and the other services, which have no provider in this build, answer `501`:

```console
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert ca.pem 'https://localhost:17401/subscriptions?api-version=2022-12-01'
501
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert ca.pem https://localhost:17402/common/v2.0/.well-known/openid-configuration
200
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert ca.pem https://localhost:17403/v1.0/me
401
$ curl -sS -o /dev/null -w '%{http_code}\n' --cacert ca.pem --resolve contoso.vault.localhost:17404:127.0.0.1 'https://contoso.vault.localhost:17404/secrets?api-version=7.5'
501
```

On Windows, curl that uses Schannel checks revocation, so add `--ssl-no-revoke` when the root publishes no revocation list. A client that connects to an IP address, such as `https://127.0.0.1:17403`, sends no server name, so it gets a certificate from a root that exists only in the running process, and refuses it. `--host-certificate` can't name an IP address.

In a container, mount the files and give the same options, as the Microsoft Graph acceptance suite does in `tests/acceptance/graph/suite.toml`. To reach the listeners from the host, publish their ports and make them bind every address in the container with `--bind 0.0.0.0`, as [Choose the addresses that listeners bind](#choose-the-addresses-that-listeners-bind) describes. Clients on the host then use the same `https://localhost:<port>` origins and the same `ca.pem`:

```console
$ podman run -d --name azure-double -p 17401-17404:17401-17404 -v ./certs:/certs:ro <image> azure-double start --bind 0.0.0.0 --resource-manager-origin https://localhost:17401 --authority-origin https://localhost:17402 --graph-origin https://localhost:17403 --key-vault-origin 'https://*.vault.localhost:17404' --host-certificate localhost=/certs/chain.pem,/certs/key.pem --host-certificate '*.vault.localhost=/certs/chain.pem,/certs/key.pem' --host-certificate login.microsoftonline.com=/certs/chain.pem,/certs/key.pem
```

### Choose the addresses that listeners bind

By default, every listener binds `127.0.0.1`, and an HTTPS listener whose host is `localhost` or a name under it also binds `::1`, so only programs on the same machine can reach Azure Double. A client in another container or on another machine can't. `--bind <address>` makes every listener except the portal's and the managed identity listener bind the IP address it names, in place of `127.0.0.1` and `::1`. Repeat it to bind more than one address. `0.0.0.0` stands for every IPv4 address on the machine, and `::` for every IPv6 address. A listener binds the same port on each address, and its IPv6 sockets accept only IPv6 connections, so `0.0.0.0` and `::` can share a port. To keep loopback as well, name it too, as in `--bind 127.0.0.1 --bind <address>`.

The portal's listener binds `127.0.0.1` whatever `--bind` names, because it serves the [management API](management.md), which has no authentication. Any program that reaches the management API can change the tenant data and the fault rules of the running Azure Double ([CWE-306: Missing Authentication for Critical Functionality](https://cwe.mitre.org/data/definitions/306.html)).

The [managed identity listener](#run-the-managed-identity-listener), when it runs, binds the address its origin names, such as `169.254.169.254` or a loopback address, whatever `--bind` names. Released clients look for the managed identity endpoints only at that address.

The emulated services have no authentication either. A machine that reaches an address that `--bind` names beyond loopback can call them, so the command warns about each such address on standard error. In this run, every service but the portal accepts connections on every IPv4 and IPv6 address of the machine:

```console
$ ./target/debug/azure-double start --bind 0.0.0.0 --bind :: --output json
Warning: --bind 0.0.0.0 lets any machine that reaches this address call the emulated services. The portal and the management API stay on 127.0.0.1.
Warning: --bind :: lets any machine that reaches this address call the emulated services. The portal and the management API stay on 127.0.0.1.
{"endpoints":{"authority":"http://127.0.0.1:7402/","graph":"http://127.0.0.1:7403/","keyVault":"http://127.0.0.1:7404/","portal":"http://127.0.0.1:7400/","resourceManager":"http://127.0.0.1:7401/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7400,"scheme":"http","service":"portal"},{"bind":["0.0.0.0","::"],"host":"127.0.0.1","port":7401,"scheme":"http","service":"resourceManager"},{"bind":["0.0.0.0","::"],"host":"127.0.0.1","port":7402,"scheme":"http","service":"authority"},{"bind":["0.0.0.0","::"],"host":"127.0.0.1","port":7403,"scheme":"http","service":"graph"},{"bind":["0.0.0.0","::"],"host":"127.0.0.1","port":7404,"scheme":"http","service":"keyVault"}],"ready":true}
```

Each plain-HTTP endpoint names an address that clients on the same machine reach, and `bind` lists every address that the listener binds. A client on another machine uses an address of this machine in its place.

In this run, Microsoft Graph has the origin `https://localhost:18443`, so its listener binds `::1` too. Then curl, trusting the installation root in `root.pem` that `azure-double certificate export` wrote, reaches it over IPv6 and over IPv4. This build has no Microsoft Graph provider, so the listener answers `501`:

```console
$ ./target/debug/azure-double start --graph-origin https://localhost:18443 --output json
{"endpoints":{"authority":"http://127.0.0.1:7402/","graph":"https://localhost:18443/","keyVault":"http://127.0.0.1:7404/","portal":"http://127.0.0.1:7400/","resourceManager":"http://127.0.0.1:7401/"},"hosts":[{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7400,"scheme":"http","service":"portal"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7401,"scheme":"http","service":"resourceManager"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7402,"scheme":"http","service":"authority"},{"bind":["127.0.0.1","::1"],"host":"localhost","port":18443,"scheme":"https","service":"graph"},{"bind":["127.0.0.1"],"host":"127.0.0.1","port":7404,"scheme":"http","service":"keyVault"}],"ready":true}
```

```console
$ curl -sS -o /dev/null -w "%{http_code}\n" --cacert root.pem -6 https://localhost:18443/v1.0/me
501
$ curl -sS -o /dev/null -w "%{http_code}\n" --cacert root.pem -4 https://localhost:18443/v1.0/me
501
```

These problems are usage errors, which exit with status `2`:

- A `--bind` value that isn't an IPv4 or IPv6 address, such as a host name.
- An IPv4-mapped IPv6 address, such as `::ffff:127.0.0.1`. Give its IPv4 form, `127.0.0.1`, instead.
- The same address twice, or `0.0.0.0` or `::` together with another address of the same family, which it already covers.

```text
Invalid bind address "localhost". Run 'azure-double start --help' for usage.
--bind 0.0.0.0 covers --bind 127.0.0.2, since 0.0.0.0 is every IPv4 address on this machine. Give only one of them. Run 'azure-double start --help' for usage.
```

An address that this machine doesn't have can't be bound, so the command exits with status `1`:

```console
$ ./target/debug/azure-double start --bind 192.0.2.1
The Resource Manager listener can't listen on 192.0.2.1: Cannot assign requested address (os error 99). Choose an address this machine has with --bind.
$ echo "exit $?"
exit 1
```

### Reach Azure Double at public host names

Released clients have the public host names of Azure built in. The Microsoft Graph SDKs call `https://graph.microsoft.com`, the global service root ([Microsoft Graph national cloud deployments](https://learn.microsoft.com/en-us/graph/deployments)), MSAL signs in at `https://login.microsoftonline.com`, the global Microsoft Entra authority ([Microsoft Entra authentication & national clouds](https://learn.microsoft.com/en-us/entra/identity-platform/authentication-national-cloud)), and a client reaches a vault at the `vaultUri` that Resource Manager reports, such as `https://contoso.vault.azure.net/`, under the vault DNS suffix `.vault.azure.net` ([Azure Key Vault keys, secrets, and certificates overview](https://learn.microsoft.com/en-us/azure/key-vault/general/about-keys-secrets-certificates#dns-suffixes-for-object-identifiers)). For those clients to reach Azure Double without any change, two things must hold on the machine:

- Each name must resolve to the loopback address where its listener listens: `127.0.0.1`, unless [`--bind`](#choose-the-addresses-that-listeners-bind) names another.
- Azure Double must be able to listen on port 443, where the clients connect. On Linux, only a program with a permission can listen on a port below 1024.

The `azure-double hosts` commands set up both, with the privilege they need, and undo them:

| Command | What it does |
|---|---|
| `azure-double hosts show` | Shows the entries that the running Azure Double needs, and how the block in the hosts file would change: `+` before an entry it adds and `-` before one it removes. Changes nothing. |
| `azure-double hosts apply` | Shows the same change, asks, then makes it. With `--yes`, it makes the change without asking. On Linux, it also gives the program the permission to listen on ports below 1024 when the program file lacks it: before the first start, and while Azure Double runs when a listener for one of its names uses a port that Linux keeps for privileged programs. Needs the root user, or an administrator on Windows. The [installer](#point-azures-host-names-at-azure-double) offers to run it before the first start. |
| `azure-double hosts remove` | Takes the block out of the hosts file, and on Linux takes away the permission that `apply` gave. Needs the same privilege as `apply`, and doesn't call Azure Double. |

`show` and `apply` take `--portal <url>` when Azure Double runs at another portal address. Every command takes `--hosts-file <path>` to change another file, and `--output json` to print the change as one JSON object for scripts and agents. A script can't answer the question, so `apply --output json` needs `--yes`.

`apply` asks before it changes anything because it writes the names that the program answering at the portal address lists, and it runs with the privilege that changes the hosts file. On Windows, a program that isn't elevated can listen on the portal's port before Azure Double does. Check that each name it shows is one that you expect Azure Double to serve, then answer `y`. Any other answer leaves the file and the program as they are, and the command exits with status `1`. After it writes, it names `azure-double hosts remove`, which undoes the change.

When the system refuses the file, the command changes nothing in it and says what to do. Without the privilege, it names the command to run with it. With the privilege already, running the same command again would fail the same way, so it names what else can refuse the change: on Linux, the file's immutable attribute, which `chattr -i` clears, or a security module such as SELinux; on Windows, the file's read-only attribute, which `attrib -r` clears, or security software. When the command changed the program's port permission before the file failed, the message says so.

#### How clients find the address

The *hosts file* maps host names to addresses: `/etc/hosts` on Linux, and `C:\Windows\System32\drivers\etc\hosts` on Windows. The system reads it before it asks a DNS server, so an entry there wins for every program that asks the system for an address:

- On Azure Linux 4, the C library's resolver reads the `hosts:` line of `/etc/nsswitch.conf`, which `authselect` writes as `hosts: files myhostname resolve [!UNAVAIL=return] dns`, so `files`, the hosts file, comes first. Without that file, glibc 2.42 uses `files dns` ([`nss_database.c`](https://sourceware.org/git/?p=glibc.git;a=blob;f=nss/nss_database.c;hb=refs/heads/release/2.42/master#l97)). When systemd-resolved answers, it also reads `/etc/hosts` before it asks a DNS server, unless `ReadEtcHosts=no` ([resolved.conf(5)](https://www.freedesktop.org/software/systemd/man/latest/resolved.conf.html#ReadEtcHosts=)).
- On Windows, the DNS client's resolver cache "includes both entries preloaded from the local Hosts file" and the answers it got from DNS servers ([ipconfig](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/ipconfig)). `ipconfig /flushdns` empties the cache, so that Windows forgets addresses it looked up before the change.
- .NET asks the system: on Linux through `getaddrinfo` ([`pal_networking.c`, v10.0.0](https://github.com/dotnet/runtime/blob/v10.0.0/src/native/libs/System.Native/pal_networking.c#L350-L375)), and on Windows through `GetAddrInfoW` and `GetAddrInfoExW` ([`NameResolutionPal.Windows.cs`, v10.0.0](https://github.com/dotnet/runtime/blob/v10.0.0/src/libraries/System.Net.NameResolution/src/System/Net/NameResolutionPal.Windows.cs#L64)). Python's [`socket.getaddrinfo`](https://docs.python.org/3/library/socket.html#socket.getaddrinfo) wraps the system's `getaddrinfo`, and urllib3, the connection library under `requests`, which the Azure CLI and MSAL for Python use, connects through it ([`connection.py`, 2.5.0](https://github.com/urllib3/urllib3/blob/2.5.0/src/urllib3/util/connection.py#L27-L60)).

A client that sends its requests through a proxy, for example because `HTTPS_PROXY` is set, asks the proxy to open the connection, so the proxy resolves the name and the hosts file doesn't apply ([RFC 9110, section 9.3.6](https://www.rfc-editor.org/rfc/rfc9110#section-9.3.6)). Add the names to `NO_PROXY` for such a client.

#### What the block holds

The block is a run of lines between `# BEGIN azure-double hosts` and `# END azure-double hosts`. It holds one line for each name that the running Azure Double lists through `azure-double host name list`, the management operation `GET /api/management/host-names`. The list gives each name with its `address`; the `port` of the listener that answers at it; and that listener, `host`. The `address` is the first loopback address that the listener listens on, with `127.0.0.1` for `--bind 0.0.0.0` and `::1` for `--bind ::`. The list holds:

- The host of each listener's origin, unless it's `localhost` or an IP address, which need no entry.
- Each name a provider lists for its resources, such as one for each vault, because a hosts file can't hold a wildcard such as `*.vault.azure.net`.

Before the first start on Linux, the block holds the [built-in names](#set-up-on-azure-linux-4) instead, after any entries it had.

The command writes only loopback addresses and DNS host names, and checks that each port is from 1 to 65535, so a program that answers at the portal address can't point a Microsoft name elsewhere. It leaves every line outside the block as it is, and `remove` takes out only the block, so the file is byte for byte as it was before `apply`, apart from changes made to other lines since. When a line outside the block maps one of the names to another address, the command warns on standard error, because a resolver may use that line instead. It refuses a file that is UTF-16 or has a `BEGIN` line without an `END` line, and says what to fix. When `--bind` names only addresses other than loopback ones, such as `--bind 10.0.0.5`, the command refuses too, and asks for a loopback address as well, such as `--bind 127.0.0.1`.

When a vault is created or deleted, run `apply` again so the block follows. Azure Double doesn't change the hosts file itself, because its listeners answer any program on the machine, so it never runs with the privilege that the file needs. The privileged step stays a short command that a person runs, or that the installer runs once the person agrees, and that `show` prints first.

#### Set up on Azure Linux 4

On Linux, `apply` gives the program file the *capability* `cap_net_bind_service`, a single privilege that lets it listen on ports below 1024, with `setcap cap_net_bind_service=ep` ([capabilities(7)](https://man7.org/linux/man-pages/man7/capabilities.7.html), [setcap(8)](https://man7.org/linux/man-pages/man8/setcap.8.html)). It gives it to the Azure Double executable alone, rather than lowering the limit for every program and user. The command runs `getcap` and `setcap` from `/usr/sbin`, `/usr/bin`, `/sbin`, or `/bin`, which the `libcap` package installs on Azure Linux. Run it through `sudo` with the executable's full path, because `sudo` may not search `~/.local/bin`, where the installer puts it for an account other than root.

Before the first start, no Azure Double answers to list its names, so `apply` uses the host names that released clients have built in for Resource Manager, the sign-in authority, and Microsoft Graph: `management.azure.com`, `login.microsoftonline.com`, and `graph.microsoft.com`, as the Azure public cloud names them in `az cloud show --name AzureCloud`. It points each one at `127.0.0.1`, where `start` listens by default, keeps the entries the block has, such as a vault's from an earlier run, and gives the permission for port 443. This is the change that [the installer](#point-azures-host-names-at-azure-double) offers. Without the permission, `start` on port 443 names the command to run. In this run on Azure Linux 4, the account `dev` installed Azure Double with `--name-resolution no`, as in [Install the CLI](#install-the-cli), and `login.pem`, `graph.pem`, and `vault.pem` are the operator's certificates from [Share a port among HTTPS services](#share-a-port-among-https-services):

```console
$ azure-double start --authority-origin https://login.microsoftonline.com --graph-origin https://graph.microsoft.com --key-vault-origin 'https://*.vault.azure.net' --host-certificate login.microsoftonline.com=login.pem,login-key.pem --host-certificate graph.microsoft.com=graph.pem,graph-key.pem --host-certificate '*.vault.azure.net=vault.pem,vault-key.pem'
The listener that sign-in authority, Microsoft Graph, and Key Vault share can't listen on port 443: Permission denied (os error 13). On Linux, a program needs a permission to listen on a port below 1024. Give Azure Double that permission once with: sudo '/home/dev/.local/bin/azure-double' hosts apply Or choose another port with --authority-origin, --graph-origin, and --key-vault-origin.
$ sudo "$(command -v azure-double)" hosts apply
No Azure Double answered at http://127.0.0.1:7400/, so the command uses the host names that released clients have built in for Azure Resource Manager, the sign-in authority, and Microsoft Graph, and keeps the entries the block has. After Azure Double creates or deletes a vault, run 'azure-double hosts apply' again while it runs.
Hosts file: /etc/hosts
+ 127.0.0.1 management.azure.com
+ 127.0.0.1 login.microsoftonline.com
+ 127.0.0.1 graph.microsoft.com
Program: /home/dev/.local/bin/azure-double
+ cap_net_bind_service=ep (may listen on ports below 1024, such as 443)
Make this change? [y/N] y
Gave /home/dev/.local/bin/azure-double the permission to listen on ports below 1024. Wrote the Azure Double block in /etc/hosts. Restart programs that were already running, because they may keep connections they opened before. To undo it, run 'azure-double hosts remove' with the same privilege.
```

The operator's root must be in the system trust store, so that clients accept the operator's certificates. That is the operator's own step, because Azure Double never issues a certificate for a Microsoft name:

```console
$ sudo cp run-root.pem /etc/pki/ca-trust/source/anchors/ && sudo update-ca-trust
```

Then start Azure Double with the same command, which now listens on port 443. From another shell, `apply` reads the names from Azure Double, which lists only the names that its listeners answer at, shows the change, and asks. This start gives Resource Manager no origin at `management.azure.com`, so `apply` takes that name out, and the real Resource Manager is reachable again. Running it again changes nothing:

```console
$ sudo "$(command -v azure-double)" hosts apply
Hosts file: /etc/hosts
  127.0.0.1 login.microsoftonline.com
  127.0.0.1 graph.microsoft.com
- 127.0.0.1 management.azure.com
Program: /home/dev/.local/bin/azure-double
  cap_net_bind_service=ep (may listen on ports below 1024, such as 443)
Make this change? [y/N] y
Wrote the Azure Double block in /etc/hosts. Restart programs that were already running, because they may keep connections they opened before. To undo it, run 'azure-double hosts remove' with the same privilege.
$ sudo "$(command -v azure-double)" hosts apply
Hosts file: /etc/hosts
  127.0.0.1 login.microsoftonline.com
  127.0.0.1 graph.microsoft.com
Program: /home/dev/.local/bin/azure-double
  cap_net_bind_service=ep (may listen on ports below 1024, such as 443)
The hosts file has these entries already. Nothing to change.
$ tail -n 5 /etc/hosts
# BEGIN azure-double hosts
# Written by azure-double hosts apply. Run azure-double hosts remove to take it out.
127.0.0.1 login.microsoftonline.com
127.0.0.1 graph.microsoft.com
# END azure-double hosts
```

curl now reaches each name with no `--resolve` and no `--cacert`. This build has no routes for these services, so each one answers `501`, and `azure-double request list` shows that the requests reached Azure Double:

```console
$ curl -sS -o /dev/null -w '%{http_code}\n' 'https://login.microsoftonline.com/common/discovery/instance?api-version=1.1'
501
$ curl -sS -o /dev/null -w '%{http_code}\n' https://graph.microsoft.com/v1.0/me
501
```

To undo the setup, stop Azure Double, then run `remove`. It takes away the permission only when the program holds exactly the capability that `apply` gives, and warns and leaves any other capabilities as they are:

```console
$ sudo "$(command -v azure-double)" hosts remove
Hosts file: /etc/hosts
- 127.0.0.1 login.microsoftonline.com
- 127.0.0.1 graph.microsoft.com
Program: /home/dev/.local/bin/azure-double
- cap_net_bind_service=ep (may listen on ports below 1024, such as 443)
Took away the permission to listen on ports below 1024 from /home/dev/.local/bin/azure-double. Removed the Azure Double block from /etc/hosts. Restart programs that were already running, because they may keep connections they opened before.
```

Some things clear or block the permission:

- The capability belongs to the program file. The installer writes a new file and moves it into place, so the new file has no capability. Run `apply` again after an upgrade, or answer `y` when the installer asks. It gives the new file the permission even while Azure Double runs, when one of its names is on a port that Linux keeps for privileged programs, so the next start can listen on port 443 again. Linux keeps each port below the number in `/proc/sys/net/ipv4/ip_unprivileged_port_start`, which is 1024 unless the system lowers it, as Docker does in each container it starts ([moby/moby#41030](https://github.com/moby/moby/pull/41030), [ip-sysctl](https://docs.kernel.org/networking/ip-sysctl.html)). Where the number is at or below the port, every program may listen there, and `apply` leaves the program as it is. While Azure Double runs, when `apply` can't give the permission, as when it runs without the root user on a hosts file the user owns, it still writes the hosts file, says that the hosts file changed, names the command that gives the permission, and exits with status `1`. The running instance already uses the names; only its next start needs the permission. Before the first start, a start on port 443 needs the permission, so when `apply` can't give it, as when the root user lacks the capability that changes file capabilities in a container that drops it, it changes neither the program nor the hosts file, prints the error, and exits with status `1`.
- Linux ignores file capabilities on a file system mounted with `nosuid` ([mount(2)](https://man7.org/linux/man-pages/man2/mount.2.html)) and in a process that may not gain privileges, such as one in a container started with `no-new-privileges` ([`PR_SET_NO_NEW_PRIVS`](https://man7.org/linux/man-pages/man2/PR_SET_NO_NEW_PRIVS.2const.html)). When the program holds the permission and Linux still refuses the port, `start` says so and suggests another file system or another port.
- A program that runs with a file capability runs in the dynamic linker's *secure-execution mode*, which ignores `LD_LIBRARY_PATH` and `LD_PRELOAD` ([ld.so(8)](https://man7.org/linux/man-pages/man8/ld.so.8.html)).

#### Set up on Windows

Windows lets a program that isn't elevated listen on port 443 of `127.0.0.1`, so `azure-double start` needs no extra rights there, and `hosts` changes only the hosts file. A program that holds port 443 already, such as IIS, keeps Azure Double from listening there. Writing the hosts file needs an administrator. Without one, `apply` shows the change, changes nothing, and names the command to run in PowerShell opened with **Run as administrator**. When the file has the read-only attribute, which refuses a change even from an administrator, the command it names starts with `attrib -r` and the file's path, which clears the attribute. In this run, the example build, whose example provider lists a host name for each item, stands in for a provider with a name for each resource:

```console
PS> azure-double-example host name list --portal http://127.0.0.1:65353/
NAME                  ADDRESS    PORT   HOST
contoso.example.test  127.0.0.1  65357  keyVault
PS> azure-double-example hosts apply --portal http://127.0.0.1:65353/
Hosts file: C:\Windows\System32\drivers\etc\hosts
+ 127.0.0.1 contoso.example.test
Make this change? [y/N] y
AccessDenied: Azure Double can't write the hosts file C:\Windows\System32\drivers\etc\hosts (Access is denied. (os error 5)), so nothing changed. Changing it needs an administrator. Open PowerShell with Run as administrator and run: & '<worktree>\target\debug\azure-double-example.exe' hosts apply --portal http://127.0.0.1:65353/
```

After `apply` or `remove`, run `ipconfig /flushdns`, as the command reminds you. Microsoft Defender Antivirus "blocks any attempt to modify the hosts file to insert entries for specific, protected domains", and when it remediates the detection `SettingsModifier:Win32/HostsFileHijack`, it "will reset the hosts file to default, removing any existing entries" ([Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/threats/malware-encyclopedia-description?Name=SettingsModifier:Win32/HostsFileHijack)). Entries for Microsoft names may be among those it blocks. When the file reads back differently right after the write, the command says so and changes nothing more.

#### Output for scripts and agents

With `--output json`, each command prints one JSON object on standard output, and an error as `{"error":{"code":...,"message":...}}` on standard error. The object has these fields:

| Field | Value |
|---|---|
| `file` | The hosts file |
| `answered` | For `show` and `apply`: whether an Azure Double answered at the portal address |
| `entries` | The entries the block holds after the command, each with `address` and `name` |
| `added`, `removed` | The entries the command adds and removes |
| `conflicts` | Lines outside the block that map one of the names to another address, each with `line`, `address`, and `name` |
| `port_permission` | On Linux, `program` and its file capabilities `before` and `after` the command; otherwise `null` |
| `written` | Whether the command changed the file or the permission |

Every command exits with status `0` when it made, or found, the change it shows, `1` when it can't read the names or can't make the change, and `2` for a usage error. On Linux, when no Azure Double answers at the portal address, as before the first start, `show` and `apply` use the [built-in names](#set-up-on-azure-linux-4) and print the same object with `answered` set to `false`. They exit with status `1` when they can't read the program's port permission then, because a start on port 443 needs it. `entries` then holds the names the block had, such as a vault's from an earlier run, and the built-in names, so a script that needs the names of the vaults that exist now runs `apply` while Azure Double runs and checks that `answered` is `true`. When `apply` or `remove` can't change the port permission, it prints the object with the permission's `after` equal to its `before`, then the error, and exits with status `1`. While Azure Double runs, `apply` still makes the change to the hosts file, when there is one, and `written` is then `true`. Before the first start, it changes nothing, and `written` is `false`.

### Register with the Azure CLI

`az cloud register` records the endpoints of a cloud in the Azure CLI's configuration, and `az cloud set` selects the cloud that later commands use. `az cloud set --name AzureCloud` switches back to public Azure. The command that `azure-double start` prints gives a value only for each endpoint that the Azure CLI uses with a service Azure Double emulates. The following table lists those options and what the Azure CLI uses each one for, as [Azure CLI 2.94.1](https://github.com/Azure/azure-cli/tree/4e50574c20036bc712cf918e63d211c2a35eb32a) defines them in [`cloud/__init__.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/__init__.py#L46-L61) and [`core/cloud.py`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py).

| Option | Value | What the Azure CLI uses it for |
|---|---|---|
| `--endpoint-resource-manager` | The Resource Manager listener | Every request to Azure Resource Manager |
| `--endpoint-active-directory` | The sign-in authority listener, without a trailing slash, as the Azure CLI writes the public cloud's authority | `az login` and every token request |
| `--endpoint-active-directory-resource-id` | `https://management.core.windows.net/`, the public cloud's value, which Resource Manager accepts as a token audience | The audience of the tokens that the Azure CLI [requests](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L141) for Resource Manager |
| `--endpoint-microsoft-graph-resource-id` | The Microsoft Graph listener | Both the address and the token audience of the requests that [`az ad` and `az role`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/role/_msgrpah/_graph_client.py#L36-L44) send to Microsoft Graph |
| `--suffix-keyvault-dns` | `.vault.localhost:` followed by the Key Vault listener's port. With a wildcard Key Vault origin, such as `https://*.vault.azure.net`, the origin's host without the `*`, followed by `:` and the port unless the port is 443 | The host name of each vault that the `az keyvault` commands reach |

`az cloud register` [requires](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L96-L105) only the first three options. When a cloud leaves its `management` endpoint unset, the Azure CLI [fills it in](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L685-L688) from the Resource Manager endpoint. `--skip-endpoint-discovery` keeps the Azure CLI from asking Resource Manager for the other endpoints. The command leaves every other endpoint and suffix unset, because the Azure CLI reads them only for services that Azure Double doesn't emulate, such as Azure Storage, Azure Data Lake, and the retired Azure AD Graph. Most commands that read an unset endpoint or suffix stop there with the Azure CLI's own [error](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L140-L147) that it "is not set but is used". Two kinds of command reach an address anyway, and neither reaches a service that Azure Double emulates:

- A Managed HSM data-plane command, such as `az keyvault key list --hsm-name contoso`, builds an address from `--hsm-name` and the Managed HSM suffix (through [`hsm_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L85-L86) or [`data_plane_hsm_name_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L93-L97)), and [leaves the suffix out](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L540-L548) when the cloud doesn't set one. With this cloud selected, it reaches `https://contoso`, wherever the system's resolver sends that name. The [commands that create, show, and delete](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L151-L153) a Managed HSM take `--hsm-name` as a [plain name](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_params.py#L88-L91) and send it to Resource Manager. `az cloud register` has no option for the Managed HSM suffix, but `az cloud update` can add it to the registered cloud from a configuration file. A suffix under `.invalid`, which [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.4) reserves so that it never resolves, makes the data-plane commands fail without leaving the machine:

  ```text
  az cloud update --name AzureDouble --skip-endpoint-discovery --cloud-config "@mhsm.json"
  ```

  Here `mhsm.json` contains `{"suffixes": {"mhsmDns": ".managedhsm.invalid"}}`.
- When the cloud names no extension mirror, the Azure CLI reads extension information from its public defaults, as it does with public Azure. A command that installs or updates an extension, such as `az extension add` or the first run of `az interactive`, reads the [extension index](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/_index.py#L11-L36). A command that the Azure CLI doesn't recognize, such as a misspelled one, reads the [extension command list](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/extension/dynamic_install.py#L17-L33) to find an extension that provides it, downloading the list again when its cached copy is missing or more than ten days old.

The Azure CLI reaches a vault at `https://`, followed by the vault's name and the Key Vault suffix, as its [`_get_base_url_type`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/keyvault/_validators.py#L536-L551) function builds it. In public Azure the suffix is [`.vault.azure.net`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L388), and with the suffix above the vault `contoso` is `https://contoso.vault.localhost:7404`. Every vault shares the Key Vault listener, which tells them apart by the request's `Host` header. Before an `az keyvault` command reaches a vault, two more things must hold:

- The listener must accept HTTPS, which the Azure CLI uses for every vault. Start the Key Vault listener with an HTTPS origin, such as `--key-vault-origin https://localhost:7404`, as [Serve a listener over HTTPS](#serve-a-listener-over-https) describes. Its certificate covers every name one label below `vault.localhost`, such as `contoso.vault.localhost`. To reach each vault at its public host name instead, use `--key-vault-origin 'https://*.vault.azure.net'` with a `--host-certificate` for `*.vault.azure.net`; the printed suffix is then `.vault.azure.net`.
- The vault's host name must resolve to `127.0.0.1`. [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) reserves every name under `localhost` for the loopback address, but not every resolver applies that. On Windows, the Python that the Azure CLI 2.94.1 installer bundles fails to resolve `contoso.vault.localhost`. On Azure Linux 3, the Azure CLI 2.94.1 package runs the system's Python, which asks only the hosts file and then DNS, as `hosts: files dns` in `/etc/nsswitch.conf` sets, so the name resolves only if the DNS server answers for it. Azure Double doesn't answer name lookups, so where the resolver doesn't resolve a vault's name, an `az keyvault` command fails before it reaches the listener. `azure-double hosts apply` writes an entry for each vault name that the Key Vault provider lists, as [Reach Azure Double at public host names](#reach-azure-double-at-public-host-names) describes.

`az login` needs HTTPS as well. The Azure CLI [passes](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/auth/identity.py#L80-L110) the `--endpoint-active-directory` value, followed by a tenant, to MSAL for Python as its authority. MSAL for Python 1.39.0, the version that Azure CLI 2.94.1 installs, [raises an error](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L260-L281) for an authority whose scheme isn't `https`, so `az login` reaches the sign-in authority listener only when the listener has an HTTPS origin, such as `--authority-origin https://localhost:7402`. The Azure CLI must also trust the listener's certificate, and `azure-double certificate env` doesn't set the variable that the Azure CLI reads, as the [certificates design](design/certificates.md#certificate-commands) explains.

A managed identity isn't part of a cloud's configuration, so the printed command doesn't register one. `az login --identity` gets its token through the managed identity client of MSAL for Python. In [version 1.39.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L427-L472), that client first looks for the settings of Service Fabric (`IDENTITY_ENDPOINT`, `IDENTITY_HEADER`, and `IDENTITY_SERVER_THUMBPRINT`), App Service (`IDENTITY_ENDPOINT` and `IDENTITY_HEADER`), Azure Machine Learning (`MSI_ENDPOINT` and `MSI_SECRET`), and [Azure Arc](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L385-L395) (`IDENTITY_ENDPOINT` and `IMDS_ENDPOINT`, or an installed Arc agent), and asks the endpoint the first one it finds names. Only when none is present does it [ask the Azure Instance Metadata Service](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/managed_identity.py#L482-L493) at `http://169.254.169.254`, or the origin that the `AZURE_POD_IDENTITY_AUTHORITY_HOST` environment variable names.

## Start the portal

`azure-double portal start` runs only the portal listener, with no other Azure Double service. It binds only to `127.0.0.1`, chooses a free port by default, and prints its URL when the listener is ready. Open that URL in a browser. Press Ctrl+C, or send SIGINT or SIGTERM on Unix, to stop the server; the command then exits with status `0`.

The command serves the portal pages and scripts embedded in the executable. It reads no portal files at run time, contacts no CDN, and makes no outbound calls. Browser navigation stays on the loopback origin.

| Command | Behavior |
|---|---|
| `azure-double portal start` | Choose a free port and print a human-readable readiness line. |
| `azure-double portal start --port <port>` | Bind the selected local port. Use `0` to let the operating system choose one. |
| `azure-double portal start --output json` | Print one JSON readiness object containing `url` and `ready: true`. |

Direct requests to `/` and `/about` open the Overview and About pages. The live status view reads `GET /api/status`. That JSON response reports the running portal address, Azure Double package version, and available CLI capabilities. It contains no configuration values or credentials.

Requests under `/api/management` go to the management API, which [Manage Azure Double](management.md) describes. For pages and built assets, `GET` serves the content and `HEAD` returns the same status and headers without the body. Unknown paths return `404`; other methods return `405` with `Allow: GET, HEAD`. If a selected port is already in use, the command prints an actionable error to standard error and exits with status `1`. The [Portal guide](portal.md) describes the pages and status view.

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

## Manage a running Azure Double

The management commands, such as `azure-double tenant import`, `azure-double fault set`, and `azure-double time set`, read or change the data of a running Azure Double through its management API. Each one sends one HTTP request to the portal listener, at `http://127.0.0.1:7400/` unless `--portal <url>` names another loopback address, and prints the answer as text, or as the API's JSON with `--output json`. The portal sends the same requests. `azure-double management reference` prints every management command with its request and options. [Manage Azure Double](management.md) describes how to use them and how a provider declares them.

### Control the service time

`azure-double time show`, `set`, `stop`, `run`, and `synchronize` read and change the running instance's one service clock, which every provider and the fault rules read. The clock follows the host's clock until a command changes it, and `azure-double time synchronize` makes it follow the host again. A test uses them to move the service time past a token's or code's lifetime instead of waiting for it, as [Reproduce token expiry without waiting](management.md#reproduce-token-expiry-without-waiting) shows:

```console
$ azure-double time set --instant 2030-01-02T03:04:05Z
instant  2030-01-02T03:04:05.000Z
mode     overriddenStopped
etag     "3"
```

That output follows `azure-double time stop`, which kept the clock stopped at the instant `set` gives it. [Service time](management.md#service-time) describes each command, its route, and the clock's modes.

## Manage the installation root

A client that requires HTTPS accepts a server's certificate only when a certificate authority that the client trusts issued it. Azure Double creates a certificate authority for each installation, the *installation root*, to issue HTTPS server certificates. The root can issue them only for `localhost`, the `127.0.0.0/8` addresses, and `::1`: its name constraints make a client reject a certificate from the root for any other name. The `azure-double certificate` commands create the root, print it, and add it to or remove it from the system *trust store*, the set of certificate authorities that the programs on a machine trust. The [certificates design](design/certificates.md) explains how the root is stored and what it doesn't protect against.

| Command | What it does | Changes a trust store |
|---|---|---|
| `env` | Prints shell settings that make programs started from that shell trust the root | No |
| `export` | Prints the root certificate in PEM form, the text form that starts with `-----BEGIN CERTIFICATE-----` | No |
| `trust` | Adds the root to the system trust store | Yes |
| `untrust` | Removes every Azure Double root from the system trust store | Yes |
| `rotate` | Replaces the root with a new one, and trusts the new root in place of the old one | Yes |

The first command that needs the root creates it in the state directory: `$XDG_STATE_HOME/azure-double` when `XDG_STATE_HOME` is an absolute path, and otherwise `$HOME/.local/state/azure-double` on Linux and macOS, or `%LOCALAPPDATA%\azure-double` on Windows. The [XDG Base Directory Specification](https://specifications.freedesktop.org/basedir/latest/) says to ignore a relative `XDG_STATE_HOME`. When neither variable is an absolute path, the command says so on standard error and exits with status `1`.

Only the user who created the root can read its key or its certificate:

- On Linux and macOS, the directory has mode `0700` and its files have mode `0600`.
- On Windows, the directory and its files have an access list that inherits nothing from the folders above and grants access only to that user, `SYSTEM`, and the Administrators group. Windows lets `SYSTEM` and administrators past any access list, much as Unix lets the root user past any mode.

Before it reads or writes the root, Azure Double checks that the directory and the file belong to that user and that no one else can read the file or change the directory. It refuses a symbolic link or, on Windows, a junction rather than follow it. When a check fails, the command names the file or directory and what is wrong with it, and exits with status `1`. Azure Double doesn't check the folders above the state directory, so keep it under folders only you and administrators can change, as the default locations are. On Windows, the message ends with a PowerShell `icacls` command that removes everyone else's access. This happens when the state directory already exists and inherits access from a folder above it, as a folder created directly under `C:\` does. Azure Double keeps a root only on Unix and Windows systems. On other systems, each command that needs the root explains this and exits with status `1`.

### Trust the root in one shell

`env` changes no trust store. Use it when only some programs, such as a test run, should trust the root. It prints `export` lines for two variables: `SSL_CERT_DIR`, a list of certificate directories that OpenSSL, curl, and .NET on Linux read, and `NODE_EXTRA_CA_CERTS`, a file of extra certificates that Node.js trusts. In this run, `HOME` is `/home/dev`:

```console
$ ./target/debug/azure-double certificate env
export SSL_CERT_DIR='/home/dev/.local/state/azure-double/certificates'
export NODE_EXTRA_CA_CERTS='/home/dev/.local/state/azure-double/installation-root-certificate.pem'
$ echo "exit $?"
exit 0
```

On Windows, `env` prints PowerShell lines, and `SSL_CERT_DIR` separates directories with `;`. In this run, `LOCALAPPDATA` is `C:\ad-docs\Local`:

```console
PS> .\target\debug\azure-double.exe certificate env
$env:SSL_CERT_DIR = 'C:\ad-docs\Local\azure-double\certificates'
$env:NODE_EXTRA_CA_CERTS = 'C:\ad-docs\Local\azure-double\installation-root-certificate.pem'
```

To apply the settings to the current shell, run `eval "$(./target/debug/azure-double certificate env)"`, or `.\target\debug\azure-double.exe certificate env | Invoke-Expression` in PowerShell. Programs that the shell starts afterward trust the root, and the settings end with the shell. When `SSL_CERT_DIR` already names directories, the printed line keeps them after the Azure Double directory:

```console
$ SSL_CERT_DIR=/etc/ssl/certs ./target/debug/azure-double certificate env
export SSL_CERT_DIR='/home/dev/.local/state/azure-double/certificates:/etc/ssl/certs'
export NODE_EXTRA_CA_CERTS='/home/dev/.local/state/azure-double/installation-root-certificate.pem'
```

Node.js reads only one `NODE_EXTRA_CA_CERTS` file. When the variable already names another file, `env` prints no line for it, and says on standard error that Node.js programs trust the root only if that file also holds the root certificate.

`export` prints the root certificate for a program that takes a certificate file, such as `curl --cacert`:

```console
$ ./target/debug/azure-double certificate export > azure-double-root.pem
$ echo "exit $?"
exit 0
$ openssl x509 -in azure-double-root.pem -noout -subject
subject=O=Azure Double, CN=Azure Double Local Root D731635B
```

### Trust the root on the system

`trust`, `untrust`, and `rotate` change the trust store of a Linux system: the directories and bundle files that Debian's `update-ca-certificates` or the `update-ca-trust` of Fedora and Azure Linux maintain. On a Linux system with neither tool, they name the tools they support and exit with status `1`. They run only as the root user. `trust` and `rotate` refuse to run through `sudo`, because `sudo` can change `HOME` and so trust a different installation root from the one the user's programs use. Use them where the root user runs Azure Double, as in a container. On other systems, they say that they change a trust store only on Linux, suggest `env`, and exit with status `1`.

Before it changes anything, each command prints three lines: `Change` says what it changes, `Affects` says which programs notice, and `Undo` gives the command that reverses it. In these runs, the commands run as root, whose `HOME` is `/root`, in an Azure Linux container:

```console
# azure-double certificate trust
Change: Add the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B to the trust store of this container as /etc/pki/ca-trust/source/anchors/azure-double-root-2753ad9730814340afcb9c623c4e88d18f5c7dec9c1e7c86aa1cd514b7f36b7b.crt, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store accept the certificates the installation root issues for localhost, 127.0.0.0/8, and ::1.
Undo: azure-double certificate untrust
Trusted the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B.
# echo "exit $?"
exit 0
# azure-double certificate trust
Nothing changed: the system trust store already holds the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B.
```

`rotate` deletes the old root's key, so it can't be undone. A program that kept a copy of the old root certificate, such as a file that `export` wrote, keeps trusting the old root until that copy is removed. `env` settings name the same paths after a rotation, so they pick up the new root.

```console
# azure-double certificate rotate
Change: Replace the installation root 27:53:AD:97:30:81:43:40:AF:CB:9C:62:3C:4E:88:D1:8F:5C:7D:EC:9C:1E:7C:86:AA:1C:D5:14:B7:F3:6B:7B in /root/.local/state/azure-double with a new one and delete the old key, remove /etc/pki/ca-trust/source/anchors/azure-double-root-2753ad9730814340afcb9c623c4e88d18f5c7dec9c1e7c86aa1cd514b7f36b7b.crt from the trust store, add the new root to the trust store of this container as /etc/pki/ca-trust/source/anchors/azure-double-root-<fingerprint>.crt, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store accept certificates from the new root only.
Undo: none, because the old root's key is deleted. To stop trusting the new root, run azure-double certificate untrust
Rotated the installation root. The system trust store holds only the new root, BC:C8:FF:E9:E6:30:C0:26:F9:39:E9:E6:D2:DE:ED:88:39:BA:EB:A3:F1:CE:20:34:7E:42:84:18:09:5A:49:A8.
# azure-double certificate untrust
Change: Remove /etc/pki/ca-trust/source/anchors/azure-double-root-bcc8ffe9e630c026f939e9e6d2deed8839baeba3f1ce20347e428418095a49a8.crt from the trust store of this container, then rebuild the system certificate bundle with /usr/bin/update-ca-trust extract.
Affects: Programs in this container that use the system trust store stop accepting the certificates that installation root issues.
Undo: azure-double certificate trust
Removed 1 Azure Double installation root from the system trust store.
# azure-double certificate untrust
Nothing changed: the system trust store holds no Azure Double installation root.
```

`untrust` doesn't read the state directory, so it also removes a root that another user or an earlier installation added. A command that finds nothing to change says so and exits with status `0`. A command that can't finish its change, for example because the rebuild command fails, names the problem on standard error and exits with status `1`. Before a command changes the trust store, it writes `.azure-double-refresh-pending` in the directory of added certificates, and it removes that file only once the rebuild command succeeds. While the file is there, `trust` and `untrust` run the rebuild even when the certificates are already as they ask, so running the failed command again finishes its change instead of reporting that nothing changed.

## Banner
When standard error is an interactive terminal, `azure-double` and `azure-double --help` write a small banner to standard error before the help. The banner shows the Azure Double mark, a blue cube tilted on its corner with a half-filled white circle, beside the name and a one-line description. It takes eight lines of art followed by one blank line before the help. The art is 16 columns wide, and the widest line, the one with the description, is 59 columns. The banner is written in one piece and never waits for input. Other invocations, including `--version` and usage errors, never show it, and standard output never contains the banner, color, or escape sequences.

The banner draws the cube in the 256-color palette's blue: index 32, which the standard xterm palette defines as `#0087D7`. The circle uses index 231, which that palette defines as `#FFFFFF`. The contrast ratios here assume the standard xterm palette, because a terminal theme can redefine both colors. The blue has a contrast ratio of 5.45:1 against a black terminal background, 4.32:1 against `#1E1E1E`, and 3.86:1 against white, above the 3:1 that [WCAG 2.1](https://www.w3.org/TR/WCAG21/#non-text-contrast) asks of graphics. The white circle always sits on the blue, at 3.86:1. The name and description use the terminal's own text color.

The banner and color follow where standard error goes, and the following table shows each case.

| Standard error | `NO_COLOR` | Result |
|---|---|---|
| Interactive terminal | Unset or empty | Banner in color |
| Interactive terminal | Any other value | Banner without color: the cube in the terminal's text color with the circle as a cutout, and no ANSI escape sequences |
| File, pipe, or closed | Any | Nothing on standard error |

To keep color off, set `NO_COLOR` to any non-empty value, as the [NO_COLOR convention](https://no-color.org/) describes. For example, `NO_COLOR=1 azure-double --help` shows the banner without color. The CLI doesn't read `TERM`, so it still writes 256-color escape sequences when `TERM` is `dumb` or names a 16-color terminal. On a terminal that can't show those colors, set `NO_COLOR`. To hide the banner entirely, redirect standard error, as in `azure-double --help 2>/dev/null`. The help on standard output stays the same in every case.

This screenshot shows the banner in color, because the color carries meaning there. The console block after it shows the same run without color.

![Terminal running azure-double --help with the color banner above the help, callouts 1 to 4. No user data shown.](images/cli-banner.png)

1. The help command, run on an interactive terminal.
2. The banner on standard error: the mark in 256-color blue with a white circle, beside the name and description.
3. The help on standard output, the same as without a terminal.
4. The exit status.

To see the banner without color, set `NO_COLOR`. In this run, `script` gives the CLI a terminal, and `sed` trims the spaces that pad each line of the art:

```console
$ NO_COLOR=1 script -qec './target/debug/azure-double --help' /dev/null | sed 's/ *\r*$//'
        ▄▄█▄
   ▄▄▄▀▀▀▀██▄
▄███▀  ██▄▄▀█
 ██    ▀███▄ █    Azure Double
  █     ▀██▀ ██   Local test doubles for Azure applications
   █▄    ▀▀▄███▀
   ▀██▄▄▄▄▀▀▀
    ▀█▀▀

Azure Double is a test double. It never stands in for Azure in production.

Usage: azure-double [--help | --version]

Commands:
  start  Run Azure Double on this machine.
  Run 'azure-double start --help' for its options.

Command groups:
  certificate  Manage the installation root for HTTPS certificates.
  directory    Check a tenant document.
  hosts        Point public host names at this machine's listeners in the hosts file.
  management   Print the reference for the management commands and API.
  portal       Run the Azure Double portal on this machine.
  Group syntax: azure-double <group> [<subgroup>] <command> [arguments]

Management commands:
  tenant import           Create a tenant from a JSON file of Microsoft Graph resources, or replace one at the version you read.
  tenant list             List the tenants, with how many resources of each kind they have.
  tenant show             Show a whole tenant as a tenant document.
  tenant delete           Delete a tenant and everything in it, at the version you read.
  tenant resource list    List the resources of one kind in a tenant.
  tenant resource show    Show one resource in a tenant.
  tenant resource set     Create a resource in a tenant, or replace one at the version you read.
  tenant resource delete  Delete a resource that nothing else refers to, at the version you read.
  fault list              List the fault rules.
  fault show              Show one fault rule and how many more requests it answers.
  fault set               Answer the next requests on a path with an error, or change such a rule at the version you read.
  fault delete            Delete a fault rule at the version you read.
  request list            List the requests the listeners answered, oldest first, with what answered each.
  host name list          List the host names that clients on this machine resolve to Azure Double's listeners with azure-double hosts apply.
  These read or change a running Azure Double.
  Run 'azure-double <command> --help' for a command's options.

Options:
  --help     Show this help.
  --version  Print the package name and version.
$ echo "exit $?"
exit 0
```

With standard error redirected, the help starts on its first line:

```console
$ ./target/debug/azure-double --help 2>/dev/null | head -n 1
Azure Double is a test double. It never stands in for Azure in production.
$ echo "exit $?"
exit 0
```

To keep a screen reader from reading the art, run `azure-double --help 2>/dev/null`. The help is on standard output, so the screen reader reads only the help.

## Print the version

The version line has two fields separated by one space, so a script can split it.

```console
$ ./target/debug/azure-double --version
azure-double 0.1.0
$ echo "exit $?"
exit 0
```

## Usage errors

The error names the unexpected argument in double quotes. Quotes, backslashes, and control characters in the argument are escaped, as in `"a\"b"`.

```console
$ ./target/debug/azure-double --verbose
Unknown command or option "--verbose". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double --version now
Unexpected argument "now". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

The message goes to standard error only. Hiding standard error leaves no output, and hiding standard output leaves the message:

```console
$ ./target/debug/azure-double serve 2>/dev/null
$ echo "exit $?"
exit 2
$ ./target/debug/azure-double serve >/dev/null
Unknown command or option "serve". Run 'azure-double --help' for usage.
$ echo "exit $?"
exit 2
```

## Exit status

The CLI picks its exit status like this:

```mermaid
flowchart TD
    start["azure-double [arguments]"] --> first{"First argument"}
    first -- "none or --help" --> extra{"Another argument?"}
    first -- "--version" --> extra
    first -- "start" --> startcmd["Start command<br/>see Start Azure Double"]
    first -- "directory" --> dircmd["Directory command<br/>see Check a tenant document"]
    first -- "certificate" --> certcmd["Certificate command<br/>see Manage the installation root"]
    first -- "a management command" --> mgmtcmd["Management command<br/>see Manage a running Azure Double"]
    first -- "anything else" --> usage["Error on standard error<br/>exit 2"]
    extra -- "yes" --> usage
    extra -- "no" --> write{"Output written?"}
    write -- "yes" --> ok["exit 0"]
    write -- "no" --> fail["exit 1"]
```

| Status | Meaning |
|---|---|
| `0` | Help or version was written to standard output, `directory check` found the tenant document valid, a `certificate` command finished or found nothing to change, `start` or `portal start` stopped after Ctrl+C, or a management command succeeded. |
| `1` | `directory check` found the file unreadable or the tenant document invalid, a `certificate` command couldn't use the state directory or change the trust store, `start` couldn't set up HTTPS, `start` or `portal start` couldn't bind a listener, or Azure Double refused a management request or didn't answer it, and the CLI reported it on standard error; or the CLI couldn't write its output and printed no message. |
| `2` | Usage error. Standard error names the problem and where to find the syntax. |

Status `1` appears when standard output can't accept the text, as with a full device:

```console
$ ./target/debug/azure-double --version >/dev/full
$ echo "exit $?"
exit 1
```

## Test the CLI

The [CLI tests](../crates/azure-double/tests/cli.rs) run the executable the way a person or script does. They check the help text, the version line, usage errors and their exit status, and that no invocation waits for input. The [directory tests](../crates/azure-double/tests/directory.rs) run `directory check` on the tenant document corpus. The [start tests](../crates/azure-double/tests/start.rs) run `azure-double start` and send HTTP requests to each listener. The [HTTPS tests](../crates/azure-double-provider-example/tests/https.rs) run it with HTTPS origins and connect with TLS clients that trust only the exported installation root or an operator's own root. The [certificate tests](../crates/azure-double/tests/certificate.rs) run `env` and `export` with a temporary state directory on Unix and Windows systems. The tests that connect a released client or change a trust store build only with a Cargo feature, and [CONTRIBUTING](../CONTRIBUTING.md#build-and-check-the-rust-workspace) describes how to run them. The `terminal` tests run the CLI on a pseudo-terminal and check when the banner and its color appear. The [management tests](../crates/azure-double/tests/management.rs), [fault tests](../crates/azure-double/tests/fault.rs), and [request log tests](../crates/azure-double/tests/request.rs) start Azure Double, send management commands and API requests to it, and check the answers, the errors, and the versions.

```console
$ cargo test --locked -p azure-double --test cli
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.78s
     Running tests/cli.rs (target/debug/build/azure-double/217821edf39361c9/out/cli-217821edf39361c9)

running 17 tests
test help_lists_the_start_command ... ok
test start_help_lists_each_listener_option_and_its_default ... ok
test portal_help_lists_start_options ... ok
test version_output_is_machine_readable ... ok
test help_lists_groups_and_notice ... ok
test unknown_command_is_actionable ... ok
test portal_rejects_invalid_arguments_with_group_help ... ok
test terminal::empty_no_color_keeps_color ... ok
test terminal::version_on_terminal_has_no_banner ... ok
test terminal::help_redirected_to_file_stays_plain ... ok
test terminal::banner_precedes_help ... ok
test terminal::banner_only_on_terminal ... ok
test terminal::no_color_respected ... ok
test closed_stdin_does_not_block ... ok
test terminal::usage_errors_on_terminal_show_only_the_error ... ok
test terminal::no_color_keeps_banner ... ok
test start_rejects_invalid_arguments_with_its_help ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.15s

$ cargo test --locked -p azure-double --test directory
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running tests/directory.rs (target/debug/build/azure-double/8c34f9fa5b6b3bbc/out/directory-8c34f9fa5b6b3bbc)

running 9 tests
test check_reports_a_file_it_cannot_read ... ok
test check_reads_a_document_that_starts_with_a_byte_order_mark ... ok
test check_reads_what_tenant_show_writes ... ok
test check_reports_where_json_breaks_without_echoing_it ... ok
test check_wants_a_json_object ... ok
test help_says_the_check_reads_a_tenant_document ... ok
test usage_errors_show_the_command_syntax ... ok
test check_accepts_every_document_that_imports_and_counts_what_it_holds ... ok
test check_refuses_every_document_that_import_refuses_with_the_same_message ... ok

test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s
```
