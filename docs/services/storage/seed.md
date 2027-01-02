# Seed test data

[Azure Storage](README.md) / Seed test data

Create a storage account with `curl`, read its key, and upload and read a blob with the same requests the clients send.

## Start Azure Double

Run these commands in Bash from the repository root. Start Azure Double with `azure-double start --seed tests/acceptance/storage/tenant.json --blob-port 7407`, which loads the fictional tenant of the acceptance suite. Save the installation root with `azure-double certificate export > root.pem`, so that `curl` verifies the listeners' certificates.

Set the listener addresses. `ENDPOINT` is the path-style address of the account `contosophotos`:

```text
export ENDPOINT=http://localhost:7407/contosophotos
export ARM=https://localhost:7401
export AUTHORITY=https://localhost:7402
```

## Create the account

Get a Resource Manager token, create a resource group and a storage account, and keep the account's generated `key1` in `KEY`. The account has no `primaryEndpoints`, because only the Blob listener runs:

```console
$ TOKEN=$(curl -s --cacert root.pem -X POST "$AUTHORITY/11111111-1111-4111-8111-111111111111/oauth2/v2.0/token" -d grant_type=client_credentials -d client_id=22222222-2222-4222-8222-222222222222 -d client_secret=synthetic-client-secret -d scope=https://management.azure.com/.default | sed 's/.*"access_token":"\([^"]*\)".*/\1/')
$ curl -s --cacert root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourcegroups/photos?api-version=2024-11-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus"}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos","location":"westus","name":"photos","properties":{"provisioningState":"Succeeded"},"type":"Microsoft.Resources/resourceGroups"}
$ curl -s --cacert root.pem -X PUT "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos?api-version=2026-09-01" -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" -d '{"location":"westus","kind":"StorageV2","sku":{"name":"Standard_LRS"}}' -w '\n'
{"id":"/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos","kind":"StorageV2","location":"westus","name":"contosophotos","properties":{"primaryEndpoints":{},"primaryLocation":"westus","provisioningState":"Succeeded"},"sku":{"name":"Standard_LRS","tier":"Standard"},"type":"Microsoft.Storage/storageAccounts"}
$ KEY=$(curl -s --cacert root.pem -X POST "$ARM/subscriptions/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa/resourceGroups/photos/providers/Microsoft.Storage/storageAccounts/contosophotos/listKeys?api-version=2026-09-01" -H "Authorization: Bearer $TOKEN" -H "Content-Length: 0" | sed 's/.*"key1","permissions":"FULL","value":"\([^"]*\)".*/\1/')
```

## Upload and read a blob

The `sign` function computes the [Shared Key signature](https://learn.microsoft.com/en-us/rest/api/storageservices/authorize-with-shared-key) of a string to sign with `KEY`, using only Bash, `od`, and `sha256sum`. Create the container `vacation`, upload the block blob `beach.txt`, and read it back:

```console
$ sign() { local k i ip= op= h; k=$(printf %s "$KEY" | base64 -d | od -An -v -tx1 | tr -d ' \n'); for ((i=0; i<128; i+=2)); do ip+=$(printf '\\x%02x' $((0x${k:i:2} ^ 0x36))); op+=$(printf '\\x%02x' $((0x${k:i:2} ^ 0x5c))); done; h=$({ printf "$ip"; printf '%b' "$1"; } | sha256sum | sed 's/ .*//; s/../\\x&/g'); h=$({ printf "$op"; printf "$h"; } | sha256sum | sed 's/ .*//; s/../\\x&/g'); printf "$h" | base64; }
$ DATE=$(date -u '+%a, %d %b %Y %H:%M:%S GMT')
$ curl -s -X PUT "$ENDPOINT/vacation?restype=container" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" -H "Content-Length: 0" -H "Authorization: SharedKey contosophotos:$(sign "PUT\n\n\n\n\n\n\n\n\n\n\n\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation\nrestype:container")" -w '%{http_code}\n'
201
$ curl -s -X PUT "$ENDPOINT/vacation/beach.txt" -H "x-ms-blob-type: BlockBlob" -H "Content-Type: text/plain" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" --data-binary "Fictional beach photo notes" -H "Authorization: SharedKey contosophotos:$(sign "PUT\n\n\n27\n\ntext/plain\n\n\n\n\n\n\nx-ms-blob-type:BlockBlob\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation/beach.txt")" -w '%{http_code}\n'
201
$ curl -s -X GET "$ENDPOINT/vacation/beach.txt" -H "x-ms-date: $DATE" -H "x-ms-version: 2026-10-06" -H "Authorization: SharedKey contosophotos:$(sign "GET\n\n\n\n\n\n\n\n\n\n\n\nx-ms-date:$DATE\nx-ms-version:2026-10-06\n/contosophotos/contosophotos/vacation/beach.txt")" -w '\n'
Fictional beach photo notes
```

The account, container, and blob last until the account is deleted or the process exits. [Connect a client](connect.md) shows how a released client reaches the same account.
