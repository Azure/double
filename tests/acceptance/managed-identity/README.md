# Managed identity acceptance tests

These files are fixed operator inputs. A product build must not edit them.

The tests drive the released managed identity credentials against Azure Double's managed identity listener, unchanged and with no network:

- Azure.Identity 1.21.0 `ManagedIdentityCredential`, which calls MSAL.NET 4.93.0, and Azure.Security.KeyVault.Secrets 4.12.0 `SecretClient`.
- azure-identity 1.27.1 `ManagedIdentityCredential`, which calls msal 1.40.0.

They cover two token sources and one resource that accepts the tokens:

- The instance metadata service (IMDS) at `169.254.169.254` port 80, path `/metadata/identity/oauth2/token`, with `Metadata: true`. The acceptance check adds the address to the run's loopback interface, as its `addresses` field describes.
- The App Service endpoint `/MSI/token`, which the client finds through `IDENTITY_ENDPOINT` and authenticates with `X-IDENTITY-HEADER`, using the value in `IDENTITY_HEADER`. Azure Double serves it on the same listener as IMDS, so `IDENTITY_ENDPOINT` is `http://169.254.169.254/MSI/token`.
- Azure Double's Key Vault, at the vault `managed-identity` under the wildcard origin `https://*.vault.azure-double.localhost:0`, which accepts a token the system-assigned identity gets through IMDS. The Key Vault configuration's `vaultName`, `managed-identity`, takes the place of the `*`.

The suite requires a product that implements `PUT /api/management/managed-identity/configuration` and both token routes.

Each test sets up the product through the portal at `http://localhost:7400`, the port the acceptance check waits on:

