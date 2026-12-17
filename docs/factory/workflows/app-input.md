# Inventory reviewed SDK calls

`app-input inventory` records reviewed SDK calls from an application's source files. It checks the supplied call and optional wire-version anchors. It does not resolve symbols, infer routes, deduce wire versions from package versions, or assess emulator support.

Use an authorized read-only app snapshot in isolated Linux. Run `app-input inventory` with the application root as its working directory. Paths to reviewed files are relative to that directory. The request lists reviewed files and each SDK call's package, package version, symbol, relative path, one-based line, and literal `call` text. That text must appear on the cited line. For an optional known wire `api_version`, cite its value, path, and one-based line in a reviewed file. The value must match a whole token, so `2023-11-03-preview` does not substantiate `2023-11-03`.

Set `bicep` to `null` for source-only inventory. Resource types and their API versions remain unknown, not absent. Record missing SDK wire versions or other unresolved evidence in `unknowns` when relevant; each entry must be nonempty without surrounding whitespace. Supplying a Bicep entry point or compiler receipt is rejected; no Bicep is run.

The [output schema](../../../factory/workflows/schemas/app-inventory.schema.json) describes the inventory shape and requires source lines to start at one. The CLI also checks cross-item consistency: the `services` set must match the services named by observed targets. JSON Schema does not enforce that equality. `inventory` runs the CLI checks before writing JSON; a validation error leaves stdout empty.

Run the standalone synthetic example with the approved offline Cargo cache:

```sh
cargo test --offline --locked -p factory-runner --test app_inventory
cargo build --offline --locked -p factory-runner --bin app-input
tool="$PWD/target/debug/app-input"
fixture="$PWD/factory/fixtures/workflows/app-input"
inventory=$(cd "$fixture" && "$tool" inventory app.json)
printf '%s\n' "$inventory" | "$tool" check-inventory /dev/stdin
printf '%s\n' "$inventory"
```

Exit `0` means the inventory command or its validation succeeded. It does not mean evidence is complete, scope has been decided, or any app ran.
