// Creates a vault through Azure Double's Resource Manager with the released management client,
// points the released SecretClient at the vault's properties.vaultUri, and deletes the vault.
// Every request the management and secret clients send is recorded by host so the run can show
// that each one went to a local name that resolves to the loopback address. The credential's own
// requests are recorded apart and printed: with default options it also asks the public cloud's
// instance discovery endpoint about the authority, which fails in a container whose only
// network interface is loopback, and it then uses the authority as given.
//
// Usage: EndpointAcceptance <resource-manager-origin> <authority-origin>
using System.Collections.Concurrent;
using System.Net;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.KeyVault;
using Azure.ResourceManager.KeyVault.Models;
using Azure.ResourceManager.Resources;
using Azure.Security.KeyVault.Secrets;

const string Tenant = "11111111-1111-4111-8111-111111111111";
const string Client = "22222222-2222-4222-8222-222222222222";
const string Principal = "33333333-3333-4333-8333-333333333333";
const string Subscription = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const string ResourceManagerApplication = "797f4846-ba00-4fd7-ba43-dac1f8f63013";
const string VaultName = "endpoint-vault";

var failures = 0;
void Check(string name, bool passed, string detail)
{
  Console.WriteLine($"{(passed ? "PASS" : "FAIL")} {name}: {detail}");
  if (!passed) failures++;
}

var hosts = new HostRecorder();
T Recorded<T>(T options) where T : ClientOptions
{
  options.AddPolicy(hosts, HttpPipelinePosition.PerRetry);
  return options;
}

var credentialHosts = new HostRecorder();
var credentialOptions = new ClientSecretCredentialOptions { AuthorityHost = new Uri(args[1]) };
credentialOptions.AddPolicy(credentialHosts, HttpPipelinePosition.PerRetry);
var credential = new ClientSecretCredential(Tenant, Client, Environment.GetEnvironmentVariable("CLIENT_SECRET"),
    credentialOptions);
var arm = new ArmClient(credential, Subscription, Recorded(new ArmClientOptions
{
  Environment = new ArmEnvironment(new Uri(args[0]), ResourceManagerApplication)
}));
var group = arm.GetResourceGroupResource(
    ResourceGroupResource.CreateResourceIdentifier(Subscription, "endpoint-group"));

var properties = new KeyVaultProperties(Guid.Parse(Tenant), new KeyVaultSku(KeyVaultSkuFamily.A, KeyVaultSkuName.Standard))
{
  EnableRbacAuthorization = false
};
properties.AccessPolicies.Add(new KeyVaultAccessPolicy(Guid.Parse(Tenant), Principal,
    new IdentityAccessPermissions { Secrets = { IdentityAccessSecretPermission.All } }));
var created = await group.GetKeyVaults().CreateOrUpdateAsync(WaitUntil.Completed, VaultName,
    new KeyVaultCreateOrUpdateContent(AzureLocation.EastUS, properties));
var vault = created.Value;
var vaultUri = vault.Data.Properties.VaultUri;
Check("dotnet.vault-create", created.HasCompleted && vault.Data.Name == VaultName,
    $"Azure.ResourceManager.KeyVault created {vault.Id} with vaultUri {vaultUri}");
Check("dotnet.vault-uri-local", vaultUri.Host == $"{VaultName}.vault.localhost"
    && Dns.GetHostAddresses(vaultUri.Host).All(IPAddress.IsLoopback),
    $"{vaultUri.Host} resolves to {string.Join(", ", Dns.GetHostAddresses(vaultUri.Host).Select(a => a.ToString()))}");

var fetched = (await group.GetKeyVaultAsync(VaultName)).Value;
Check("dotnet.vault-get", fetched.Data.Properties.VaultUri == vaultUri, $"GET returned vaultUri {fetched.Data.Properties.VaultUri}");

var secrets = new SecretClient(vaultUri, credential, Recorded(new SecretClientOptions()));
var set = (await secrets.SetSecretAsync("endpoint-secret", "synthetic-value")).Value;
Check("dotnet.secret-set", set.Id.ToString().StartsWith($"{vaultUri}secrets/endpoint-secret/", StringComparison.Ordinal),
    $"SecretClient set {set.Id}");
var got = (await secrets.GetSecretAsync("endpoint-secret")).Value;
Check("dotnet.secret-get", got.Value == "synthetic-value", $"SecretClient read version {got.Properties.Version}");

await vault.DeleteAsync(WaitUntil.Completed);
try
{
  await secrets.GetSecretAsync("endpoint-secret");
  Check("dotnet.endpoint-removed", false, "the deleted vault's endpoint still served the secret");
}
catch (RequestFailedException error)
{
  Check("dotnet.endpoint-removed", error.Status == 404 && error.ErrorCode == "VaultNotFound",
      $"after delete, SecretClient got {error.Status} {error.ErrorCode}");
}
try
{
  await group.GetKeyVaultAsync(VaultName);
  Check("dotnet.vault-deleted", false, "the deleted vault is still returned");
}
catch (RequestFailedException error)
{
  Check("dotnet.vault-deleted", error.Status == 404, $"after delete, GET got {error.Status} {error.ErrorCode}");
}

var seen = hosts.Seen.Keys.OrderBy(host => host, StringComparer.Ordinal).ToArray();
Check("dotnet.connections-local", seen.Length > 0 && seen.All(host =>
        (host == "localhost" || host.EndsWith(".localhost", StringComparison.Ordinal))
        && Dns.GetHostAddresses(host).All(IPAddress.IsLoopback)),
    $"hosts requested: {string.Join(", ", seen.Select(host => $"{host} x{hosts.Seen[host]}"))}");
Console.WriteLine("NOTE credential hosts requested: " + string.Join(", ", credentialHosts.Seen.Keys
    .OrderBy(host => host, StringComparer.Ordinal).Select(host => $"{host} x{credentialHosts.Seen[host]}")));
return failures == 0 ? 0 : 1;

sealed class HostRecorder : HttpPipelineSynchronousPolicy
{
  internal ConcurrentDictionary<string, int> Seen { get; } = new();

  public override void OnSendingRequest(HttpMessage message) =>
      Seen.AddOrUpdate(message.Request.Uri.Host, 1, (_, count) => count + 1);
}
