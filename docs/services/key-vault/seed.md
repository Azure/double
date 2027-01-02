# Seed test data

[Azure Key Vault](README.md) / Seed test data

Seed secrets with plain HTTP requests, and create a vault through Azure Resource Manager, the same way you'd create one in Azure. These steps use fictional names only.

## Seed a secret

A test seeds secrets through the data-plane operations themselves.

1. Start Azure Double with `azure-double start`. The Key Vault listener answers at `http://127.0.0.1:7404/` and the Microsoft Entra ID authority at `https://localhost:7402/`, with a certificate from the installation root that `azure-double certificate env` lets clients trust.
2. Import a fictional tenant with `azure-double tenant import --document tenant.json`, as [Manage Azure Double](../../management.md) describes. The tenant holds an application, `Inventory Worker`, with a fictional client secret and a service principal. It also holds a service principal whose `appId` is the Key Vault application ID `cfa8b339-82a2-471a-a3c9-0fc0be7a4093`.
3. Configure the vault with `azure-double key vault configure --document vault.json`. The document sets the tenant and the authority `https://localhost:7402/`, and grants the `Inventory Worker` service principal `set`, `get`, and `list`.
4. Request a token from the local authority with the client credentials grant and the scope `cfa8b339-82a2-471a-a3c9-0fc0be7a4093/.default`, as [Microsoft Entra ID authority](../entra/README.md) describes, and keep its `access_token` in `TOKEN`. The token's audience is the Key Vault application ID, which the vault accepts. Set `ENDPOINT` to `http://127.0.0.1:7404`.

Set a secret with SetSecret. The response returns the new version:

```console
$ curl -s -X PUT "$ENDPOINT/secrets/inventory-db-password?api-version=2026-04-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" --data '{"value":"fictional-password-1"}'
{"attributes":{"created":1797303384,"enabled":true,"recoverableDays":90,"recoveryLevel":"Recoverable+Purgeable","updated":1797303384},"id":"http://127.0.0.1:7404/secrets/inventory-db-password/d2992b528cdf447f8031d06d0e6e8ced","value":"fictional-password-1"}
```

Read that version back with GetSecret, using the version from the `id` in the response:

```console
$ curl -s -X GET "$ENDPOINT/secrets/inventory-db-password/d2992b528cdf447f8031d06d0e6e8ced?api-version=2026-04-01" -H "Authorization: Bearer $TOKEN"
{"attributes":{"created":1797303384,"enabled":true,"recoverableDays":90,"recoveryLevel":"Recoverable+Purgeable","updated":1797303384},"id":"http://127.0.0.1:7404/secrets/inventory-db-password/d2992b528cdf447f8031d06d0e6e8ced","value":"fictional-password-1"}
```

The `created` and `updated` times come from the instance's [service time](../../management.md#service-time), and the version identifier comes from the instance's seeded identifier source, so they differ on each run. `azure-double request list` shows each request that reached the listener, without headers, bodies, or tokens.

## Create a vault through Resource Manager

Each vault you create gets its own local endpoint in `properties.vaultUri`, such as `https://sample-vault.vault.azure-double.localhost:7404/`. Hand that address to a released `SecretClient` and it works with the vault's secrets on your machine. When you delete the vault, its endpoint stops serving it.

### Before you create a vault

