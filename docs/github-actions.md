# Run Azure Double in GitHub Actions

The repository is a [GitHub Action](https://docs.github.com/en/actions) that starts Azure Double in a job, waits until it is ready, and makes later steps trust its certificate. It runs on x86-64 and arm64 Ubuntu runners that have [Podman](https://podman.io/), such as those that GitHub hosts.

```yaml
steps:
  - uses: Azure/double@main
  - run: curl -sS http://127.0.0.1:7400/api/status
```

`@main` takes the newest version of the action. To keep the action unchanged between runs, name a full commit SHA in its place.

## Choose the Azure Double Version

The action runs one release image, which the `image` default in [action.yml](../action.yml) pins by digest, so a new release doesn't change a job until the action changes. To run another [release](releases.md), give the `image` input its tag and digest. The input also takes an image that an earlier step built:

```yaml
- uses: Azure/double@main
  with:
    image: localhost/azure-double:dev
```

## Use the Services

Later steps reach the services at the addresses in the table. Each address is also an output of the step.

| Output | Value |
|---|---|
| `portal-url` | `http://127.0.0.1:7400/` |
| `resource-manager-url` | `https://localhost:7401/` |
| `authority-url` | `https://localhost:7402` |
| `graph-url` | `https://localhost:7403/` |
| `key-vault-url` | `https://localhost:7404` |
| `certificate` | The path of the root certificate |
| `container-id` | The ID of the container that the step created |

The container is named `azure-double`, so `podman exec azure-double azure-double` runs the [management commands](management.md). To sign in with the [Azure CLI](https://learn.microsoft.com/en-us/cli/azure/), import a tenant and register the cloud:

```yaml
- uses: Azure/double@main
- env:
    AZURE_CORE_INSTANCE_DISCOVERY: 'false'
    AZURE_CONFIG_DIR: ${{ runner.temp }}/azure-cli
  run: |
    podman exec azure-double azure-double init --directory /tmp/seed
    podman exec azure-double azure-double tenant import --document /tmp/seed/tenant.json
    az cloud register --name AzureDouble --endpoint-resource-manager https://localhost:7401/ --endpoint-active-directory https://localhost:7402 --endpoint-active-directory-resource-id https://management.core.windows.net/ --endpoint-microsoft-graph-resource-id https://localhost:7403/ --skip-endpoint-discovery
    az cloud set --name AzureDouble
    az login --service-principal --username 33333333-3333-4333-8333-333333333333 --password not-a-real-secret --tenant 11111111-1111-4111-8111-111111111111 --output none
    az account list --output table
```

`AZURE_CORE_INSTANCE_DISCOVERY=false` also turns off authority validation in the Azure CLI (see [Instance discovery](services/entra/README.md#instance-discovery)), so the action doesn't set it for the job. Every later step that runs `az` against Azure Double needs it, and needs the same `AZURE_CONFIG_DIR`, which holds the sign-in:

```yaml
- env:
    AZURE_CORE_INSTANCE_DISCOVERY: 'false'
    AZURE_CONFIG_DIR: ${{ runner.temp }}/azure-cli
  run: az group list --output table
```

## Certificate Variables

The action sets three variables for the rest of the job. It changes no trust store.

| Variable | Value | Read by |
|---|---|---|
| `SSL_CERT_FILE` | A bundle with the runner's public certificate authorities and the Azure Double root | curl, and OpenSSL programs such as Python and [.NET](https://learn.microsoft.com/en-us/dotnet/) on Linux |
| `REQUESTS_CA_BUNDLE` | The same bundle | The Azure CLI and Python's requests |
| `NODE_EXTRA_CA_CERTS` | The root certificate | Node.js |

The action doesn't add its root to certificate files that the job already uses. When the job sets any of these three variables, `SSL_CERT_DIR`, or `CURL_CA_BUNDLE`, the step stops before it creates a container, and the error gives the variable. An empty value counts as not set.

A job that needs its own certificate variables must set up its clients itself. Set each of these variables that the job uses to `''` in the `env` of the step that starts Azure Double. In later steps, point the variables at the job's certificates together with the root certificate from the `certificate` output. Without that, later steps get the action's values for the three variables in the table, and keep the job's values for `SSL_CERT_DIR` and `CURL_CA_BUNDLE`, which don't include the Azure Double root.

Java reads its own keystore, so import the file at the `certificate` output's path with `keytool`.

## When It Fails

The step fails when Azure Double isn't ready after about a minute. An image that exits at once also fails only then. To wait for a shorter or longer time, set the `timeout` input to a whole number of seconds, at least 1. The step prints the container's log and removes the container. It removes only a container that it created.

The start also fails when a container named `azure-double` already exists, or when another process or container uses a port from 7400 to 7404. A failed step leaves no container to remove.

## Start It Twice in One Job

Remove the first container before the second start. The first start sets the certificate variables for the rest of the job, so set them to `''` for the second one:

```yaml
- uses: Azure/double@main
- run: podman rm --force azure-double
- uses: Azure/double@main
  env:
    SSL_CERT_FILE: ''
    REQUESTS_CA_BUNDLE: ''
    NODE_EXTRA_CA_CERTS: ''
```

Later steps then use the certificate of the second container.

## Remove Azure Double

A self-hosted runner outlives the job, so remove the container at the end of the job. Remove it by the ID that the step returns, not by name. After a failed start, the name `azure-double` can belong to a container that another job created:

```yaml
- uses: Azure/double@main
  id: double
- run: curl -sS http://127.0.0.1:7400/api/status
- if: always() && steps.double.outputs.container-id
  env:
    CONTAINER: ${{ steps.double.outputs.container-id }}
  run: podman rm --force --ignore "$CONTAINER"
```

A job canceled while the step starts Azure Double can leave the container without returning its ID. When no other job on the runner uses a container named `azure-double`, remove it with `podman rm --force azure-double`.
