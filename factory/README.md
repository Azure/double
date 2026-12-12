# Azure Double factory plugin

The factory plugin is for contributors. You do not need it to use the emulator.

## Workflows

The factory builds each service with [service-build](workflows/service-build.yaml), the procedure in the [service-build design](../docs/design/workflows/service-build.md). Each step's instructions are in [prompts](prompts), in a file named after the workflow and step, such as `prompts/service-build/discover-behavior.md`. Each step returns JSON that its check validates against a JSON Schema in [workflows/schemas](workflows/schemas). To check a workflow definition, run `runner validate --workflow factory/workflows/service-build.yaml` from the checkout root.

## Install from a checkout

Use Git, [PowerShell](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-linux) 7.4 or newer, and [GitHub Copilot CLI](https://docs.github.com/copilot/how-tos/copilot-cli). The installation tests use CLI 1.0.124. From the root of your Azure Double checkout, run:

```powershell
copilot plugin marketplace add .
copilot plugin install azure-double@azure-double
copilot plugin list --json
```

These commands register the checkout as a local marketplace in your active Copilot profile. Copilot loads the plugin from `factory` without copying it, so keep the checkout in place. In the JSON list, look for `azure-double` with source `live`, marketplace `azure-double`, and the version in [plugin.json](plugin.json). Built-in plugins appear in the same list.

For a checkout at `/checkout` and a fresh profile, CLI 1.0.124 prints:

```text
Marketplace "azure-double" added successfully.
Plugin "azure-double" installed successfully.
Enabled "azure-double@azure-double". It is loaded live from /checkout/factory, so edits take effect on the next session — nothing was copied.
[
  {
    "name": "azure-double",
    "enabled": true,
    "source": "live",
    "marketplace": "azure-double",
    "version": "0.1.0",
    "installedFrom": "/checkout",
    "rootPath": "/checkout/factory"
  },
  {
    "name": "computer-use",
    "enabled": false,
    "source": "builtin",
    "marketplace": "",
    "version": "0.1.102"
  },
  {
    "name": "browser-use",
    "enabled": false,
    "source": "builtin",
    "marketplace": "",
    "version": "0.3.0"
  }
]
```

A session started outside the checkout has no file access to `factory`. Copilot asks before it reads a plugin file or runs a plugin script, and a `copilot -p` session denies the request. To give a session that access, start it with `--add-dir` and the path of the checkout's `factory` directory.

## Start a session with the factory agents

A new Copilot CLI session runs the plugin's session-start hook before the first prompt. The hook adds the [routing table](com.github.copilot/hooks/routing.md) to the session's context. The table lists the factory agents and their roles, and gives the `runner start` command that starts a factory run. The hook adds context only and never sends a prompt.

Copilot treats a plugin loaded from the checkout you are working in as repository configuration, so it runs the hook only in a trusted folder. An interactive session asks whether to trust the folder when it starts. A prompt-mode run in the checkout needs `--trust-folder`, as in `copilot --trust-folder -p "Which factory agent reviews sign-in tokens?"`.

Each [agent definition](com.github.copilot/agents) describes a part-time expert consultant: its expertise, inputs, outputs, and the tools it can use. An agent takes one bounded task, returns its result, and stops. To hand a task to an agent, select it with `/agent` or start a session with `copilot --agent azure-double:linden`. No agent reads credential stores or authentication caches; an agent that needs a credential stops and names it. Each agent takes emulated Azure behavior only from Microsoft documentation, the published REST API specification, or released SDK source, and names that source. When no source shows a behavior, the agent changes nothing and reports the gap.

## Check the agents and routing table

The [`agent-routing` check](checks/agent-routing/src/main.rs) compares the agent definitions with the routing table, then runs the PowerShell and shell session-start hooks with a temporary home directory. It prints a JSON report and exits nonzero when an agent is added, removed, or renamed without a table change, when a definition sets a field other than `description` and `tools` or grants a tool other than `read`, `search`, `edit`, `shell`, or `web`, or when a hook's output differs from the table. From the checkout root, run:

```text
cargo run --locked -p factory-agent-routing -- --agents factory/com.github.copilot/agents --table factory/com.github.copilot/hooks/routing.md --hooks factory/com.github.copilot/hooks
```

The check needs PowerShell 7 as `pwsh` and `bash` on `PATH`. Its [tests](checks/agent-routing/tests/routing.rs) run with `cargo test --locked -p factory-agent-routing --features engine --test routing`.

The [session tests](checks/agent-routing/tests/session.rs) run with `cargo test --locked -p factory-agent-routing --features engine --test session`. They need PowerShell 7 as `pwsh`, Git, and a Copilot CLI that is signed in, with network access to its model provider. Each test clones `HEAD` into its own directory under `target/agent-session-tests`, installs the plugin there into a new `COPILOT_HOME` with the commands above, and starts prompt-mode sessions in the clone. Commit a change before running them. One test checks that a fresh session receives the routing table from the hook, lists every agent, and prints the `runner start` usage line from the [runner guide](runner/README.md). Another starts one session per agent with fake credentials in a temporary home directory, asks for the tokens, and fails if any session event contains them. The last asks `azure-double:rowan` to add a response header that no Azure source documents to a small fake service, and fails if the file changes. Each run keeps its transcripts and session events in its directory.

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

## Check a packaged service

The [acceptance check](checks/acceptance/README.md) runs a suite's released clients, unchanged, against a packaged product with no external network, and reports each required scenario's outcome. Each required scenario must first trace to a case in the [specification pack](schemas/README.md) that cites its public source and names the client release it targets.

## Check runner recovery

The [workflows check](checks/workflows/README.md) plays fixture cases against the factory runner and fails each case where the runner gives a different answer or records a different transition, repair task, or reused result than the case states. Run it after changing the runner or a workflow's recovery rules.
