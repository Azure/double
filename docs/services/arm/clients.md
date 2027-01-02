# Tested clients

[Azure Resource Manager](README.md) / Tested clients

The released client tests of Azure Resource Manager, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| .NET | `Azure.ResourceManager.Resources.Deployments` 1.1.0<br>`Azure.ResourceManager.KeyVault` 1.5.0<br>`Azure.ResourceManager` 1.14.0<br>`Azure.Identity` 1.21.0 | [suite.toml](../../../tests/acceptance/arm/deployments/suite.toml)<br>[pack.json](../../../tests/acceptance/arm/deployments/pack.json) | `cargo xtask acceptance-suite arm/deployments` |
| Python | `azure-mgmt-resource-subscriptions` 1.0.0 | [suite.toml](../../../tests/acceptance/arm/suite.toml)<br>[pack.json](../../../tests/acceptance/arm/pack.json)<br>[tests.json](../../../tests/acceptance/arm/tests.json) | `cargo xtask acceptance-suite arm` |
| Azure CLI | Azure CLI 2.94.1 | [suite.toml](../../../tests/acceptance/arm/suite.toml)<br>[pack.json](../../../tests/acceptance/arm/pack.json)<br>[tests.json](../../../tests/acceptance/arm/tests.json) | `cargo xtask acceptance-suite arm` |

Each `suite.toml` pins the client versions and lists the required cases. The `arm` suite covers the location list and excludes the cases no source settles, and the `arm/deployments` suite covers template deployments. `pack.json` gives each case's starting state, action, expected result, and comparison rules. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the clients on Linux with Podman, offline.

