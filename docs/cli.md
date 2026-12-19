# Azure Double CLI

Use `azure-double` from a terminal or a script to start Azure Double, check test data, and manage a running instance. Run `azure-double --help` to find the commands available in your build.

## Choose a task

| To do this | Go to |
|---|---|
| Install the Linux package or build a debug executable | [Install or build the CLI](install-cli.md) |
| Start the emulated services or diagnose startup errors | [Start Azure Double](start-azure-double.md) |
| Open the local browser view without starting the service listeners | [Start only the portal](portal.md#start-the-portal) |
| Connect a client over HTTPS | [Set an HTTPS origin](start-azure-double.md#serve-a-listener-over-https) and [configure certificate trust for the client process](manage-installation-root.md#trust-the-root-in-one-shell) |
| Validate a tenant file before importing it | [Check a tenant document](check-tenant-document.md) |
| Load test data, change the service time, or diagnose a failing request | [Manage Azure Double](management.md) and the [management command reference](management-reference.md) |
| Read help, the version, or an error from a script | [Read CLI output](cli-output.md) |

## Install the CLI

See [Install the CLI](install-cli.md#install-the-cli) for the release files, install locations, and how to verify the installation.

## Build the CLI

See [Build the CLI](install-cli.md#build-the-cli) for the debug build command and executable location.

## Show help

See [Show help](cli-output.md#show-help) for the command syntax and help output.

## Check a tenant document

See [Check a tenant document](check-tenant-document.md) for a sample document and how to read a validation error.

## Start Azure Double

See [Start Azure Double](start-azure-double.md) for listeners and startup options, or [Request log](management.md#request-log) to record the requests they answer.

By default every service starts. Repeat `--service <name>` to start selected services, their dependencies, and the platform services. `azure-double service show` lists what runs, why, and the listeners each service serves. See [Services](registry.md) for startup errors and responses for services that do not run.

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
