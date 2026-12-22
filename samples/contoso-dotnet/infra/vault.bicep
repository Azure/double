// The vault that holds the sign-in client secret of Contoso Expenses.
param location string
param tenantId string

resource vault 'Microsoft.KeyVault/vaults@2026-05-15' = {
  name: 'contoso-expenses-kv'
  location: location
  properties: {
    tenantId: tenantId
    sku: {
      family: 'A'
      name: 'standard'
    }
    enableRbacAuthorization: true
    accessPolicies: []
  }
}
