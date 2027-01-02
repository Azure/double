# Run a self-hosted agent

[Azure DevOps](README.md) / Run a self-hosted agent

Register the released [Azure Pipelines agent](https://github.com/microsoft/azure-pipelines-agent) 5.282.0, install the `CmdLine` task, and let the agent run a job you queue.

Azure Double has no pipeline YAML, and [pipeline runs](pipelines.md) don't queue jobs, so you queue the job and install the task with the management command-line interface (CLI).

The agent registers in the `Default` pool, exchanges its signed client assertion for an access token, and takes the job with `run.sh --once`. The agent runs one [Command line](https://github.com/microsoft/azure-pipelines-tasks/tree/master/Tasks/CmdLineV2) `CmdLine@2` step and reports its timeline, log, and result.

## Start the listener over HTTPS

The agent sends a personal access token as Basic authentication, so give the listener an HTTPS origin, then [trust the installation root](../../manage-installation-root.md#trust-the-root-in-one-shell) in the shell that runs the agent:

```bash
azure-double start --devops-origin https://localhost:7499
eval "$(azure-double certificate env)"
```

The agent keeps certificate validation on: it reads `SSL_CERT_DIR`, and the task's Node.js reads `NODE_EXTRA_CA_CERTS`. These steps are for Linux: .NET on macOS doesn't read `SSL_CERT_DIR`, so the agent there refuses the certificate.

## Configure the agent

Unpack the agent release, then register it with the fictional token `azure-double-local`, never a real one:

```bash
./config.sh --unattended --url https://localhost:7499/contoso --auth pat --token azure-double-local --pool Default --agent agent-one
```

The output ends as follows, with the banner and license text left out:

```console
Successfully added the agent
Testing agent connection.
2026-12-22 12:43:49Z: Settings Saved.
```

Azure Double stores the agent's public key and verifies each RS256 client assertion the agent signs before it issues an access token.

## Install the task and queue a job

The worker downloads each task from the service. With Node.js 20, Git, and `zip`, build `CmdLine` 2.283.0 from a pinned commit of [azure-pipelines-tasks](https://github.com/microsoft/azure-pipelines-tasks) and wrap its zip in the JSON document `devops task install` reads.

The task folder's `.npmrc` and lockfile name a Microsoft feed that asks for authentication. These commands delete `.npmrc` and point the lockfile at the registry in `NPM_REGISTRY`, or the public npm registry when it isn't set. Where an administrator requires an approved registry, set `NPM_REGISTRY` first, and stop if it can't serve the packages.

```bash
git init -q tasks
cd tasks
git remote add origin https://github.com/microsoft/azure-pipelines-tasks.git
git fetch -q --depth 1 origin cb06f28c1c42e5b8649e3d05393d72432f6ee737
git sparse-checkout set --no-cone Tasks/CmdLineV2
git checkout -q FETCH_HEAD
cd Tasks/CmdLineV2
rm .npmrc
registry=${NPM_REGISTRY:-https://registry.npmjs.org}
sed -i.bak "s#https://[^\"]*/npm/registry/#${registry%/}/#" package-lock.json
npm ci --no-audit --no-fund
npx --no-install tsc -p .
zip -qr ../../../cmdline.zip task.json task.loc.json cmdline.js icon.png Strings node_modules -x 'node_modules/.bin/*'
cd ../../..
node -e "const fs=require('fs');fs.writeFileSync('cmdline-task.json',JSON.stringify({base64:fs.readFileSync('cmdline.zip').toString('base64')}))"
```

Install the task. The command reads its ID, name, and version from the zip's `task.json`:

```console
$ azure-double devops task install --organization contoso --package cmdline-task.json
id       d9bafed4-0b18-4f58-968d-86655b4d2ce9
name     CmdLine
version  2.283.0
```

Queue a job. `devops job queue` refuses until the organization has `CmdLine` 2.283.0, and returns the `requestId` the other commands use:

```console
$ azure-double devops job queue --organization contoso --script "echo hello"
requestId   2
jobId       ca11bd11-d299-4ee7-a535-ac85eae47be8
planId      3befe51f-be4a-4d19-9009-a0e93a134e58
timelineId  95cbe47b-847e-4402-9baf-204f52846d6f
script      echo hello
state       queued
result
log

records:
  []

feed:
  []
```

## Run the job and read the result

Run the agent once:

```console
$ ./run.sh --once
Scanning for tool capabilities.
Connecting to the server.
2026-12-22 12:43:50Z: Listening for Jobs
2026-12-22 12:43:50Z: Running job: Job
2026-12-22 12:43:51Z: Job Job completed with result: Succeeded
```

Then read the job. The log is cut short and the `records` and `feed` entries are left out:

```console
$ azure-double devops job show --organization contoso --request-id 2
requestId   2
jobId       ca11bd11-d299-4ee7-a535-ac85eae47be8
planId      3befe51f-be4a-4d19-9009-a0e93a134e58
timelineId  95cbe47b-847e-4402-9baf-204f52846d6f
script      echo hello
state       completed
result      succeeded
log         2026-12-22T12:43:50.4417379Z ##[section]Starting: Initialize job\n...

records:
  [
    ...
  ]

feed:
  [
    ...
  ]
```

`devops job show` returns:

- `state` and `result`: `succeeded`, or `failed` when the script exits with a nonzero code.
- `records`: the timeline records the worker reported, including the `CmdLine` step's own `Task` record with its `state` and `result`.
- `feed`: the console lines.
- `log`: the uploaded log, which holds the script's output.

Once a job completes, its timeline, feed, logs, and result don't change, and a further report returns `409`. [Operations](operations.md#self-hosted-agents-and-jobs) lists the agent routes and the tokens each accepts. [Run the client tests](clients.md#run-the-client-tests) runs the released agent.

## Use tokens

The only personal access token accepted is the fictional `azure-double-local`. The agent's access token and a job's token last one hour on the [service clock](../../management.md#service-time). The listener's token acts only on its own agent's sessions, messages, and job requests, and a job's token only on its own plan.

Opening a session or renewing a job request with a body that isn't a JSON object returns `400`.

Azure Double doesn't emulate a rejected personal access token during `config.sh`, a request that reads an agent back after its listener connects, pipeline definitions, YAML, agent updates, or any task other than `CmdLine` 2.283.0.
