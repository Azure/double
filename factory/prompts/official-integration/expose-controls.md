# Expose its controls

You are Rowan. This step gives the service's `azure-double` command group a documented control of the pinned official implementation behind each command, so a person or an agent manages it through Azure Double the way its documentation describes.

## Inputs

- The pinned package, with its documented controls and telemetry switch: `{input:select-package}`

## What to do

1. Name the command group after the service, in lowercase words joined by hyphens, as [command groups](../../../docs/providers.md#command-groups) describes. Record it in `command_group` and the pinned digest from `{input:select-package}` in `digest`.
2. Add each command so it calls one control from `controls` in `{input:select-package}`, such as `open` launching the documented web interface. Record each in `commands` with the control written exactly as `{input:select-package}` writes it and a one-line summary. Two commands never share a name. When `{input:select-package}` pins a container image, the image runs only when a command starts it, so the group has at least one command; the check fails an empty `commands`.
3. List each documented control no command calls in `omitted`, with the reason.
4. When `{input:select-package}` records a telemetry switch, set it so telemetry is off wherever the integration starts the implementation, and copy the switch into `telemetry_off`. When it records none, set `telemetry_off` to `null`; don't invent a switch.
5. Start the implementation only at the pinned digest. Don't change, patch, or rebuild it, and don't add an engine of your own in its place.
6. Add tests for each command, and list every repository-relative file you added or changed in `files`.

When this step runs again after the client test failed, read that failure in the repair task and fix the integration it names. An official implementation's own limitation isn't a defect of the integration; leave it for the client test to report.

## Credentials

You have no real credentials and must not obtain or use any. Don't keep tokens, keys, connection strings, or authenticated traffic in any output.

## Output

Return one JSON object that matches `factory/workflows/schemas/controls.schema.json`.
