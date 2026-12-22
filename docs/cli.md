# Azure Double CLI

Use `azure-double` from a terminal or a script to start Azure Double, check test data, and manage a running instance. Run `azure-double --help` to find the commands available in your build.

## Choose a task

| To do this | Go to |
|---|---|
| Install the Linux package or build a debug executable | [Install or build the CLI](install-cli.md) |
| Start the emulated services or diagnose startup errors | [Start Azure Double](start-azure-double.md) |
| Create an editable tenant seed for signing in with the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/what-is-azure-cli) | [Create a seed for the Azure CLI](#create-a-seed-for-the-azure-cli) |
| Sign in and run Azure CLI commands without changing your real profile | [Run a client scenario](#run-a-client-scenario) |
| Open the local browser view without starting the service listeners | [Start only the portal](portal.md#start-the-portal) |
| Connect a client over HTTPS | [Choose the addressing](start-azure-double.md#choose-the-addressing) or [set an HTTPS origin](start-azure-double.md#serve-a-listener-over-https), and [configure certificate trust for the client process](manage-installation-root.md#trust-the-root-in-one-shell) |
| Validate a tenant file before importing it | [Check a tenant document](check-tenant-document.md) |
| Load test data, change the service time, or diagnose a failing request | [Manage Azure Double](management.md) and the [management command reference](management-reference.md) |
| Add Azure Double as a cloud to the Azure CLI and Azure PowerShell, or remove it | [Register Azure Double as a cloud](#register-azure-double-as-a-cloud) |
| Print the settings each client needs to use the running instance | [Print client settings](#print-client-settings) |
| Check that this machine is ready for the running instance's addressing | [Check readiness](#check-readiness) |
| Set a machine up for the default addressing or for Azure Double's own cloud, and undo it | [Use the default addressing](start-azure-double.md#use-the-default-addressing) or [use Azure Double's own cloud](start-azure-double.md#use-azure-doubles-own-cloud) |
| Read help, the version, or an error from a script | [Read CLI output](cli-output.md) |

## Install the CLI

See [Install the CLI](install-cli.md#install-the-cli) for the release files, install locations, and how to verify the installation.

## Build the CLI

See [Build the CLI](install-cli.md#build-the-cli) for the debug build command and executable location.

## Show help

See [Show help](cli-output.md#show-help) for the command syntax and help output.

## Check a tenant document

See [Check a tenant document](check-tenant-document.md) for a sample document and how to read a validation error.

## Create a Seed for the Azure CLI

Run `azure-double init` to create `.double/tenant.json`, a minimal fictional tenant with an application password credential, the application's and Resource Manager's service principals, and one subscription called `Contoso Test`. The credentials are public test data for Azure Double only. The command starts no services and changes no client profile or certificate store. It prints the path as `{"seed": "<path>"}`.

```shell
azure-double init
azure-double directory check .double/tenant.json
azure-double start --seed .double/tenant.json
```

Pass `--directory <directory>` to write somewhere else. The directory's parent must exist, and the target directory must not exist: a repeated initializer fails without changing your files. A write failure leaves the new directory for inspection. Paths in errors show control characters as text. Edit the seed to change the tenant, then pass the same `--seed` on each restart because the tenant state lives in memory.

The Azure CLI signs in only over HTTPS. The `start` command above serves Resource Manager and the sign-in authority over HTTPS at `localhost`, with a certificate from the [installation root](manage-installation-root.md). [Sign in with the Azure CLI](services/arm/README.md#sign-in-with-the-azure-cli) describes the client configuration. Use the seed's values in place of that page's fictional ones: tenant `11111111-1111-4111-8111-111111111111`, application ID `33333333-3333-4333-8333-333333333333`, and password `not-a-real-secret`.

`init` names Resource Manager's service principal for each audience that the cloud publishes, with and without its final `/`, so a token for any of them signs in. The [`--addressing` and `--name-suffix` options](start-azure-double.md#choose-the-addressing) choose the cloud, as they do for `start`. By default, the names are the public cloud's audiences, such as `https://management.core.windows.net/`. To start Azure Double's own cloud, initialize with the options that you pass to `start`:

```shell
azure-double init --addressing named
azure-double start --addressing named --seed .double/tenant.json
```

An invalid `--addressing` or `--name-suffix` is a usage error (exit `2`), and `init` writes nothing.

## Run a Client Scenario

Install the [Azure CLI](https://learn.microsoft.com/cli/azure/install-azure-cli), tested with version 2.94.1, and initialize the scenario above. Start Azure Double with the seed and local HTTPS origins:

```shell
azure-double start --seed .double/tenant.json \
  --authority-origin https://localhost:7401 \
  --resource-manager-origin https://localhost:7402 \
  --graph-origin https://localhost:7403
```

From another terminal in the same directory, run:

```shell
azure-double client run azure-cli --accept-local-authority -- account list --output table
```

The runner reads the seed's one application and plaintext password credential, discovers the running cloud through its portal, and reuses `cloud register` in a private `.double/azure-cli` profile. It clears that profile's sign-in cache with `az account clear` before each login, so a restarted instance's signing keys can't invalidate a reused token. It forwards the arguments after `--` to the released Azure CLI, retaining its output and numeric exit code. Standard input is closed. Your existing Azure profile and extensions are untouched, and telemetry and update checks are disabled in the child processes.

`--accept-local-authority` explicitly acknowledges that disabling instance discovery also disables authority validation; [#389](https://github.com/Azure/double/issues/389) tracks that existing client decision. TLS verification stays enabled using only the installation's constrained public root, loaded without creating a root or changing any certificate store. `--directory` selects another scenario, and `--portal` selects another loopback HTTP portal. If the instance runs elsewhere, export its root with `azure-double certificate export` and pass that public PEM or DER file with `--certificate`; no private key is needed.

The runner refuses missing clients or instances, invalid or ambiguous seeds, nonlocal or plain-HTTP cloud endpoints, symbolic links in the profile, and unrecognized or conflicting profile bindings. Use a new scenario directory after changing the tenant, application ID, or cloud endpoints. Replacing the installation root alone is supported: the runner refreshes its private certificate bundle on the next invocation. Remove only the generated `azure-cli` directory to discard its profile and sign-in caches. The runner is not a network sandbox for arbitrary `az` arguments; use an externally network-isolated container for that guarantee.

## Start Azure Double

See [Start Azure Double](start-azure-double.md) for listeners and startup options, or [Request log](management.md#request-log) to record the requests they answer.

By default every service starts. Repeat `--service <name>`, or list names separated by commas in `AZURE_DOUBLE_SERVICES`, to start selected services, their dependencies, and the platform services. Any `--service` replaces the variable. `azure-double service show` lists what runs, why, and the listeners each service serves. See [Services](registry.md) for startup errors and responses for services that do not run.

### Serve a listener over HTTPS

See [Serve a listener over HTTPS](start-azure-double.md#serve-a-listener-over-https) to set an HTTPS origin.

### What Azure Double trusts

See [Provider HTTPS trust](providers.md#call-another-host) for the certificates that providers accept when they call another listener.

## Start the portal

See [Start the portal](portal.md#start-the-portal) for the launch options, readiness output, and shutdown.

## Manage a running Azure Double

See [Use the management API](management.md#use-the-management-api) for the CLI and HTTP forms, or look up a command in the [management reference](management-reference.md).

### Control the service time

See [Service time](management.md#service-time) to set, stop, or resume the instance's clock.

### Turn a feature flag on or off

See [Feature flags](management.md#feature-flags) to list the flags and turn one on or off.

## Manage the installation root

See [Manage the installation root](manage-installation-root.md) for the certificate commands, state directory, and trust options.

### Trust the root in one shell

See [Trust the root in one shell](manage-installation-root.md#trust-the-root-in-one-shell) to configure client processes without changing a system trust store.

### Trust the root in one browser profile

See [Trust the root in one browser profile](manage-installation-root.md#trust-the-root-in-one-browser-profile) to make one disposable Microsoft Edge profile trust the root on Linux, without root and without a system-wide change.

### Trust the root on the system

See [Trust the root on the system](manage-installation-root.md#trust-the-root-on-the-system) for the supported container trust store and how to undo a change.

## Register Azure Double as a cloud

`azure-double cloud register` adds the cloud a running Azure Double serves to the clients on this machine that keep a list of clouds, and `azure-double cloud unregister` removes it. Neither command runs on its own: `start` never changes a client's configuration. The names mirror `az cloud register` and `az cloud unregister`.

```shell
azure-double cloud register
azure-double cloud unregister
```

Register asks the running instance's portal for the cloud it serves, through the `cloud` field of [`GET /api/status`](portal.md#pages-navigation-and-status), so it registers the addresses and ports that instance serves at, not the defaults. When no instance answers, it changes nothing and names `azure-double start`. Register changes, for each client that is installed:

| Client | Register | Unregister |
|---|---|---|
| The Azure CLI | Runs [`az cloud register`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/_help.py#L25-L48) with the instance's Resource Manager, authority, and Microsoft Graph addresses, the Resource Manager audience, and, when the Key Vault origin is a wildcard such as `https://*.vault.azure-double.localhost:7404/`, the Key Vault DNS suffix, then [`az cloud set`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/_help.py#L49-L58) to select the cloud: `AzureDouble` under the default addressing, or the name suffix, such as `azure-double.localhost`, under [`--addressing named`](start-azure-double.md#choose-the-addressing). A cloud of that name with the same endpoints is selected and not registered again. A cloud of that name with other endpoints stops register, which changes nothing and prints the Azure CLI commands that remove that cloud: `az cloud set` to another cloud first when it's selected, then `az cloud unregister`. | Selects the cloud that was selected before register, then runs [`az cloud unregister`](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/_help.py#L64-L73) when register added the cloud. A cloud that was registered before register stays. |
| Azure PowerShell (`Az.Accounts`) | Runs [`Add-AzEnvironment`](https://github.com/Azure/azure-powershell/blob/v16.5.0-November2026/src/Accounts/Accounts/help/Add-AzEnvironment.md) with the same values. Azure PowerShell selects an environment when you sign in, so register prints the next step, such as `Connect-AzAccount -Environment AzureDouble` under the default addressing, and records the default context. An environment of that name with the same endpoints is left as it is. An environment of that name with other endpoints stops register, which changes nothing and prints `Remove-AzEnvironment -Name <cloud>`. | Selects the recorded context again with [`Select-AzContext`](https://github.com/Azure/azure-powershell/blob/v16.5.0-November2026/src/Accounts/Accounts/help/Select-AzContext.md) when the default context uses the cloud, then runs [`Remove-AzEnvironment`](https://github.com/Azure/azure-powershell/blob/v16.5.0-November2026/src/Accounts/Accounts/help/Remove-AzEnvironment.md). |

Before each change, the command prints a `Change:` line with what it changes, an `Affects:` line with what the change affects, and an `Undo:` line with the command that reverses it, then the result. The undo works as printed: unregister's undo includes `--portal` when register read a portal other than the default.

| Option | Effect |
|---|---|
| `--portal <url>` | With register or [settings](#print-client-settings), the portal address of the running instance. The default is `http://127.0.0.1:7400/`. Use the address `azure-double start` prints when the portal runs on another port. |
| `--client azure-cli`, `--client azure-powershell` | Change only the named client. Repeat it for both. A named client that isn't installed is an error; without `--client`, the command skips a client that isn't installed. |
| `--output json` | Print one JSON document instead of text. Its `clients` array has one entry for each client, with `client`, `outcome`, and, for each change, `change`, `affects`, and `undo`. |

Register records what it added, and what each client had selected before, in `cloud-registration.json` in the [state directory](manage-installation-root.md). Unregister reads the record to tell what to remove and what to select again, and deletes each client's entry once it has reversed it. When the record can't be read or written, both commands change nothing and say why.

Each command starts the clients with their telemetry and update checks turned off for that run: `AZURE_CORE_COLLECT_TELEMETRY=false`, `AZURE_CORE_CHECK_VERSION=false`, `POWERSHELL_TELEMETRY_OPTOUT=1`, and `POWERSHELL_UPDATECHECK=Off`. In Azure PowerShell, it first runs [`Update-AzConfig -EnableDataCollection $false -Scope Process`](https://github.com/Azure/azure-powershell/blob/v16.5.0-November2026/src/Accounts/Accounts/help/Update-AzConfig.md), which applies to that process only and leaves your saved settings as they are.

On Windows, the command runs Azure PowerShell with `pwsh`. When `pwsh` isn't installed, or has no `Az.Accounts` module, it tries Windows PowerShell, `powershell`.

To sign in, each client also needs to trust the [installation root](manage-installation-root.md#trust-the-root-in-one-shell), and the Azure CLI needs `AZURE_CORE_INSTANCE_DISCOVERY=false` in its environment. `Az.Accounts` 5.5.4 signs in with `Connect-AzAccount -Environment <cloud>`, such as `AzureDouble` under the default addressing, and needs no other switch: it [lists subscriptions](services/arm/README.md#list-subscriptions) and [tenants](services/arm/README.md#list-tenants) at API version `2021-01-01`, which Resource Manager serves, so the sign-in fills its context with the tenant's subscriptions, and `Get-AzTenant` returns the tenant. The [registration test](../crates/azure-double/tests/cloud_register.rs) runs that sign-in as a service principal that names its tenant with `-Tenant`, then reads the subscription with `Invoke-AzRestMethod`.

## Print client settings

`azure-double cloud settings` prints the settings each client needs to use the running Azure Double, and changes nothing: it prints commands rather than running them.

```shell
azure-double cloud settings
azure-double cloud settings --output json
```

Like register, it reads every address from the running instance's [`GET /api/status`](portal.md#pages-navigation-and-status), so the settings name the addresses and ports that instance serves at. It takes `--portal <url>` and `--output json`. On Windows, every line it prints is for PowerShell: variables as `$env:NAME = 'value'` and arguments in PowerShell's quotes; elsewhere, they're for a POSIX shell: variables as `export NAME='value'` and arguments in single quotes where a shell would read them specially. Either way, a variable reaches every program the shell starts afterward, with its value exactly as given, even one with a space or a quotation mark. When no instance answers, it prints nothing on standard output, names `azure-double start`, and exits with `1`.

| Section | What it gives |
|---|---|
| Root trust | `eval "$(azure-double certificate env)"`, which [trusts the root in one shell](manage-installation-root.md#trust-the-root-in-one-shell), or, on Windows, `azure-double certificate env \| Invoke-Expression`. |
| Environment | `AZURE_AUTHORITY_HOST`, the authority's address, which each Azure Identity credential reads. |
| Service addresses | Each running service's origin, from the `endpoints` field of the status, and the vault host suffix, the name every vault created through Resource Manager is a label under, `vault.<suffix>` with the Key Vault listener's port, under the default too, so a client that builds those vaults' names itself takes it from here. It's a different suffix from the Key Vault DNS suffix that register passes, `cloud.keyVaultDnsSuffix` in the status, which is where the configured vault is and is set only for a wildcard Key Vault origin. The two match for a wildcard origin `*.vault.<suffix>`. When the Key Vault listener can't serve created vaults' names, because it shares its port with another service under concrete names or its wildcard origin is under another name, such as `*.keys.azure-double.localhost`, the provider refuses to create vaults, so settings prints `Vault host suffix: none` and says why, and `vaultHostSuffix` is `null`. Blob Storage and App Configuration keep localhost addresses under Azure Double's own cloud, and no client section names them while they answer `501`. |
| Azure CLI | The environment that [`client run azure-cli`](#run-a-client-scenario) sets for the Azure CLI, with `REQUESTS_CA_BUNDLE` naming the root certificate that `certificate env` publishes in the [state directory](manage-installation-root.md), then the `az cloud register` and `az cloud set` commands that [register](#register-azure-double-as-a-cloud) runs, and `azure-double cloud register` as the one command that does both and records its undo, with `--portal` and the portal settings read when it isn't the default, so it registers the same instance. [Run a client scenario](#run-a-client-scenario) says what that environment turns off. |
| Azure PowerShell | `Add-AzEnvironment` with the same values, then `Connect-AzAccount -Environment AzureDouble`, which [register](#register-azure-double-as-a-cloud) describes, and `Get-AzSubscription`. |
| .NET, Python, and JavaScript | A snippet that gives the SDK's Resource Manager client the instance's Resource Manager address and audience: `ArmEnvironment`, `base_url` and `credential_scopes`, and `endpoint` and `credentialScopes`. Each snippet states the gap its credential has: an Azure Identity credential asks Microsoft's public cloud about an authority it doesn't know, and signs in here only if the application's code turns instance discovery and authority validation off, which Azure Double doesn't ask for, as [Differences from Azure](services/entra/README.md#differences-from-azure) lists. The .NET snippet is checked by building and running it with Azure.Identity 1.21.0 and Azure.ResourceManager 1.14.0, the Python one with azure-identity 1.27.1 and azure-mgmt-resource-subscriptions 1.0.0, and the JavaScript one with @azure/identity 4.14.1 and @azure/arm-resources-subscriptions 2.1.1, each constructing its client with the printed values on Azure Linux 4. Go has no snippet: the repository pins no Go module that could build and check one. |

With `--output json`, it prints one JSON document with `portal`, `addressing`, `cloud` and `endpoints` as the status reports them, `vaultHostSuffix`, `environment`, `rootTrust` (`command`, an argument array, and `shell`, the line for this system's shell), and `clients`. `clients` has `azureCli` (`environment`, `commands` as argument arrays, and `note`), `azurePowerShell` (`commands` as PowerShell lines, and `note`), and `dotnet`, `python`, and `javascript`, each with `snippet` and `gap`. Every address in it is one the instance serves on this machine; the public identities it names are the Resource Manager audience, `https://management.core.windows.net/`, and its scope.

## Check readiness

`azure-double status` reports whether this machine is ready for the addressing of the running Azure Double, and names what closes each gap on this system: one command, the resolver setting on Linux, or a hosts-file line on Windows and macOS. It changes nothing.

```shell
azure-double status
azure-double status --output json
```

It makes these checks, in this order:

| Check | Ready when | What closes the gap |
|---|---|---|
| `instance` | An Azure Double portal answers [`GET /api/status`](portal.md#pages-navigation-and-status) at `--portal`, by default `http://127.0.0.1:7400/`, with a readiness report: `status` is `ready`, `addressing` is `localhost` or `named`, `endpoints` gives an origin for each running host, the portal among them, and under Azure Double's own cloud `cloud` names it. An answer without them, such as `{}` from another service or an older Azure Double, reports `unknown`, and no certificate or name check runs on it. | `azure-double start`, or `--portal` with the address `start` prints |
| `root trust` | The system trust store holds the [installation root](manage-installation-root.md#trust-the-root-on-the-system). When every endpoint the instance serves is `http://`, no client needs the root, so the check reports `not needed` and passes. | On Linux, `azure-double certificate trust`. On Windows, `azure-double certificate export --out azure-double-root.cer; Import-Certificate -FilePath azure-double-root.cer -CertStoreLocation Cert:\CurrentUser\Root`, which asks once for consent. On macOS, `azure-double certificate export --out azure-double-root.pem && security add-trusted-cert -r trustRoot -k ~/Library/Keychains/login.keychain-db azure-double-root.pem`, which asks for your password. |
| `served certificates`, when any endpoint is `https://` | Each HTTPS listener completes a handshake that trusts only the installation root, for the name a client sends: its origin's name, a name under a wildcard, and under the default a vault name to the Key Vault listener at `localhost`. A listener that presents another certificate, such as one `start --host-certificate` names, reports `unknown`, since clients here may not trust it. | None: trust that certificate's issuer, or serve the listener without `--host-certificate` |
| Each name the instance serves, other than `localhost` and IP addresses | The name resolves on this machine, and only to loopback addresses, as the hosts file and, on Linux, `/etc/nsswitch.conf` show. | Under Azure Double's own cloud (`--addressing named`), `azure-double start --addressing localhost`. Under the default, the name comes from an origin option, such as `--key-vault-origin`, so `azure-double start` without it. |
| The [vault names](services/key-vault/vaults.md), when Key Vault runs | Every name under them resolves on this machine, and only to loopback addresses: names under `vault.azure-double.localhost` under the default, and under `vault.<suffix>` under Azure Double's own cloud. A vault's `vaultUri` is a name there under both setups, so the default checks it too, even though every listener is at `localhost`. On Linux, that takes a source in `/etc/nsswitch.conf` that resolves every name under `localhost` to loopback, `myhostname` or `resolve`, that ends the lookup before any source that can send it off the machine, such as `dns`; a hosts-file line covers only one vault. Status follows the action after each status in that line as glibc's `nsswitch.conf(5)` defines it: a source ends a lookup it answers only when the action after `SUCCESS` is `return`, the default, and a source that can't answer, such as `resolve` without systemd-resolved or `files` without a hosts file, passes the lookup on unless the action after `UNAVAIL` is `return`. A line glibc can't parse, or one whose result depends on whether such a source can answer, is unknown. On Windows and macOS, where Azure Double reads only the hosts file, the check is ready once the file maps a vault's name to loopback, and names those vaults; a vault without a line doesn't resolve. | Under Azure Double's own cloud, `azure-double start --addressing localhost`. Under the default, on Linux only, the resolver setting `hosts: files myhostname` in `/etc/nsswitch.conf`, which [vaults](services/key-vault/vaults.md) describes; on Windows and macOS, which have no such setting, a hosts-file line such as `127.0.0.1 <vault-name>.vault.azure-double.localhost` for each vault. When the hosts file maps a vault's name to another address, remove that line; the resolver setting doesn't override one. |

When `--portal` names a port other than `7400`, each `azure-double start` command status names adds `--portal-port` with that port, so the instance it starts answers where status looks. The names come from the `endpoints` field of the running instance's status, so under the default only a name an origin option serves is checked, besides the vault names. `status` never looks a name up, so no check sends a lookup off the machine. It reads the hosts file (`/etc/hosts`, or `%SystemRoot%\System32\drivers\etc\hosts` on Windows), and on Linux the `hosts` line of `/etc/nsswitch.conf`, or glibc's default order, `dns [!UNAVAIL=return] files`, without one. [RFC 6761](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) gives every name under `localhost` the loopback address, and `myhostname` and `resolve` apply that rule. When a source that can send the lookup off the machine comes first, or on Windows and macOS when the hosts file doesn't list the name, the check reports `unknown` with what closes it, since only a lookup could tell. Blob Storage and App Configuration keep localhost addresses under Azure Double's own cloud, so no name of theirs is checked. Azure Double never changes the hosts file or the resolver configuration; a name that doesn't resolve is closed by serving `localhost` instead, or, for the vault names under the default, by the resolver setting on Linux or a hosts-file line on Windows and macOS. On Linux, the root trust check reads the bundle Azure Linux 4 builds from its system trust store, `/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem`, which `certificate trust` rebuilds; on a Linux system without that bundle, the check reports `unknown` and names no command, and [trust the root in one shell](manage-installation-root.md#trust-the-root-in-one-shell) there instead. Azure Double doesn't read the Windows or macOS trust store: with no installation root, the check reports a gap with that platform's command, and with one, it reports `unknown` and still names the command. Only the Linux check is verified on a real system; the Windows and macOS text is checked by unit tests, and the macOS command is untested.

The text output gives one line for each check, with its state, `ready`, `gap`, `unknown`, or `not needed`, and, for each check that names what closes it, a `Run:` line with the command, `Set:` and `See:` lines with the resolver setting and the vaults page, `Add:` and `See:` lines with the hosts-file line, or a `Remove:` line, then `No gaps: this machine is ready.` or the number of gaps and, apart from them, of checks that couldn't be made, such as `1 gap, 1 check unknown.`. With `--output json`, it prints one JSON document with `portal`, `addressing` (`localhost`, `named`, or `null` when no instance answers with a readiness report), `ready`, and a `checks` array. Each check has `name`, `state`, `detail`, a `command` when one closes it, as for a gap and for root trust that status can't read, `setting`, `file` and `docs` for a gap the resolver setting closes, `hostsLine`, `file` and `docs` for one a hosts-file line closes, or `remove` and `file` for a name that resolves elsewhere; a name check also has the `addresses` it found. The command exits with `0` when every check is ready or not needed, and `1` when any check isn't.

## Banner

See [Banner](cli-output.md#banner) to control the artwork and color.

## Print the version

See [Print the version](cli-output.md#print-the-version) for the format of `azure-double --version`.

## Usage errors

See [Usage errors](cli-output.md#usage-errors) for examples of invalid arguments and where the CLI prints the error.

## Exit status

See [Exit status](cli-output.md#exit-status) to distinguish a usage error from a failed operation.

## Test the CLI

See [Test the CLI](test-cli.md) for the contributor checks.
