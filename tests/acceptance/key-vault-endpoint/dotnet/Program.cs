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
// The directory spells the client's service principal ID in lowercase; the vault's policy names it
// in capitals, because object IDs are GUIDs and any letter case names the same object.
const string Principal = "3333cccc-3333-4333-8333-33333333cccc";
const string Subscription = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
// The public cloud's Resource Manager audience, as ArmEnvironment.AzurePublicCloud names it.
const string ResourceManagerAudience = "https://management.azure.com/";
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
var armOptions = new ArmClientOptions
{
  Environment = new ArmEnvironment(new Uri(args[0]), ResourceManagerAudience)
};
// Azure Double serves resource groups at api-version 2024-11-01 only, the version Azure CLI 2.94.1
// sends; this client's default for resource groups is older.
armOptions.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
var arm = new ArmClient(credential, Subscription, Recorded(armOptions));
var subscription = arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Subscription));
var createdGroup = await subscription.GetResourceGroups().CreateOrUpdateAsync(WaitUntil.Completed,
    "endpoint-group", new ResourceGroupData(AzureLocation.WestUS));
var group = createdGroup.Value;
Check("dotnet.group-create", createdGroup.HasCompleted && group.Data.Name == "endpoint-group",
    $"Azure.ResourceManager created {group.Id}, where the vault is created");

var properties = new KeyVaultProperties(Guid.Parse(Tenant), new KeyVaultSku(KeyVaultSkuFamily.A, KeyVaultSkuName.Standard))
{
  EnableRbacAuthorization = false
};
properties.AccessPolicies.Add(new KeyVaultAccessPolicy(Guid.Parse(Tenant), Principal.ToUpperInvariant(),
    new IdentityAccessPermissions { Secrets = { IdentityAccessSecretPermission.All } }));
var created = await group.GetKeyVaults().CreateOrUpdateAsync(WaitUntil.Completed, VaultName,
    new KeyVaultCreateOrUpdateContent(AzureLocation.EastUS, properties));
var vault = created.Value;
var vaultUri = vault.Data.Properties.VaultUri;
Check("dotnet.vault-create", created.HasCompleted && vault.Data.Name == VaultName,
    $"Azure.ResourceManager.KeyVault created {vault.Id} with vaultUri {vaultUri}");
Check("dotnet.vault-uri-local", vaultUri.Host == $"{VaultName}.vault.azure-double.localhost"
    && Dns.GetHostAddresses(vaultUri.Host).All(IPAddress.IsLoopback),
    $"{vaultUri.Host} resolves to {string.Join(", ", Dns.GetHostAddresses(vaultUri.Host).Select(a => a.ToString()))}");

var fetched = (await group.GetKeyVaultAsync(VaultName)).Value;
Check("dotnet.vault-get", fetched.Data.Properties.VaultUri == vaultUri, $"GET returned vaultUri {fetched.Data.Properties.VaultUri}");

// Each refused update answers 400 and leaves the vault's policy in force, which the secret cases
// below then use.
async Task Refused(string name, KeyVaultProperties update, string detail)
{
  try
  {
    await group.GetKeyVaults().CreateOrUpdateAsync(WaitUntil.Completed, VaultName,
        new KeyVaultCreateOrUpdateContent(AzureLocation.EastUS, update));
    Check(name, false, $"{detail}: the update was accepted");
  }
  catch (RequestFailedException error)
  {
    var policies = (await group.GetKeyVaultAsync(VaultName)).Value.Data.Properties.AccessPolicies;
    Check(name, error.Status == 400 && policies.Count == 1 && policies[0].ObjectId == Principal.ToUpperInvariant(),
        $"{detail}: {error.Status} {error.ErrorCode}; the vault keeps {policies.Count} policy for {string.Join(", ", policies.Select(p => p.ObjectId))}");
  }
}
KeyVaultProperties Update() =>
    new(Guid.Parse(Tenant), new KeyVaultSku(KeyVaultSkuFamily.A, KeyVaultSkuName.Standard)) { EnableRbacAuthorization = false };
var repeated = Update();
foreach (var objectId in new[] { Principal, Principal.ToUpperInvariant() })
{
  repeated.AccessPolicies.Add(new KeyVaultAccessPolicy(Guid.Parse(Tenant), objectId,
      new IdentityAccessPermissions { Secrets = { IdentityAccessSecretPermission.Get } }));
}
await Refused("dotnet.policy-repeated-object", repeated, "two policies for one object ID in two letter cases");

var secrets = new SecretClient(vaultUri, credential, Recorded(new SecretClientOptions()));
var set = (await secrets.SetSecretAsync("endpoint-secret", "synthetic-value")).Value;
Check("dotnet.secret-set", set.Id.ToString().StartsWith($"{vaultUri}secrets/endpoint-secret/", StringComparison.Ordinal),
    $"SecretClient set {set.Id} under the policy that names {Principal.ToUpperInvariant()}");
var got = (await secrets.GetSecretAsync("endpoint-secret")).Value;
Check("dotnet.secret-get", got.Value == "synthetic-value", $"SecretClient read version {got.Properties.Version}");

// The management client sends an AccessPolicies collection it was never given as [], which the
// vault accepts as no policies, so the principal loses its grants.
var cleared = (await group.GetKeyVaults().CreateOrUpdateAsync(WaitUntil.Completed, VaultName,
    new KeyVaultCreateOrUpdateContent(AzureLocation.EastUS, Update()))).Value;
try
{
  await secrets.GetSecretAsync("endpoint-secret");
  Check("dotnet.policies-cleared", false, "the secret was still served after the policies were cleared");
}
catch (RequestFailedException error)
{
  Check("dotnet.policies-cleared", error.Status == 403 && cleared.Data.Properties.AccessPolicies.Count == 0,
      $"an update with AccessPolicies left unset keeps {cleared.Data.Properties.AccessPolicies.Count} policies, and SecretClient then got {error.Status} {error.ErrorCode}");
}

await vault.DeleteAsync(WaitUntil.Completed);
try
{
  await secrets.GetSecretAsync("endpoint-secret");
  Check("dotnet.endpoint-removed", false, "the deleted vault's endpoint still served the secret");
}
catch (RequestFailedException error)
{
  Check("dotnet.endpoint-removed", error.Status == 421,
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
