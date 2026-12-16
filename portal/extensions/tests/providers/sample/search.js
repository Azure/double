// A search provider: resource names the test provider "knows".
const NAMES = [
  { id: "kv-contoso", title: "contoso-vault", subtitle: "Key vault · Microsoft.KeyVault/vaults", href: "#resource?id=%2Fvaults%2Fcontoso-vault&type=Microsoft.KeyVault%2Fvaults&name=contoso-vault" },
  { id: "kv-prod", title: "contoso-vault-prod", subtitle: "Key vault · Microsoft.KeyVault/vaults", href: "#resource?id=%2Fvaults%2Fcontoso-vault-prod&type=Microsoft.KeyVault%2Fvaults&name=contoso-vault-prod" },
  { id: "kv-old", title: "legacy contoso", subtitle: "Key vault", href: "#resource?id=%2Fvaults%2Flegacy&type=Microsoft.KeyVault%2Fvaults&name=legacy" },
  { id: "st", title: "storage1", subtitle: "Storage account", href: "#resource?id=%2Fstorage1&type=Microsoft.Storage%2FstorageAccounts&name=storage1" },
];

export async function search(query) {
  (globalThis.__extensionLog ??= []).push(`search sample/names ${query}`);
  return NAMES;
}
