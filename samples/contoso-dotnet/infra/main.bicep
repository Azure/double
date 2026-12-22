// The Azure infrastructure of the Contoso Expenses sample: a resource group, and the Key Vault in it
// that holds the app's sign-in client secret. It declares only resource types and API versions that
// Azure Double's Resource Manager serves, and `cargo xtask sample contoso-dotnet infra` checks that.
// Azure Double's Resource Manager accepts only the westus and westindia locations for a group.
targetScope = 'subscription'

@description('The Azure region of the resource group and the vault.')
param location string = 'westus'

@description('The tenant that owns the vault. The default is the tenant of the subscription.')
param tenantId string = tenant().tenantId

resource group 'Microsoft.Resources/resourceGroups@2024-11-01' = {
  name: 'contoso-expenses'
  location: location
}

module vault 'vault.bicep' = {
  scope: group
  name: 'vault'
  params: {
    location: location
    tenantId: tenantId
  }
}
