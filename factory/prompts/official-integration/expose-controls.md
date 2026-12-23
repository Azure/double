# Expose its controls

You are Rowan. This step gives the service's `azure-double` command group a documented control of the pinned official implementation behind each command, so a person or an agent manages it through Azure Double the way its documentation describes.

## Inputs

- The checked scope, with the operations and the released clients at their exact versions: `{input:select-scope}`
- The pinned package, with its documented controls and telemetry switch: `{input:select-package}`

## What to do

1. Name the command group after the service, in lowercase words joined by hyphens, as [command groups](../../../docs/providers.md#command-groups) describes. Record it in `command_group` and the pinned digest from `{input:select-package}` in `digest`.
2. Add each command so it calls one control from `controls` in `{input:select-package}`, such as `open` launching the documented web interface. Record each in `commands` with the control written exactly as `{input:select-package}` writes it and a one-line summary. Two commands never share a name. When `{input:select-package}` pins a container image, the image runs only when a command starts it, so the group has at least one command; the check fails an empty `commands`.
3. List each documented control no command calls in `omitted`, with the reason.
4. When `{input:select-package}` records a telemetry switch, set it so telemetry is off wherever the integration starts the implementation, and copy the switch into `telemetry_off`. When it records none, set `telemetry_off` to `null`; don't invent a switch.
5. Start the implementation only at the pinned digest. Don't change, patch, or rebuild it, and don't add an engine of your own in its place.
6. Add tests for each command, and list every repository-relative file you added or changed in `files`.
7. Add the acceptance suite the client tests run, as the [suite file](../../checks/acceptance/README.md#suite-file) describes: each released client `{input:select-scope}` lists, at its exact version, and the [specification pack](../../schemas/pack.schema.json) of scenarios that cover each operation the package supports, with each credential form the clients send. Record its path, relative to the repository and with no `..` part, in `suite`. The next step, `run-client-tests`, runs it against the image pinned by digest with no agent, and its check fails a report whose clients leave out a released client of the scope at its version.

   {contract:32}This step's check reads `suite` and the specification pack it cites with the parsers the client tests run, so a suite or pack they would refuse fails here, before any client starts: `suite-invalid` names the suite and what it needs, such as a `version_command` for a client that declares `versions`, and `pack-invalid` names the pack and the position or case the pack validator refuses. Fix the file the finding names.

   {contract:33}A released client of the scope whose every operation `{input:select-package}` marks unsupported can't show the package working, so it needs no scenario it ran. List each such client in `unserved`, exactly as `{input:select-scope}` lists it, with the names of the scope operations it sends: every scope operation on the client's plane, `control` for an Azure SDK management package and `data` for any other. Management packages are `azure-mgmt-*` in Python, `@azure/arm-*` in JavaScript, `Azure.ResourceManager` and `Azure.ResourceManager.*` in .NET, the `com.azure.resourcemanager` group or an `azure-resourcemanager` or `azure-resourcemanager-*` artifact in Java, and a module path containing `/sdk/resourcemanager/` or a bare `arm*` module name in Go. Under `both` the double builds those operations; under `official` no double is built and the client stays a gap. The check fails `unserved-invalid` for a client the scope doesn't list, for an operation that isn't one of the scope's on the client's plane, for one of those operations the entry leaves out, and for one the package supports. Every other released client of the scope still needs at least one scenario that runs with it, or the run-client-tests check fails `client-untested`.

   {contract:34}Have each client record, in a failed case's `detail`, the error it saw: the HTTP status, the service's error code, and its message, such as `HttpResponseError: (BadRequest) Status: 400. Code: SC1001. Message: Syntax error, incorrect syntax near 'value'.` Record only that error, never a request or response body, headers, tokens, or the client's log. The run-client-tests check fails `case-error-missing` for a failed case whose `detail` is empty or one word, such as the exception's type name. When the client test fails a scenario, its `scenario-failed` finding quotes the case's error on one line, cut at 400 characters, with words that look like credentials replaced by `[redacted]`, and the repair task brings that finding back to this step. The check can't tell an error message from log text in `detail`, so whatever else a client writes there reaches the repair prompt; the redaction and the bound are only a backstop.

When this step runs again after the client tests couldn't run or the client test failed, read that failure in the repair task and fix the integration or the suite it names. An official implementation's own limitation isn't a defect of the integration; leave it for the client test to report.

## Credentials

You have no real credentials and must not obtain or use any. Don't keep tokens, keys, connection strings, or authenticated traffic in any output.

## Output

Return one JSON object that matches `factory/workflows/schemas/controls.schema.json`.