Every vault endpoint is a name under `vault.azure-double.localhost`, on the Key Vault listener's scheme and port. Under [Azure Double's own cloud](../../start-azure-double.md#choose-the-addressing), it's a name under `vault.<suffix>` instead, such as `https://sample-vault.vault.team.localhost:7404/` with `--name-suffix team.localhost`.

[RFC 6761, section 6.3](https://www.rfc-editor.org/rfc/rfc6761#section-6.3) reserves names under `localhost` for the loopback address, so a client never reaches a real Azure host and you don't edit a hosts file. Your resolver has to apply that rule, though:

- On Linux, glibc's `myhostname` module does it when `/etc/nsswitch.conf` lists it, as in `hosts: files myhostname`. A minimal container image may not have that file at all.
- Windows and macOS have no such setting, so on them add a hosts-file line for each vault, such as `127.0.0.1 sample-vault.vault.azure-double.localhost`, in `%SystemRoot%\System32\drivers\etc\hosts` on Windows or `/etc/hosts` on macOS.
- If a client reports that it can't resolve the vault's name, check this setting first. [`azure-double status`](../../cli.md#check-readiness) reads this setting and the hosts file without looking a name up. When the vault names don't resolve to loopback, it names the setting on Linux, or the hosts-file line on Windows and macOS.

Then set up Azure Double:

1. Start Azure Double with HTTPS origins for Resource Manager, the sign-in authority, and Key Vault. Released clients refuse bearer tokens over plain HTTP. For example:

   ```bash
   azure-double start --resource-manager-origin https://localhost:7401 \
     --authority-origin https://localhost:7402 --key-vault-origin https://localhost:7404
   ```

   If you start only some services, `--service key-vault` also starts `arm`, the Resource Manager service, because Resource Manager checks each vault request before Key Vault answers it.

   Vault endpoints use the listener's port whatever host its origin names. The listener must answer names under `vault.azure-double.localhost`, or `vault.<suffix>` under Azure Double's own cloud: through an origin of its own, as above, or a wildcard origin such as `https://*.vault.azure-double.localhost:7404`. Otherwise a create answers `400 BadRequest`, as [Operations](operations.md#vault-answers) lists.

2. Trust Azure Double's installation root in the shell that runs your client, so the client accepts the HTTPS listeners' certificates with its normal checks. In Bash, run `eval "$(azure-double certificate env)"`. See [Trust the root in one shell](../../manage-installation-root.md#trust-the-root-in-one-shell).

3. Import a tenant that owns a subscription, an application that signs in with a client secret, and service principals for that application, Key Vault, and Resource Manager. Save this tenant document as `tenant.json` and run `azure-double tenant import --document tenant.json`:

   ```json
   {
     "organization": {"id": "11111111-1111-4111-8111-111111111111", "displayName": "Sample Tenant"},
     "subscriptions": [{"subscriptionId": "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "displayName": "Sample Subscription"}],
     "applications": [{"id": "44444444-4444-4444-8444-444444444444", "appId": "22222222-2222-4222-8222-222222222222",
       "passwordCredentials": [{"keyId": "66666666-6666-4666-8666-666666666666", "secretText": "not-a-real-secret"}]}],
     "servicePrincipals": [
       {"id": "33333333-3333-4333-8333-333333333333", "appId": "22222222-2222-4222-8222-222222222222"},
       {"id": "55555555-5555-4555-8555-555555555555", "appId": "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
        "servicePrincipalNames": ["cfa8b339-82a2-471a-a3c9-0fc0be7a4093", "https://vault.azure-double.localhost:7404"]},
       {"id": "77777777-7777-4777-8777-777777777777", "appId": "797f4846-ba00-4fd7-ba43-dac1f8f63013",
        "servicePrincipalNames": ["797f4846-ba00-4fd7-ba43-dac1f8f63013", "https://localhost:7401", "https://localhost:7401/",
         "https://management.azure.com/", "https://management.azure.com"]}
     ]
   }
   ```

   - The Resource Manager service principal is required: without it, the authority can't issue the Resource Manager token of step 4. Its `servicePrincipalNames` list the local Resource Manager address, with and without its final slash, as [Read a subscription](../arm/operations.md#read-a-subscription) describes, for the `curl` requests below.
   - They also list the public cloud's Resource Manager audience, `https://management.azure.com/`, with and without its final slash, for a released management client such as `Azure.ResourceManager` 1.14.0 set up as [Connect a client](connect.md#net) shows: the client asks for a token for that audience.
   - The Key Vault service principal lists `https://vault.azure-double.localhost:7404`, the Key Vault listener's scheme and port on `vault.azure-double.localhost`, the parent of every vault name, so the authority issues tokens for the vault endpoints. Under Azure Double's own cloud, list `vault.<suffix>` instead, such as `https://vault.team.localhost:7404`.
   - A client that asks for a Key Vault token before any challenge asks for its cloud's Key Vault audience, `https://vault.azure.net` by default or `https://vault.<suffix>` under Azure Double's own cloud, so list that too for such a client. Every vault accepts it.
   - The application's service principal, `33333333-3333-4333-8333-333333333333`, is the object the access policy below names.

4. Get a Resource Manager token from the local authority, with the Resource Manager origin followed by `/.default` as the scope. Resource Manager accepts a token whose audience is its origin or an address the cloud metadata publishes; a token for the application ID `797f4846-ba00-4fd7-ba43-dac1f8f63013` gets Azure Double's `501`:

   ```bash
   token=$(curl -sS https://localhost:7402/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token \
     -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 \
     -d client_secret=not-a-real-secret -d scope=https://localhost:7401/.default |
     sed -E 's/.*"access_token":"([^"]+)".*/\1/')
   ```

   A token for the secrets uses the scope `https://vault.azure-double.localhost:7404/.default` the same way.

5. Create the resource group that holds the vault, as [Create and read resource groups](../arm/operations.md#create-and-read-resource-groups) shows:

   ```bash
   printf 'Authorization: Bearer %s\n' "$token" | curl -sS -H @- -H 'Content-Type: application/json' -X PUT \
     -d '{"location":"westus"}' -w '\nHTTP %{http_code}\n' \
     "https://localhost:7401/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/sample-group?api-version=2024-11-01"
   ```

### Create a vault

The request follows [Vaults - Create Or Update](https://learn.microsoft.com/en-us/rest/api/keyvault/keyvault/vaults/create-or-update) at api-version `2026-05-15`, the only version the released `Azure.ResourceManager.KeyVault` 1.5.0 client sends:

```http
PUT https://localhost:7401/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault?api-version=2026-05-15
Authorization: Bearer <Resource Manager token>
Content-Type: application/json

{
  "location": "eastus",
  "properties": {
    "tenantId": "11111111-1111-4111-8111-111111111111",
    "sku": {"family": "A", "name": "standard"},
    "enableRbacAuthorization": false,
    "accessPolicies": [{
      "tenantId": "11111111-1111-4111-8111-111111111111",
      "objectId": "33333333-3333-4333-8333-333333333333",
      "permissions": {"secrets": ["get", "set"]}
    }]
  }
}
```

A new vault answers `201 Created`. Sending the same request again updates the vault and answers `200 OK`. Both carry the vault:

```json
{
  "id": "/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/sample-group/providers/Microsoft.KeyVault/vaults/sample-vault",
  "name": "sample-vault",
  "type": "Microsoft.KeyVault/vaults",
  "location": "eastus",
  "tags": {},
  "properties": {
    "tenantId": "11111111-1111-4111-8111-111111111111",
    "sku": {"family": "A", "name": "standard"},
    "accessPolicies": [{
      "tenantId": "11111111-1111-4111-8111-111111111111",
      "objectId": "33333333-3333-4333-8333-333333333333",
      "permissions": {"secrets": ["get", "set"]}
    }],
    "enableRbacAuthorization": false,
    "enableSoftDelete": true,
    "softDeleteRetentionInDays": 90,
    "vaultUri": "https://sample-vault.vault.azure-double.localhost:7404/",
    "provisioningState": "Succeeded"
  }
}
```

The vault's access policies decide which secret operations each caller may run, as the grants do for the [configured vault](connect.md#configure-the-vault). Set `enableRbacAuthorization` to `false`.

If you leave it out, a new vault uses Azure role-based access control, as [vaults created at api-version 2026-02-01 and later do](https://learn.microsoft.com/en-us/azure/key-vault/general/access-control-default). Azure Double doesn't check Azure role assignments, so such a vault refuses every secret request until you update it with `enableRbacAuthorization` set to `false` and an access policy.

Pass `properties.vaultUri` to the client as the vault URL. [Vaults through Resource Manager](operations.md#vaults-through-resource-manager) lists the settings a vault accepts and how to read, delete, and use it.