1. It reads the sign-in authority's address and the vaults' DNS suffix from the `cloud` field of `GET /api/status`. The product starts with `--authority-port 0` and the Key Vault origin above, so it picks both ports when it starts. The sign-in authority serves plain HTTP; without a port or origin option, `start` serves it over HTTPS ([Choose the addressing](../../../docs/start-azure-double.md#choose-the-addressing)). The managed identity listener stays at `169.254.169.254` port 80, the address the released clients call.
2. It stops the service time at the UTC instant it reads from its own clock, to the millisecond, with `POST /api/management/time/stop` and `PUT /api/management/time`, so the product issues every token of the test at that instant.
3. It seeds its own tenant through the management API and assigns the host's identities with `PUT /api/management/managed-identity/configuration`.

It validates each token as the resource would. It checks the signature against the keys the sign-in authority publishes, the issuer, the audience, and the lifetime. It also checks that the token's `exp` is after the test's instant. Reading the authority's metadata over plain HTTP from loopback is for this emulator only.

## Files

- `tests.json` maps each case to its named tests. A case with no named test has no result, and the check fails it.
- `pack.json` lists the scenario cases the tests implement, in the factory's specification pack form.
- `suite.toml` describes the acceptance run: the product's arguments, the client images, the link-local address, the required cases, and the cases left out with the reason for each.
- `run_suite.py` is the runner the acceptance check starts in each client image, with `--client dotnet` or `--client python` and `--results <path>`. It runs each case's named tests for that client through the loop the acceptance suites share, [`suite_runner.py`](../shared/suite_runner.py), and writes the results. `test_run_suite.py` tests it with real child processes and no SDK or product: run `python3 tests/acceptance/managed-identity/test_run_suite.py -v` from the repository root.
- `dotnet/` holds the .NET test program. `--list` prints the test names. Running one test name prints `PASS <name>` when it passes. `--versions <package>...` prints the version of each package the program ships. `dotnet/packages.lock.json` pins every package it restores.
- `dotnet/Azure.cs` and `python/run_azure.py` run the same tests on an Azure virtual machine and in an App Service app, as [Run the suite against Azure](#run-the-suite-against-azure) describes. `python/test_run_azure.py` tests what the Python report holds.
- `python/run.py` is the Python test program, with the same arguments except `--versions`. `python/requirements-lock.txt` pins every package it installs by hash.
- `Product.Containerfile` packages an `azure-double` executable built for Azure Linux 4, placed at the root of the build context. While the image builds, it creates the product's installation root in a fixed state folder and exports the root certificate to `/acceptance/product-root.pem`.
- `Client.Containerfile` and `Python.Containerfile` build the two client images. Each reads its package feed while it builds, from a lock file, and then runs with no network. `Client.Containerfile` also copies the product's root certificate from the product image, so build the product image first, pass it with `--build-arg PRODUCT_IMAGE=<product image>`, and rebuild the .NET client image after every product build.

The runner gives a case the outcome `passed` only when each of its named tests exits 0 and prints its pass line. Any other end, including a test that runs past 300 seconds or a call that gets no answer, gives the case the outcome `failed`, with the reason and the end of each test's output as its detail. A case without a named test for either client has no result, and the check reports it. Against the acceptance check's control product, which closes every connection, each case records a failure, as a control run requires.

## Run the suite

Run [`cargo xtask acceptance-suite managed-identity`](../../../docs/xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman. It builds the tools image, the product image and both client images, building the .NET client image from the product image, and runs the [acceptance check](../../../factory/checks/acceptance/README.md#syntax) with its control run on a copy of `suite.toml` that holds their IDs.

The suite adds a link-local address, so the check runs its tools image with `NET_ADMIN` only when `ACCEPTANCE_TOOLS_IMAGE` approves that image by name and digest, as [Link-local addresses](../../../factory/checks/acceptance/README.md#link-local-addresses) describes. The task approves the tools image it just built, so running it approves the tools image built from this checkout.

## Run the suite against Azure

Run the IMDS cases on a temporary virtual machine in Azure, and the App Service cases in a temporary App Service app, with [`cargo xtask acceptance-suite managed-identity --azure <subscription> --test-tenant <tenant-id>`](../../../docs/run-suites-against-azure.md). The .NET program runs against Azure when you start it with `--results <path>`, and the Python cases run against Azure with `run_azure.py --results <path>`. Each program needs these environment variables:

| Variable | Value |
| --- | --- |
| `MANAGED_IDENTITY_AZURE_TENANT` | The tenant's ID |
| `MANAGED_IDENTITY_AZURE_VAULT` | The address of a key vault whose secrets the system-assigned identity can read and set |
| `MANAGED_IDENTITY_AZURE_SYSTEM_OBJECT`, `MANAGED_IDENTITY_AZURE_SYSTEM_CLIENT` | The object ID and client ID of the machine's system-assigned identity |
| `MANAGED_IDENTITY_AZURE_USER_OBJECT`, `MANAGED_IDENTITY_AZURE_USER_CLIENT` | The object ID and client ID of its user-assigned identity |
| `MANAGED_IDENTITY_AZURE_APP_OBJECT`, `MANAGED_IDENTITY_AZURE_APP_CLIENT` | The object ID and client ID of the app's system-assigned identity |

App Service sets `IDENTITY_ENDPOINT` and `IDENTITY_HEADER` in the app. A program that finds `IDENTITY_ENDPOINT` runs the App Service cases, and otherwise it runs the IMDS cases.

A run against Azure differs from a run against Azure Double in these ways:

- The tokens' instant is the clock of the machine or app, because nothing can stop Azure's time.
- Azure has no request log to read, so the test program records the requests that the released client sends. The .NET program reads .NET's own diagnostic events, and the Python program reads the log of `urllib3`. A record leaves out the value of `client_id`. The check that the identity header caused a refusal needs the request log, so it runs only against Azure Double.
- The App Service endpoint has the address that Azure gives the app, with the path `/msi/token`.
- The Key Vault case first waits until the vault accepts the identity's token, because a new role takes a while to work.
- The expected `aud` claim is Key Vault's application ID, `cfa8b339-82a2-471a-a3c9-0fc0be7a4093`, which Azure sends. Azure Double sends the resource URI. The [access token claims reference](https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference) says that the audience of a v1.0 token can be the client ID or the resource URI used in the request.
- The Python cases report the status of each response without an error code, because the log of `urllib3` has no response bodies.

The tables in [`Azure.cs`](dotnet/Azure.cs) and [`run_azure.py`](python/run_azure.py) name the tests of each case, and where it runs.

Two checks need neither Azure nor Azure Double. `ManagedIdentityAcceptance.dll test_azure_report`, in the built .NET client image, checks what the .NET report holds, that the client can still read a recorded error, and that the machine and the app each run their own cases with their own identity. `test_run_azure.py -v`, with the Python client image's Python, checks the same for the Python cases.

## Cases

| Case | Client | Test |
| --- | --- | --- |
| IMDS, system-assigned identity | .NET | `test_imds_system_assigned` |
| IMDS, user-assigned identity by client ID | .NET | `test_imds_user_assigned_client_id` |
| IMDS, a client ID that names no assigned identity | .NET | `test_imds_unmatched_client_id` |
| IMDS, a host with no assigned identity | .NET | `test_imds_without_assignment` |
| App Service, system-assigned identity | .NET | `test_app_service_system_assigned` |
| App Service, wrong identity header | .NET | `test_app_service_wrong_header` |
| A token from IMDS is accepted by Key Vault | .NET | `test_imds_token_accepted_by_key_vault` |
| IMDS, system-assigned identity | Python | `test_python_imds_system_assigned` |
| IMDS, user-assigned identity by client ID | Python | `test_python_imds_user_assigned_client_id` |
| IMDS, a client ID that names no assigned identity | Python | `test_python_imds_unmatched_client_id` |
| IMDS, a host with no assigned identity | Python | `test_python_imds_without_assignment` |
| App Service, system-assigned identity | Python | `test_python_app_service_system_assigned` |
| App Service, wrong identity header | Python | `test_python_app_service_wrong_header` |

The Key Vault case keeps the client's default challenge resource verification: the vault host ends with `.vault.azure-double.localhost`, the host of the resource `https://vault.azure-double.localhost:<port>` that Key Vault's challenge names for every vault under the wildcard origin, with the port the product picked. Its transport trusts only the product's installation root and connects `.localhost` names to the loopback address, as the Key Vault acceptance tests do.

The cases where no identity matches have not run against Azure. They check for `400` and the client's error, not the body. Azure Double answers `invalid_request` with `Identity not found`, which an [Azure SDK issue](https://github.com/Azure/azure-sdk-for-net/issues/46308) records from IMDS for an identity it didn't find. Neither that report nor Microsoft's documentation establishes what a host with no identity assigned answers; [an open issue](https://github.com/Azure/double/issues/1321) tracks the check. A run against Azure reports the cases for a host with no assigned identity as skipped, because the run's virtual machine has assigned identities.

`suite.toml` lists the cases this suite leaves out and why, such as selecting a user-assigned identity by object ID or resource ID.

## Sources

- Use managed identities on a virtual machine to acquire an access token: https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token
- Azure Instance Metadata Service: https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service
- Managed identities for App Service, REST endpoint reference: https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference
- Access token claims: https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens
