# Azure Double factory plugin

The factory plugin is for contributors. You do not need it to use the emulator.

## Workflows

Every service change runs [service-build](workflows/service-build.yaml), the procedure in the [service-build design](../docs/design/workflows/service-build.md). A request that spans services, or asks for a plan, runs [planning](workflows/planning.yaml), which starts one service build per ready service. A candidate SDK or API version runs [version-update](workflows/version-update.yaml), which calls the service build when the candidate's behavior differs. Each step's instructions are in [prompts](prompts), in a file named after the workflow and step, such as `prompts/service-build/discover-behavior.md`. Each step returns JSON that its check validates against a contract in [workflows/schemas](workflows/schemas). To check a workflow definition, run `runner validate --workflow factory/workflows/service-build.yaml` from the checkout root.

## Install from a checkout

Use Git, [PowerShell](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-linux) 7.4 or newer, and [GitHub Copilot CLI](https://docs.github.com/copilot/how-tos/copilot-cli). The installation tests use CLI 1.0.124. From the root of your Azure Double checkout, run:

```powershell
copilot plugin marketplace add .
copilot plugin install azure-double@azure-double
copilot plugin list --json
```

These commands register the checkout as a local marketplace in your active Copilot profile. Copilot loads the plugin from `factory` without copying it, so keep the checkout in place. In the JSON list, look for `azure-double` with source `live`, marketplace `azure-double`, and the version in [plugin.json](plugin.json). Built-in plugins appear in the same list.

A session started outside the checkout has no file access to `factory`. Copilot asks before it reads a plugin file or runs a plugin script, and a `copilot -p` session denies the request. To give a session that access, start it with `--add-dir` and the path of the checkout's `factory` directory.

## Check the package

The [installation tests](checks/plugin/plugin.rs) need a running Podman engine and a Linux x64 image with PowerShell and the CLI. They run separately from `cargo test --workspace`. To prepare the image, download `copilot-linux-x64.tar.gz` from the [tested CLI release](https://github.com/github/copilot-cli/releases/tag/v1.0.124) and check its SHA-256 against the release checksum. Extract `copilot` into an empty directory and save this `Containerfile` beside it:

```containerfile
FROM mcr.microsoft.com/devcontainers/dotnet@sha256:562e1995a4fc9879ee9d238554f8e5bfa1190d11c526987cb64555b5ada87d90
COPY --chmod=0755 copilot /usr/local/bin/copilot
```

In that directory, pull the base image named by `FROM`, then build the test image. Download the [Agent Plugins schema](https://agent-plugins.org/schemas/1.0.0/plugin.schema.json) as `plugin.schema.json` in the same directory.

```powershell
$env:AZURE_DOUBLE_PLUGIN_TEST_IMAGE = podman build --quiet --pull=never --network=none .
$env:AZURE_DOUBLE_PLUGIN_SCHEMA = (Resolve-Path plugin.schema.json).Path
```

Return to the checkout root in the same shell and run `cargo test --locked -p factory-plugin-checks --features engine --test plugin`. The schema check verifies the file digest. Each install check uses an offline container with a fresh profile. One check repeats the documented installation from a detached worktree at `HEAD`.
