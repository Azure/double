# Azure Storage

Run Microsoft's [Azurite emulator for Azure Storage](https://learn.microsoft.com/en-us/azure/storage/common/storage-use-azurite) with `azure-double azure-storage start`. This command runs Azurite separately from the listeners that `azure-double start` provides.

## Start Azurite

On a host with Podman and the Azure Double CLI on `PATH`, pull the pinned Azurite 3.38.0 image once. The pull needs access to Microsoft Container Registry. The start command uses only the local copy of that digest and fails if Podman can't find it.

```shell
podman pull mcr.microsoft.com/azure-storage/azurite@sha256:c26024d62bf4a5b88a40968afd217234c00e1fc9a4790dc6105d1ca7979f6eec
azure-double azure-storage start
```

Wait for Azurite to report that each service is listening. Use the host endpoints below from another terminal on the same machine. If another process uses one of the default ports, choose another port with the corresponding option and use it in the client endpoint too.

| Service | Default host endpoint | Port option |
|---|---|---|
| Blob Storage | `http://127.0.0.1:10000` | `--blob-port <port>` |
| Queue Storage | `http://127.0.0.1:10001` | `--queue-port <port>` |
| Table Storage | `http://127.0.0.1:10002` | `--table-port <port>` |

Azure Double uses Azurite's [documented container command](https://github.com/Azure/Azurite/blob/v3.38.0/README.md#run-azurite-v3-docker-image) with [in-memory storage](https://github.com/Azure/Azurite/blob/v3.38.0/README.md#use-in-memory-storage), [telemetry disabled](https://github.com/Azure/Azurite/blob/v3.38.0/README.md#disable-telemetry-collection), and [request access logs disabled](https://github.com/Azure/Azurite/blob/v3.38.0/README.md#access-log-configuration). Every host port binds to IPv4 loopback. Press Ctrl+C in the terminal running Azurite to stop it. Podman removes the container, and Azurite discards its test data.

Use only fictional test data. Follow Microsoft's [client configuration guide](https://learn.microsoft.com/en-us/azure/storage/common/storage-connect-azurite) and use the local endpoint for the service you test. If a local client sends an API version Azurite rejects, `--skip-api-version-check` passes Azurite's [documented option](https://github.com/Azure/Azurite/blob/v3.38.0/README.md#skip-api-version-check) to skip that validation. It doesn't add support for operations Azurite does not implement.
