# Coverage

[Azure App Configuration](README.md) / Coverage

Every operation of each Azure App Configuration interface, in the order of [Operations](operations.md). `cargo xtask coverage` generates the data plane table from the specification that the `app-configuration` entry of the [service registry](../services.yaml) pins. The table leaves out the App Configuration resource provider, which has no pinned specification, and the [Microsoft Entra ID](../entra/README.md) sign-in requests.

<!-- operations:start -->
Azure Double implements 7 of 21 operations of Azure App Configuration 2026-04-01, from [azure-rest-api-specs at 609f05e](https://github.com/Azure/azure-rest-api-specs/tree/609f05e331fd1b5b71ed2c476f0d356d25053c9a). More APIs have no pinned specification and aren't counted: App Configuration resource provider.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

7 of 21 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/app_configuration.rs "filters_follow_the_documented_wildcards_and_refuse_the_rest") | [GetKeyValues](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L208)<br>`GET /kv` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") | [GetKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L601)<br>`GET /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") | [PutKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L790)<br>`PUT /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") | [DeleteKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L895)<br>`DELETE /kv/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") | [PutLock](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1360)<br>`PUT /locks/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_condition_names_a_key_value_only_by_its_whole_etag") | [DeleteLock](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1448)<br>`DELETE /locks/{key}` |
| [✅](../../../crates/azure-double/tests/app_configuration.rs "a_description_is_kept_by_reads_locks_and_revisions") | [GetRevisions](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1579)<br>`GET /revisions` |
| ❌ | [GetKeys](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L65)<br>`GET /keys` |
| ❌ | [CheckKeys](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L140)<br>`HEAD /keys` |
| ❌ | [CheckKeyValues](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L408)<br>`HEAD /kv` |
| ❌ | [CheckKeyValue](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L984)<br>`HEAD /kv/{key}` |
| ❌ | [GetLabels](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1162)<br>`GET /labels` |
| ❌ | [CheckLabels](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1266)<br>`HEAD /labels` |
| ❌ | [GetOperationDetails](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1538)<br>`GET /operations` |
| ❌ | [CheckRevisions](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1753)<br>`HEAD /revisions` |
| ❌ | [GetSnapshots](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L1917)<br>`GET /snapshots` |
| ❌ | [CheckSnapshots](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2119)<br>`HEAD /snapshots` |
| ❌ | [GetSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2172)<br>`GET /snapshots/{name}` |
| ❌ | [CreateSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2360)<br>`PUT /snapshots/{name}` |
| ❌ | [UpdateSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2443)<br>`PATCH /snapshots/{name}` |
| ❌ | [CheckSnapshot](https://github.com/Azure/azure-rest-api-specs/blob/609f05e331fd1b5b71ed2c476f0d356d25053c9a/specification/appconfiguration/data-plane/AppConfiguration/stable/2026-04-01/appconfiguration.json#L2542)<br>`HEAD /snapshots/{name}` |
<!-- operations:end -->
