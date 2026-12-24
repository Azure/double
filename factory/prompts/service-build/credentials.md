# Credentials

Every service-build step follows these rules.

You have no real credentials and must not obtain or use any. Don't sign in to Azure, and don't read authentication caches or credential stores.

Don't keep tokens, keys, connection strings, or authenticated traffic in code, configuration, tests, or any output.

When you quote a recording, keep only the approved test facts needed for comparison and remove authentication material.

## Credentials a released client needs

A credential the fake accepts, such as a storage account's Shared Key, a connection string, or a client secret, is created and read through an API after the product starts, the way the real service creates it. Declare the operations that create the resource and return its credentials in the service's provider, through Azure Double's [management API](../../../docs/management.md#declare-management-operations-in-a-provider). A fake that also emulates the Azure Resource Manager operations real accounts use, such as `storageAccounts` create and `listKeys`, returns the same credentials from them.

- Never read a credential from the process environment, a command-line flag, or a configuration file when the product starts, and never hard-code one as a constant. The service serves its scoped operations with no startup configuration.
- A key that an official emulator's publisher documents publicly, such as the `devstoreaccount1` key Azurite accepts, may be a constant. Cite the publisher's page in a comment directly above it, such as `// https://learn.microsoft.com/azure/storage/common/storage-connect-azurite`. The build-the-fake check knows each published key and the page that documents it.
- The Azure DevOps fake's fixed token `azure-double-local` and managed identity's `--managed-identity-header` option are temporary exceptions, which [#774](https://github.com/Azure/double/issues/774) replaces with credentials created through an API. Don't follow them for another credential.
- Tests and acceptance suites start the product, create the resource through that API, read its credentials from the response, and give them to the released client. Never write a credential into a test, a suite file, or a scenario.
