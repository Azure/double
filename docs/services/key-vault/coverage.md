# Coverage

[Azure Key Vault](README.md) / Coverage

Every REST operation in the pinned specifications, and whether Azure Double implements it. [Operations](operations.md) describes what each implemented request does.

The tables list each operation of the REST specification that the [service registry](../services.yaml) pins for this service. [cargo xtask coverage](../../xtask.md#cargo-xtask-coverage) writes them from the routes that name each operation and the HTTP tests that cover it.

- An operation has a ✅ here when a route names it and an HTTP test marked `// covers:` sends it. That is weaker than `Implemented` in the [operations matrix](clients.md#operation-coverage), which needs evidence from released clients.
- The pin names `2026-04-01`, the newest secrets API version the provider serves, and the tests that cover secrets operations send that version. The provider also serves `7.4` and `7.5`.
- The vault operations come from the pinned resource-manager file at `2026-05-15`, the one API version the Resource Manager listener serves for them, and their tests send that version.
- The sentence above the tables counts each file's operations at its own version.

<!-- operations:start -->
Azure Double implements 15 of 60 operations of Key Vault secrets and vaults, from [azure-rest-api-specs at fa06e2a](https://github.com/Azure/azure-rest-api-specs/tree/fa06e2af4f58983b56fcafb486e902eb36601b8d): 12 of 12 operations of `secrets.json` at 2026-04-01 on the data plane and 3 of 48 operations of `openapi.json` at 2026-05-15 through the Resource Manager. More APIs have no pinned specification and aren't counted: Keys, Certificates, Managed Storage Accounts, Administration, Security Domain.

✅ Implemented; the icon links to a test. ❌ Not implemented.

### Data Plane

12 of 12 implemented.

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/key_vault_wildcard_origin.rs "deleted_secret_links_use_the_current_named_origin") | [GetDeletedSecrets](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L57)<br>`GET /deletedsecrets` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "recovery_level_and_recoverable_days_follow_purge_protection") | [GetDeletedSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L101)<br>`GET /deletedsecrets/{secret-name}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "backup_restores_each_version_and_its_optional_properties") | [PurgeDeletedSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L138)<br>`DELETE /deletedsecrets/{secret-name}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "delete_and_recover_responses_omit_value") | [RecoverDeletedSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L174)<br>`POST /deletedsecrets/{secret-name}/recover` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "list_secrets_is_unversioned_and_list_versions_is_versioned") | [GetSecrets](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L213)<br>`GET /secrets` |
| [✅](../../../crates/azure-double/tests/key_vault_authorization.rs "a_caller_with_the_grants_sets_and_gets_a_secret") | [SetSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L257)<br>`PUT /secrets/{secret-name}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "delete_and_recover_responses_omit_value") | [DeleteSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L305)<br>`DELETE /secrets/{secret-name}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "backup_restores_each_version_and_its_optional_properties") | [GetSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L344)<br>`GET /secrets/{secret-name}/{secret-version}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "update_secret_response_omits_value") | [UpdateSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L416)<br>`PATCH /secrets/{secret-name}/{secret-version}` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "backup_restores_each_version_and_its_optional_properties") | [BackupSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L473)<br>`POST /secrets/{secret-name}/backup` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "list_secrets_is_unversioned_and_list_versions_is_versioned") | [GetSecretVersions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L512)<br>`GET /secrets/{secret-name}/versions` |
| [✅](../../../crates/azure-double/tests/key_vault_backup.rs "backup_restores_each_version_and_its_optional_properties") | [RestoreSecret](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/data-plane/Secrets/stable/2026-04-01/secrets.json#L564)<br>`POST /secrets/restore` |

### In a Resource Group

3 of 36 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/resourceGroups/{resourceGroupName}/providers/Microsoft.KeyVault
```

