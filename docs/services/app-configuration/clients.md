# Tested clients

[Azure App Configuration](README.md) / Tested clients

The released client tests of Azure App Configuration, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.Data.AppConfiguration` 1.11.2<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/app-configuration/suite.toml)<br>[pack.json](../../../tests/acceptance/app-configuration/pack.json)<br>[AppConfigurationAcceptance.csproj](../../../tests/acceptance/app-configuration/dotnet/AppConfigurationAcceptance.csproj) | `cargo xtask acceptance-suite app-configuration` |
| Java | `azure-data-appconfiguration` 1.12.2 | [suite.toml](../../../tests/acceptance/app-configuration/suite.toml)<br>[pack.json](../../../tests/acceptance/app-configuration/pack.json) | `cargo xtask acceptance-suite app-configuration` |

`suite.toml` pins the client versions and lists the required cases, and the .NET project file pins `Azure.Identity`. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs both clients on x86_64 Linux with rootless Podman, offline, against the opt-in listener. Rust request tests in [app_configuration.rs](../../../crates/azure-double/tests/app_configuration.rs) and [app_configuration_access.rs](../../../crates/azure-double/tests/app_configuration_access.rs) cover the same operations without a client.

- The Microsoft Entra cases turn off the credential's authority validation in the test's own code, because the suite runs offline and `Azure.Identity` can't validate the local authority. They show how the store treats a token, not that an unchanged application can sign in.
- The Java case, `appconfig-dot-keys`, exists because the .NET client removes a `.` or `..` key from the URL before it sends the request, and the Java client sends it as it is. The Java release has no option for `2026-04-01`, so the case sets `api-version` with a pipeline policy.
- No case asserts that the other services keep working while this listener runs, because the released client reaches only App Configuration operations. The other services' own acceptance suites check them.

## Runs against Azure

No run has compared these cases with an Azure store, so the suite has no recording such as `azure-exchanges.json`, and [Run suites against Azure](../../run-suites-against-azure.md) doesn't list it. [#1117](https://github.com/Azure/double/issues/1117) tracks checking its answers, and [Differences from Azure](differences.md) cites Microsoft's documentation instead.

## Cases by client

The matrix lists each scenario the acceptance suite runs with the released client, what the emulator leaves out, and the operations the Microsoft Entra emulation serves.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `appconfig-set-and-get-setting-metadata` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-same-key-different-labels` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-add-if-absent` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-update-if-match` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-read-if-changed` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-list-filters-pages-select` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-delete-then-not-found` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-read-only-lock` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-list-revisions` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-typed-settings` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-hmac-wrong-secret` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-token-flow` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-token-rejected` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-without-role` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-as-reader` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-role-through-group` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-entra-write-from-another-tenant` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-page-of-another-store` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-weak-etag` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-quoted-wildcard` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-whole-etag` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-lock-before-condition` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-invalid-key` | Supported | Required. Acceptance: passed with Azure.Data.AppConfiguration 1.11.2 on runner dotnet-app-configuration. [Details](#coverage-details) |
| `appconfig-dot-keys` | Supported | Required. Acceptance: passed with azure-data-appconfiguration 1.12.2 on runner java-app-configuration. [Details](#coverage-details) |
| opt-in-listener | Unsupported | No scenario asserts that the other services keep working while this listener runs, because the released client reaches only App Configuration operations. The other services' own acceptance suites check them. Every scenario here runs against the opt-in listener. Sources: https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json; https://github.com/Azure/azure-sdk-for-net/blob/92c506049feaca60c6700b5f6cab6d46f79974f2/sdk/appconfiguration/Azure.Data.AppConfiguration/src/Generated/ConfigurationClient.RestClient.cs |
| bearer-token-after-claims-challenge | Unsupported | The client resends with a new token only after a 401 whose Bearer challenge has error="insufficient_claims" and base64 claims. App Configuration's documented 401s carry only error="invalid_token", so the store never sends the challenge that starts this exchange. Sources: https://github.com/Azure/azure-sdk-for-net/blob/8523f10892616eea21961bae699420ddd2366b6a/sdk/core/Azure.Core/src/Pipeline/BearerTokenAuthenticationPolicy.cs#L151-L187; https://learn.microsoft.com/en-us/azure/azure-app-configuration/rest-api-authentication-azure-ad |
| A user works with snapshots, the labels list, configuration stores in Azure Resource Manager, replicas, private endpoints, or the configuration provider's refresh loop. | Unsupported | The listener serves key-values, locks, and revisions. It answers 501 to the specification's other operations, and Resource Manager serves no configuration stores. Sources: https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json; docs/design/principles.md |
| `Token` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OpenIdConfiguration` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `InstanceDiscovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->

### Coverage details

| Behavior | Operations | Sign-in |
|---|---|---|
| `appconfig-set-and-get-setting-metadata` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-same-key-different-labels` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-add-if-absent` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-update-if-match` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-read-if-changed` | GetKeyValue<br>PutKeyValue | Connection string |
| `appconfig-list-filters-pages-select` | GetKeyValues | Connection string |
| `appconfig-delete-then-not-found` | DeleteKeyValue<br>GetKeyValue | Connection string |
| `appconfig-read-only-lock` | PutLock<br>DeleteLock<br>PutKeyValue | Connection string |
| `appconfig-list-revisions` | GetRevisions<br>PutKeyValue | Connection string |
| `appconfig-typed-settings` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-hmac-wrong-secret` | GetKeyValue | Connection string |
| `appconfig-entra-token-flow` | All seven key-value<br>lock<br>and revision operations | Microsoft Entra token |
| `appconfig-entra-token-rejected` | GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-without-role` | PutKeyValue<br>PutLock<br>DeleteKeyValue<br>GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-as-reader` | PutKeyValue<br>PutLock<br>DeleteKeyValue<br>GetKeyValue | Microsoft Entra token |
| `appconfig-entra-role-through-group` | PutKeyValue<br>PutLock<br>DeleteKeyValue<br>GetKeyValue | Microsoft Entra token |
| `appconfig-entra-write-from-another-tenant` | PutKeyValue<br>PutLock<br>DeleteKeyValue<br>GetKeyValue | Microsoft Entra token |
| `appconfig-page-of-another-store` | GetKeyValues | Connection string |
| `appconfig-weak-etag` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-quoted-wildcard` | PutKeyValue<br>GetKeyValue<br>DeleteKeyValue<br>PutLock<br>DeleteLock | Connection string |
| `appconfig-whole-etag` | PutKeyValue<br>GetKeyValue | Connection string |
| `appconfig-lock-before-condition` | PutLock<br>PutKeyValue<br>DeleteKeyValue<br>GetKeyValue | Connection string |
| `appconfig-invalid-key` | PutKeyValue<br>GetKeyValues | Connection string |
| `appconfig-dot-keys` | PutKeyValue<br>GetKeyValues | Connection string |
