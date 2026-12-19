# Client endpoint probes

These probes run released, unmodified Azure clients against plain-HTTP endpoints and check each outcome against [cases.json](cases.json). The [client endpoint probes page](../../../docs/client-endpoints.md) has the results, the source of each client check, and how to run and update the suite.

Run the suite from the repository root. The [cargo xtask client-endpoints](../../../docs/xtask.md#cargo-xtask-client-endpoints) development task builds the images, starts the pod, runs the boundary check and the probes, and compares the results with `cases.json`:

```sh
cargo xtask client-endpoints
```

| Path | Contents |
|---|---|
| [cases.json](cases.json) | The expected outcome of every probe, the fixture identifiers, and the expected client versions |
| [python](python) | The Python probes, the plain-HTTP stand-in, and the recorded cloud metadata document |
| [dotnet](dotnet) | The .NET probes and their locked package list |
| [azure-cli](azure-cli) | The Azure CLI probes, which run in the released Azure CLI image |