|  | Operation |
|---|---|
| [✅](../../../crates/azure-double/tests/key_vault_endpoint.rs "a_vault_created_through_resource_manager_serves_secrets_at_its_uri_until_deleted") | [Vaults_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1579)<br>`GET .../vaults/{vaultName}` |
| [✅](../../../crates/azure-double/tests/key_vault_endpoint.rs "a_vault_created_through_resource_manager_serves_secrets_at_its_uri_until_deleted") | [Vaults_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1623)<br>`PUT .../vaults/{vaultName}` |
| [✅](../../../crates/azure-double/tests/key_vault_endpoint.rs "a_vault_created_through_resource_manager_serves_secrets_at_its_uri_until_deleted") | [Vaults_Delete](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1760)<br>`DELETE .../vaults/{vaultName}` |
| ❌ | [ManagedHsms_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L579)<br>`GET .../managedHSMs` |
| ❌ | [ManagedHsms_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L629)<br>`GET .../managedHSMs/{name}` |
| ❌ | [ManagedHsms_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L676)<br>`PUT .../managedHSMs/{name}` |
| ❌ | [ManagedHsms_Update](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L751)<br>`PATCH .../managedHSMs/{name}` |
| ❌ | [ManagedHsms_Delete](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L826)<br>`DELETE .../managedHSMs/{name}` |
| ❌ | [ManagedHsmKeys_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L890)<br>`GET .../managedHSMs/{name}/keys` |
| ❌ | [ManagedHsmKeys_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L942)<br>`GET .../managedHSMs/{name}/keys/{keyName}` |
| ❌ | [ManagedHsmKeys_CreateIfNotExist](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L997)<br>`PUT .../managedHSMs/{name}/keys/{keyName}` |
| ❌ | [ManagedHsmKeys_ListVersions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1063)<br>`GET .../managedHSMs/{name}/keys/{keyName}/versions` |
| ❌ | [ManagedHsmKeys_GetVersion](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1123)<br>`GET .../managedHSMs/{name}/keys/{keyName}/versions/{keyVersion}` |
| ❌ | [MHSMPrivateEndpointConnections_ListByResource](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1188)<br>`GET .../managedHSMs/{name}/privateEndpointConnections` |
| ❌ | [MHSMPrivateEndpointConnections_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1237)<br>`GET .../managedHSMs/{name}/privateEndpointConnections/{privateEndpointConnectionName}` |
| ❌ | [MHSMPrivateEndpointConnections_Put](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1288)<br>`PUT .../managedHSMs/{name}/privateEndpointConnections/{privateEndpointConnectionName}` |
| ❌ | [MHSMPrivateEndpointConnections_Delete](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1359)<br>`DELETE .../managedHSMs/{name}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [MHSMPrivateLinkResources_ListByMHSMResource](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1434)<br>`GET .../managedHSMs/{name}/privateLinkResources` |
| ❌ | [MHSMRegions_ListByResource](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1480)<br>`GET .../managedHSMs/{name}/regions` |
| ❌ | [Vaults_ListByResourceGroup](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1529)<br>`GET .../vaults` |
| ❌ | [Vaults_Update](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1701)<br>`PATCH .../vaults/{vaultName}` |
| ❌ | [Vaults_UpdateAccessPolicy](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1806)<br>`PUT .../vaults/{vaultName}/accessPolicies/{operationKind}` |
| ❌ | [Keys_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1884)<br>`GET .../vaults/{vaultName}/keys` |
| ❌ | [Keys_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1934)<br>`GET .../vaults/{vaultName}/keys/{keyName}` |
| ❌ | [Keys_CreateIfNotExist](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L1987)<br>`PUT .../vaults/{vaultName}/keys/{keyName}` |
| ❌ | [Keys_ListVersions](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2051)<br>`GET .../vaults/{vaultName}/keys/{keyName}/versions` |
| ❌ | [Keys_GetVersion](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2109)<br>`GET .../vaults/{vaultName}/keys/{keyName}/versions/{keyVersion}` |
| ❌ | [PrivateEndpointConnections_ListByResource](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2172)<br>`GET .../vaults/{vaultName}/privateEndpointConnections` |
| ❌ | [PrivateEndpointConnections_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2221)<br>`GET .../vaults/{vaultName}/privateEndpointConnections/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_Put](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2275)<br>`PUT .../vaults/{vaultName}/privateEndpointConnections/{privateEndpointConnectionName}` |
| ❌ | [PrivateEndpointConnections_Delete](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2346)<br>`DELETE .../vaults/{vaultName}/privateEndpointConnections`<br>`/{privateEndpointConnectionName}` |
| ❌ | [PrivateLinkResources_ListByVault](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2421)<br>`GET .../vaults/{vaultName}/privateLinkResources` |
| ❌ | [Secrets_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2467)<br>`GET .../vaults/{vaultName}/secrets` |
| ❌ | [Secrets_Get](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2524)<br>`GET .../vaults/{vaultName}/secrets/{secretName}` |
| ❌ | [Secrets_CreateOrUpdate](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2575)<br>`PUT .../vaults/{vaultName}/secrets/{secretName}` |
| ❌ | [Secrets_Update](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2641)<br>`PATCH .../vaults/{vaultName}/secrets/{secretName}` |

### In a Subscription

0 of 10 implemented. In these routes, `...` stands for:

```text
/subscriptions/{subscriptionId}/providers/Microsoft.KeyVault
```

|  | Operation |
|---|---|
| ❌ | [ManagedHsms_CheckMhsmNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L118)<br>`POST .../checkMhsmNameAvailability` |
| ❌ | [Vaults_CheckNameAvailability](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L160)<br>`POST .../checkNameAvailability` |
| ❌ | [ManagedHsms_ListDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L202)<br>`GET .../deletedManagedHSMs` |
| ❌ | [Vaults_ListDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L238)<br>`GET .../deletedVaults` |
| ❌ | [ManagedHsms_GetDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L274)<br>`GET .../locations/{location}/deletedManagedHSMs/{name}` |
| ❌ | [ManagedHsms_PurgeDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L320)<br>`POST .../locations/{location}/deletedManagedHSMs/{name}/purge` |
| ❌ | [Vaults_GetDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L378)<br>`GET .../locations/{location}/deletedVaults/{vaultName}` |
| ❌ | [Vaults_PurgeDeleted](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L424)<br>`POST .../locations/{location}/deletedVaults/{vaultName}/purge` |
| ❌ | [ManagedHsms_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L485)<br>`GET .../managedHSMs` |
| ❌ | [Vaults_ListBySubscription](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L532)<br>`GET .../vaults` |

### Other Resource Manager Operations

0 of 2 implemented.

|  | Operation |
|---|---|
| ❌ | [Operations_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L82)<br>`GET /providers/Microsoft.KeyVault/operations` |
| ❌ | [Vaults_List](https://github.com/Azure/azure-rest-api-specs/blob/fa06e2af4f58983b56fcafb486e902eb36601b8d/specification/keyvault/resource-manager/Microsoft.KeyVault/KeyVault/stable/2026-05-15/openapi.json#L2709)<br>`GET /subscriptions/{subscriptionId}/resources` |
<!-- operations:end -->
