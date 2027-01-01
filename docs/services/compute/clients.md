# Tested clients

[Azure Compute](README.md) / Tested clients

The released client tests of Azure Compute, and how to run them again.

## Languages

| Language | Clients | Data | Run |
|---|---|---|---|
| Python | `azure-mgmt-compute` 38.2.0<br>`azure-mgmt-resource` 26.0.0<br>`azure-identity` 1.27.1<br>`msal` 1.40.0<br>`PyJWT` 2.15.1 | [suite.toml](../../../tests/acceptance/compute/suite.toml)<br>[tests.json](../../../tests/acceptance/compute/tests.json)<br>[pack.json](../../../tests/acceptance/compute/pack.json) | `cargo xtask acceptance-suite compute` |

`suite.toml` pins the client versions and lists the required cases, and the cases it excludes with the reason for each. `tests.json` names the test in [run.py](../../../tests/acceptance/compute/run.py) that runs each case. `pack.json` gives each case's starting state, action, and expected result. [cargo xtask acceptance-suite](../../xtask.md#cargo-xtask-acceptance-suite) runs the suite on Linux with Podman.

The Rust test [compute.rs](../../../crates/azure-double/tests/compute.rs) sends the same requests without a client.

## Runs against Azure

No run has compared these cases with Azure, so the suite has no recording such as `azure-exchanges.json`, and [Run acceptance suites against Azure](../../run-suites-against-azure.md) doesn't list it. [Differences from Azure](differences.md) cites the cases that `suite.toml` excludes, and each one is a candidate for a comparison.

## Cases by client

The generated matrix follows: each case of each released client, for readers and checks that want every case.

<!-- coverage-matrix:start -->
| Behavior | Status | Evidence or reason |
|---|---|---|
| `local-arm-sign-in` | Supported | Required. Acceptance: passed with azure-identity 1.27.1 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-mgmt-compute 38.2.0, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `local-tenant-endpoints` | Supported | Required. Acceptance: passed with msal 1.40.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-compute 38.2.0, azure-mgmt-resource 26.0.0. |
| `verify-local-arm-token` | Supported | Required. Acceptance: passed with PyJWT 2.15.1 on runner compute-sdk; suite dependencies: azure-identity 1.27.1, azure-mgmt-compute 38.2.0, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `offline-group-first` | Supported | Required. Acceptance: passed with azure-mgmt-resource 26.0.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-compute 38.2.0, msal 1.40.0. |
| `uniform-create-read-replace` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `group-pages` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `delete-and-confirm` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `flexible-local-boundary` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `subscription-pages` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `update-tags-and-capacity` | Supported | Required. Acceptance: passed with azure-mgmt-compute 38.2.0 on runner compute-sdk; suite dependencies: PyJWT 2.15.1, azure-identity 1.27.1, azure-mgmt-resource 26.0.0, msal 1.40.0. |
| `deleted-set-get` | Not implemented | Support only proven behavior: GET specifies default CloudError. The SDK maps any 404 to ResourceNotFoundError but cannot establish the post-delete status and service code. DELETE 204 describes another request. |
| `never-created` | Not implemented | Support only proven behavior: generic ARM errors and the SDK's 404 mapping do not settle the VMSS GET pair for a never-created set. Discovery found no matching recording. |
| `missing-parent` | Not implemented | Support only proven behavior: the proposed pair was observed for Key Vault. Compute's default CloudError and client mapping do not establish the VMSS PUT response or side effects. |
| `invalid-uniform-inputs` | Not implemented | Support only proven behavior: required location and https://learn.microsoft.com/en-us/azure/azure-resource-manager/management/resource-name-rules#microsoftcompute establish input restrictions, not the precise rejection or absence of writes for either input. |
| `version-omitted` | Not implemented | Support only proven behavior: api-version is required and the generated builder supplies it. Other ARM routes do not establish the VMSS response when it is absent. |
| `version-not-served` | Not implemented | Support only proven behavior: a version outside local coverage can be valid in Azure. Generic resource errors do not establish a VMSS rejection status and code. |
| `expired-local-bearer` | Not implemented | Support only proven behavior: the SDK maps 401 to ClientAuthenticationError. The expired-bearer recording concerns another ARM route and missing credentials are a separate condition. Neither establishes the VMSS status and code. |
| compute-claims-retry | Unsupported | Support only proven behavior: no scoped policy or documented trigger produces an insufficient_claims challenge on VMSS PUT, GET, List or DELETE. The client's conditional resend cannot be exercised by an ordinary bearer request. Sources: https://learn.microsoft.com/en-us/entra/identity-platform/claims-challenge; https://github.com/Azure/azure-sdk-for-python/blob/014fdea3cd4dcae6052019d6df55852b17e519c6/sdk/core/azure-core/azure/core/pipeline/policies/_authentication.py#L200-L225 |
| references-only | Unsupported | Fake only what tests need: acceptance or refusal based on a subnet that doesn't exist or a VM size not offered in the region depends on network inventory or regional availability outside this control plane. The model supports comparing the supplied references, not resolving them. Sources: https://github.com/Azure/azure-rest-api-specs/blob/3afe65f7239e0e1f26202c75d960266adddb1eeb/specification/compute/resource-manager/Microsoft.Compute/Compute/stable/2026-03-01/ComputeRP.json; https://learn.microsoft.com/en-us/azure/templates/microsoft.compute/virtualmachinescalesets |
| Run instances, verify infrastructure dependencies, use Flexible orchestration or manage capacity. | Unsupported | Fake only what tests need (P8) and Support only proven behavior (P3): retain references and capacity as configuration only. Report dependency-sensitive scenarios as unsupported; reject unsupported modes rather than implying deployment. Sources: https://learn.microsoft.com/en-us/azure/virtual-machine-scale-sets/virtual-machine-scale-sets-orchestration-modes; https://learn.microsoft.com/en-us/azure/templates/microsoft.compute/virtualmachinescalesets; docs/design/principles.md#p3-support-only-proven-behavior |
| `ResourceGroups_CreateOrUpdate` | Provided by [Azure Resource Manager](../arm/README.md) | Azure Resource Manager serves this operation; this service's build doesn't implement it. |
| `OpenID Connect discovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OAuth 2.0 client credentials token request` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `OpenID Connect v1.0 discovery` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
| `Fetch signing keys from the discovery document's jwks_uri` | Provided by [Microsoft Entra ID](../entra/README.md) | Microsoft Entra ID serves this operation; this service's build doesn't implement it. |
<!-- coverage-matrix:end -->