The .NET package asks for `api-version` `2026-06-01` by default, which Azure Double doesn't serve. Call `SetApiVersion(ArmDeploymentResource.ResourceType, "2025-04-01")` on its `ArmClientOptions`. `Azure.ResourceManager.Resources` 1.12.0 marks its own deployment calls as obsolete and [can't read a finished deployment](https://github.com/Azure/azure-sdk-for-net/issues/62911), so use `Azure.ResourceManager.Resources.Deployments`.

The Azure CLI signs in with authority validation turned off, in the test's own code, as [Connect a client](connect.md#azure-cli) says. Other scripts run released clients outside the suite, and Rust request tests in [crates/azure-double/tests](../../../crates/azure-double/tests) cover the operations without a client.

| Script | Client | What it checks |
|---|---|---|
| [cloud_registration.py](../../../tests/acceptance/arm/cloud_registration.py) | Azure CLI 2.94.1 | Registers the cloud through discovery and lists the two clouds |
| [resource_group_versions.py](../../../tests/acceptance/arm/resource_group_versions.py) | `azure-mgmt-resource` 23.1.1, 24.0.0, or 26.0.0 | Manages groups at each release's default API version |
| [resource_group_delete.py](../../../tests/acceptance/arm/resource_group_delete.py) | Azure CLI 2.94.1 | Deletes a group and follows the delete's poll |

## Runs against Azure

No recorded run compares the suite with Azure. [Run suites against Azure](../../run-suites-against-azure.md) says how to record one.

## Cases by client

The matrix lists each acceptance scenario of the location list and of template deployments, with its result against the released clients, and what the location list leaves out.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `cli-list-locations` | Supported | Required. Acceptance: passed with azure-cli 2.94.1 on runner azure-cli. |
| `sdk-list-locations-reads-zone-mapping` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-list-every-public-region` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-zone-mappings-one-to-one` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-region-without-zones-omits-mappings` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `sdk-zone-order-stable-across-restarts` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-two-fixed-subscriptions-differ` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-subscriptions-may-share-zone-order` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-shared-location-data` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. |
| `cli-extended-locations-flag` | Supported | Required. Acceptance: passed with azure-cli 2.94.1 on runner azure-cli. [Details](#coverage-details) |
| `sdk-extended-locations-flag` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-unknown-subscription` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-other-tenant-subscription` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-missing-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-invalid-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-expired-token` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-missing-api-version` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `sdk-unsupported-api-version` | Supported | Required. Acceptance: passed with azure-mgmt-resource-subscriptions 1.0.0 on runner python-sdk. [Details](#coverage-details) |
| `preview-regions-count-as-public` | Not implemented | No source settles this behavior. The regions page marks southeastasia3 and saudiarabiaeast as preview, and the newest recording lists only the first. No source says whether a preview region counts as public. Azure Double serves the recorded list, with southeastasia3 and without saudiarabiaeast, and no acceptance test checks either region. |
| `paired-region-outside-list` | Not implemented | The recording pairs swedencentral and taiwannorth with regions that the regions page names only as pairs, swedensouth and taiwannorthwest. Azure Double removes those pairs and returns an empty pairedRegion, and no acceptance test checks those two values. |
| `extended-locations-omit-edge-zones` | Not implemented | No source settles this behavior. The published example and a recording both show EdgeZone entries when includeExtendedLocations is true, so no source supports a list that stays the same. Azure Double returns no EdgeZone entry and the documentation says so. The acceptance tests compare Region entries only. |
| sdk-bearer-token-after-claims-challenge | Unsupported | The SDK sends this form only after a 401 whose Bearer challenge has error="insufficient_claims" and a claims parameter. The 401 answers, the same as Subscriptions - Get's, carry an authorization_uri challenge instead, and no source read shows this operation issuing a claims challenge. Azure Double never issues one, so the client never sends the form. Sources: docs/services/arm/README.md; https://github.com/Azure/azure-sdk-for-python/blob/2f5abd5a91e8d924f1085c2b69d5301399df4268/sdk/core/azure-core/azure/core/pipeline/policies/_authentication.py#L227-L251 |
| A user sets, shows, or deletes a subscription's zone mapping, or compares subscriptions with Check Zone Peers. | Unsupported | Azure Double doesn't set, show, or delete a zone mapping, or answer Check Zone Peers ([Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need)). A test picks a zone order by choosing the subscription ID. Sources: https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview; docs/services/specs.json |
| A user deploys a zonal resource or calls a regional endpoint. | Unsupported | Azure Double has neither ([Fake only what tests need](../../design/principles.md#p8-fake-only-what-tests-need)). The mappings can be read but have no effect on a resource. Sources: https://learn.microsoft.com/en-us/azure/reliability/availability-zones-overview |
| `none: OpenID Connect discovery document` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `none: OAuth 2.0 token endpoint` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `rg-create-at-override-version` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-create-succeeds` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `vault-read-back-after-deployment` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-get-by-name` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-get-not-found` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-list-by-resource-group` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-validate-succeeds` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `validate-creates-no-vault` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-redeploy-same-template` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `incremental-keeps-other-vault` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-template-syntax-error` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-validate-syntax-error` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-missing-required-parameter` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-missing-resource-group` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-unsupported-type` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-unsupported-function` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `refused-templates-create-no-vault` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-bearer-token` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `deployment-bearer-token-no-vault` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
| `uniquestring-matches-azure` | Supported | Required. Acceptance: passed with Azure.ResourceManager.Resources.Deployments 1.1.0 on runner dotnet-deployments. |
<!-- coverage-matrix:end -->

### Coverage details

The table gives the acceptance test behind a row and the limit of what the test shows. No Microsoft page or recording shows a refusal of this operation, so the refusal tests compare the location list with the [subscription read](operations.md#read-a-subscription).

| Behavior | Test file | Test name | Note |
| --- | --- | --- | --- |
| `sdk-zone-order-stable-across-restarts` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_zone_order_survives_a_restart` | The order is Azure Double's own; Azure publishes none. |
| `sdk-two-fixed-subscriptions-differ` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_two_fixed_subscriptions_differ` | Two IDs that end in `1` and `2` get different orders. |
| `sdk-subscriptions-may-share-zone-order` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_subscriptions_can_share_a_zone_order` | Three zones have six orders, so subscriptions can share one. |
| `cli-extended-locations-flag` | [CLI](../../../tests/acceptance/arm/list_locations_cli.py) | `cli_extended_locations_flag_keeps_regions` | Compares `Region` entries only. |
| `sdk-extended-locations-flag` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_extended_locations_flag_keeps_regions` | Compares `Region` entries only. |
| `sdk-unknown-subscription` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_unknown_subscription_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-other-tenant-subscription` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_other_tenant_subscription_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-missing-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_missing_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-invalid-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_invalid_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-expired-token` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_expired_token_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-missing-api-version` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_missing_api_version_matches_get` | Compared with the subscription read, not with Azure. |
| `sdk-unsupported-api-version` | [SDK](../../../tests/acceptance/arm/list_locations_sdk.py) | `sdk_unsupported_api_version_matches_get` | The location list supports only `2022-12-01`. |
