param suffix string

resource vault 'Microsoft.KeyVault/vaults@2023-07-01' = {
  name: 'vault-${suffix}'
  location: resourceGroup().location
  properties: {
    tenantId: tenant().tenantId
    sku: { family: 'A', name: 'standard' }
    accessPolicies: []
  }
}
