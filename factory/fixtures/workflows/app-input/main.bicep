param suffix string

resource store 'Microsoft.Storage/storageAccounts@2023-05-01' = {
  name: 'store${suffix}'
  location: resourceGroup().location
  sku: { name: 'Standard_LRS' }
  kind: 'StorageV2'
}

module vault './vault.bicep' = {
  name: 'vault-module'
  params: {
    suffix: suffix
  }
  dependsOn: [store]
}
