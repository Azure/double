# Inventory reviewed SDK calls and declared resources

`app-input inventory` records reviewed SDK calls and can compile a local [Bicep](https://learn.microsoft.com/azure/azure-resource-manager/bicep/) entry point to read declared resource types and API versions. It does not evaluate ARM expressions, build or run the application, deploy resources, choose scope, or assess emulator support.

## Prepare inputs

Use an authorized read-only app snapshot, including any local Bicep modules, in isolated Linux with networking disabled. Run `app-input inventory` with the app root as its working directory. Paths to reviewed files and the entry point are relative to that directory.

The request lists the reviewed source files. Each SDK observation supplies its service, SDK package and package version, symbol, relative path, one-based line, and literal `call` text. The text must appear on the cited line. For an optional known wire `api_version`, cite its value, path, and one-based line in a reviewed file. The value must match a whole token: `2023-11-03-preview` does not substantiate `2023-11-03`. The command does not resolve source symbols, infer routes, or derive wire versions from package versions.

Set `bicep` to a relative `.bicep` path or to `null` for source-only inventory. The source-only result records resource types and API versions as unknown, not absent. Record missing SDK wire versions and other unresolved evidence in `unknowns` when relevant; each entry must be nonempty without surrounding whitespace.

## Read resource evidence

The command runs `bicep build <file> --stdout --no-restore` and cites each observed declaration by the root Bicep path and a JSON pointer into the emitted ARM template. An inline deployment contributes its child declarations to the result. Its wrapper is not a service or target: `provisioning_evidence` records the wrapper's type, API version, path, pointer, mode, and original `dependsOn` strings when present. The command records linked deployments, unrecognized types or versions, and declarations that need parent context as unknown, without resolving expressions.

An `existing` declaration may not appear in the compiled template. Add a reviewed `existing_resources` entry with `resource_type`, `api_version`, `path`, and the one-based `line` containing the literal `'type@version' existing`. Record declarations that cannot be anchored this way in `unknowns`.

The [output schema](../../../factory/workflows/schemas/app-inventory.schema.json) describes the inventory shape and checks literal resource identities, nonempty evidence paths, slash-prefixed JSON pointers, and one-based source lines. SDK evidence requires a source line. The CLI additionally checks that the `services` set matches the services named by observed targets. A validation error leaves stdout empty.

## Run the synthetic example

Use Azure Linux 4 as a non-root user with networking disabled. Before entering the offline environment, make the repository's pinned Rust toolchain, its locked Cargo dependencies, and the released Linux Bicep CLI `0.24.24 (5646341b0c)` available locally. Put that Bicep executable on `PATH`. The example uses only checked-in synthetic sources and local Bicep modules; it does not restore modules or contact Azure. If the offline image lacks ICU, set `export DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1` for the compiler when running these ASCII fixtures.

Run the following from the Azure Double checkout or any directory inside it. The fresh absolute Cargo target directory keeps the executable path stable when the command enters the fixture directory.

```sh
set -eu
repo="$(git rev-parse --show-toplevel)"
bicep_path="$(command -v bicep)"
printf '%s  %s\n' 749c082c665de30e444f508e94a57314ef0cd197d8768dcba7ed9a195be663d2 "$bicep_path" | sha256sum --check
bicep --version
export CARGO_TARGET_DIR="$(mktemp -d)"
(cd "$repo" && cargo build --offline --locked -p factory-runner --bin app-input)
tool="$CARGO_TARGET_DIR/debug/app-input"
fixture="$repo/factory/fixtures/workflows/app-input"
inventory=$(cd "$fixture" && "$tool" inventory app-with-bicep.json)
printf '%s\n' "$inventory" | "$tool" check-inventory /dev/stdin
printf '%s\n' "$inventory"
```

Exit `0` means the inventory was emitted or checked, not that every unknown was resolved. The example records a storage account and a vault; the inline module appears only in provisioning evidence.

With the same `fixture` and `tool` values, validate the source-only request and hash the emitted JSON, including its terminating newline:

```sh
source_inventory=$(cd "$fixture" && "$tool" inventory app.json)
printf '%s\n' "$source_inventory" | "$tool" check-inventory /dev/stdin
printf '%s\n' "$source_inventory" | sha256sum
```

The expected SHA-256 is `7b1516b65c2dc8ab379bde80bb339fc223290ab779196f4a071263742712202a`. This request records the same reviewed SDK calls and leaves resource types and resource API versions unknown.

The inventory command reports compiler failure without forwarding compiler text. To see the compiler's diagnostics for the same entry point, run the compiler directly from the app directory in the same isolated environment. Its stdout is ARM JSON; diagnostics appear on stderr.

```sh
(cd "$fixture" && BICEP_TELEMETRY_OPTOUT=1 bicep build main.bicep --stdout --no-restore)
```
