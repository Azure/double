# Tested clients

[Managed Identities for Azure Resources](README.md) / Tested clients

The released managed identity clients of the acceptance suite, and how to run their tests again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Identity` 1.21.0<br>`Microsoft.Identity.Client` 4.93.0<br>`Azure.Security.KeyVault.Secrets` 4.12.0 | [suite.toml](../../../tests/acceptance/managed-identity/suite.toml)<br>[tests.json](../../../tests/acceptance/managed-identity/tests.json)<br>[pack.json](../../../tests/acceptance/managed-identity/pack.json) | `cargo xtask acceptance-suite managed-identity` |
| Python | `azure-identity` 1.27.1<br>`msal` 1.40.0 | [suite.toml](../../../tests/acceptance/managed-identity/suite.toml)<br>[tests.json](../../../tests/acceptance/managed-identity/tests.json)<br>[pack.json](../../../tests/acceptance/managed-identity/pack.json) | `cargo xtask acceptance-suite managed-identity` |

`suite.toml` pins the client versions and lists the required cases and the cases it leaves out with the reason for each. `tests.json` names the tests that run each case, and `pack.json` gives each case's expected result. The [suite README](../../../tests/acceptance/managed-identity/README.md) describes the token scenarios.

The suite needs a product that issues tokens, so it can't pass against the installed `azure-double` executable: each test's setup gets `404` before a client requests a token.

The [listener tests](../../../crates/azure-double/tests/managed_identity.rs) check the `400`, `403`, and `501` answers of the `azure-double` executable with direct HTTP requests, including an App Service request without `X-IDENTITY-HEADER`. Run them with `cargo test --locked -p azure-double --test main managed_identity::`.

The [client endpoint probes](../../client-endpoints.md#run-the-probes) use a stand-in, not the `azure-double` executable, and their IMDS cases use an endpoint override instead of the fixed IMDS address.

## Runs against Azure

`cargo xtask acceptance-suite managed-identity --azure <subscription> --test-tenant <tenant-id>` runs the IMDS cases on a temporary virtual machine and the App Service cases in a temporary App Service app, as [Run the suite against Azure](../../../tests/acceptance/managed-identity/README.md#run-the-suite-against-azure) describes. The suite keeps no recording, and [Compared suites](../../run-suites-against-azure.md#compared-suites) lists it as an exception.

In App Service, `Azure.Identity` 1.21.0 with MSAL.NET 4.93.0 and `azure-identity` 1.27.1 with MSAL Python 1.40.0 got `403` for a wrong `X-IDENTITY-HEADER`. App Service on Linux in West US 3 answered with an empty body.

## Cases by client

The generated matrix follows: each case of each released client, for readers and checks that want every case.

<!-- coverage-matrix:start -->
<!-- coverage-matrix:end -->
