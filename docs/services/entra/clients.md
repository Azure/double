# Tested clients

[Microsoft Entra ID authority](README.md) / Tested clients

The released client tests of the Microsoft Entra ID authority, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Microsoft.Identity.Web` 4.18.0<br>`Microsoft.Identity.Client` 4.90.1<br>`Azure.Identity` 1.21.0 | [ContosoExpensesTests.cs](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs)<br>[Certificates.cs](../../../tests/acceptance/key-vault/dotnet/Certificates.cs) | [Contoso Expenses tests](../../samples/contoso-dotnet.md)<br>`cargo xtask acceptance-suite key-vault` |
| Python | `msal` 1.40.0 | [suite.toml](../../../tests/acceptance/entra/suite.toml)<br>[pack.json](../../../tests/acceptance/entra/pack.json)<br>[tests.json](../../../tests/acceptance/entra/tests.json) | `cargo xtask acceptance-suite entra` |
| Azure CLI | `azure-cli` 2.94.1 | [cloud_register.rs](../../../crates/azure-double/tests/cloud_register.rs) | `cargo test`, command below |

The Azure CLI cases run with `cargo test --locked -p azure-double --features engine --test cloud_register -- --test-threads=1`.

The .NET browser runs use [Microsoft.Identity.Web 4.18.0](https://www.nuget.org/packages/Microsoft.Identity.Web/4.18.0) and [MSAL.NET 4.90.1](https://www.nuget.org/packages/Microsoft.Identity.Client/4.90.1) with a tenant-specific authority. The certificate client cases use `Azure.Identity` in the Key Vault suite, and check application sign-in separately from browser sign-in and authorization-code redemption.

To run the [MSAL for Python](https://learn.microsoft.com/en-us/entra/msal/python/) scripts, run [`cargo xtask acceptance-suite entra`](../../xtask.md#cargo-xtask-acceptance-suite). It runs each script against a new Azure Double in a container with only the loopback interface. `suite.toml` pins the client version and lists the required cases.

## Runs against Azure

No run has compared these cases with Microsoft Entra ID, so the suite has no recording, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [Differences from Azure](differences.md) cites Microsoft's documentation instead.

## Cases by client

The Rust fixtures exercise local endpoints. The browser runs check the [local shortcut](sign-in.md) and the application's return from sign-in. They don't test Microsoft Entra ID's sign-in page or Microsoft Graph access.

<!-- table:local-coverage:start -->
| Scenario | Summary | Status | Note | Details |
| --- | --- | --- | --- | --- |
| [Member selection](../../../samples/contoso-dotnet/tests/ContosoExpenses.Tests/ContosoExpensesTests.cs) with the released clients | Selecting a member signed in, and the application redeemed the code. | ✅ |  | [Details](clients.yaml#L35) |
| [Guest selection](https://learn.microsoft.com/en-us/entra/external-id/user-properties) with the released clients | Selecting a guest signed in, and an observer verified the IDs and issuers. | ✅ | run by hand | [Details](clients.yaml#L39) |
| [Guest account picker](../../../crates/azure-double/tests/entra_tenancy.rs) | HTTP tests check the picker, `client_info` and the inviting tenant's claims. | ✅ |  | [Details](clients.yaml#L44) |
| Unregistered redirect URI ([browser](../../../portal/tests/management/signin.test.mjs), [HTTP](../../../crates/azure-double/tests/entra_tenancy.rs)) | An unregistered `redirect_uri` gets HTTP 400 and never reaches the callback. | ✅ |  | [Details](clients.yaml#L48) |
| [Authorization errors](operations.md#authorization-errors) ([tenant](../../../crates/azure-double/tests/entra.rs), [aliases](../../../crates/azure-double/tests/entra_alias.rs)) | HTTP tests check that refusals reach registered callbacks only. | ✅ |  | [Details](clients.yaml#L52) |
| [Authorization error with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/authorize_error.py) | MSAL reads the callback error without requesting a token. | ✅ |  | [Details](clients.yaml#L56) |
| [Instance discovery with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/instance_discovery.py) | MSAL validated the authority through its discovery address. | ✅ |  | [Details](clients.yaml#L60) |
| [Voluntary ID token claims with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/voluntary_claims.py) | MSAL got tokens while requesting voluntary ID token claims. | ✅ |  | [Details](clients.yaml#L64) |
| [Sign-in to Azure Double's own cloud with released MSAL for Python 1.40.0](../../../tests/acceptance/entra/own_cloud_sign_in.py) | MSAL signed in and refreshed under `--addressing named`. | ✅ |  | [Details](clients.yaml#L68) |
| [v1.0 issuer and bare scope in both setups](../../../crates/azure-double/tests/addressing.rs) | HTTP tests check v1.0 tokens under the default cloud and Azure Double's own. | ✅ |  | [Details](clients.yaml#L72) |
| [Azure CLI 2.94.1 with `AZURE_CORE_INSTANCE_DISCOVERY=false`](../../../crates/azure-double/tests/cloud_register.rs) | The Azure CLI signs in with instance discovery turned off. | 🟡 | test setting | [Details](clients.yaml#L76) |
| MSAL for Python 1.40.0 (documented options), Azure Identity, MSAL.NET 4.93.0 | None can validate Azure Double's authority. | ❌ | client can't validate | [Details](clients.yaml#L81) |
| [Azure Identity for Python 1.27.1 with the printed settings](../../../crates/azure-double/tests/cloud_settings_python.rs) | The client can't validate the authority and lists nothing. | ❌ | client can't validate | [Details](clients.yaml#L87) |
| [Azure Identity for JavaScript 4.14.1 with the printed settings](../../../crates/azure-double/tests/cloud_settings_javascript.rs) | The client can't validate the authority and lists nothing. | ❌ | client can't validate | [Details](clients.yaml#L92) |
<!-- table:local-coverage:end -->

### Status labels

Each row's details in [clients.yaml](clients.yaml) say more about its status.

<!-- table:statuses:start -->
| Status | Meaning |
| --- | --- |
| ✅ | Works, and was tested. |
| 🟡 | Works, with the limit that the note names. |
| ❌ | Doesn't work with Azure Double. |
| open | Validation is open; its expected result isn't replaced with a guess. |
<!-- table:statuses:end -->

A note beside a status narrows it.

<!-- table:notes:start -->
| Note | Meaning |
| --- | --- |
| run by hand | A released-client run passed; CI doesn't run it. |
| client can't validate | The released client can't validate Azure Double's authority. |
| test setting | Passes only with a test-environment setting, outside the application's code. |
<!-- table:notes:end -->

### Not implemented

These scenarios retain open validation. Their expected results are not replaced with guessed behavior.

<!-- table:not-implemented:start -->
| Scenario | Summary | Status | Details |
| --- | --- | --- | --- |
| `common-and-organizations-issuer-validation` | No suite signs a member in at `common` or `organizations` with a released client. | open | [Details](clients.yaml#L100) |
| `native-client-certificate-compatibility` | Certificate authentication on refresh and RS256 acceptance are open. | open | [Details](clients.yaml#L104) |
| `refresh-id-token-format` | The refresh response and ID-token documentation conflict. | open | [Details](clients.yaml#L108) |
| `unknown-signing-key-refresh` | Recovery from an unknown signing key, and the rollover control, are open. | open | [Details](clients.yaml#L112) |
<!-- table:not-implemented:end -->

<!-- coverage-matrix:start -->
<!-- coverage-matrix:end -->
