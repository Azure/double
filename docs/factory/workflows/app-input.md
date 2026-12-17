# Inventory reviewed SDK calls

`app-input inventory` records reviewed SDK calls from an application's source files. It checks the supplied call and optional wire-version anchors. It does not resolve symbols, infer routes, deduce wire versions from package versions, or assess emulator support.

Use an authorized read-only app snapshot in isolated Linux. The request names reviewed files, exact call sites, package and version, and unresolved evidence. For this source-only layer, set `bicep` to `null`: the output records resource evidence as unknown. Supplying a Bicep entry point or compiler receipt is rejected; no Bicep is run.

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
