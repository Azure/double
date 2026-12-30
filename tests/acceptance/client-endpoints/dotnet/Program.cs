// Probes that point released .NET clients at plain-HTTP endpoints.
//
// Each probe builds one released client with the configuration a caller would
// use to reach a non-Azure endpoint, then makes one call. A probe reports
// "accepted" when the call returns the stand-in's data, "unauthenticated" when
// the request reached the stand-in without a token, and "refused" with the
// exception text when the client throws for any other reason. Every probe runs
// in its own process so environment variables and static caches from one probe
// can't reach another.
//
// Run without arguments to print the installed package versions, then one JSON
// line per probe.

using System.Diagnostics;
using System.Reflection;
using System.Text.Json;
using Azure.Core;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.Resources;
using Azure.Security.KeyVault.Secrets;
using Microsoft.Graph;
using Microsoft.Identity.Client;

var tenantId = Required("PROBE_TENANT_ID");
var clientId = Required("PROBE_CLIENT_ID");
var subscriptionId = Required("PROBE_SUBSCRIPTION_ID");
var userId = Required("PROBE_USER_ID");
var port = Required("PROBE_PORT");
var endpoints = new Dictionary<string, string>
{
    ["loopback"] = $"http://127.0.0.1:{port}",
    ["named"] = $"http://{Required("PROBE_NAMED_HOST")}:{port}",
};

const string ArmScope = "https://management.azure.com/.default";
const string ArmResource = "https://management.azure.com/";
const string GraphScope = "https://graph.microsoft.com/.default";
const string ClientSecret = "stand-in-client-secret";
const string SecretValue = "stand-in-secret-value";
const string ResourceGroup = "stand-in-group";

// The messages that Azure Resource Manager and Microsoft Graph return for a
// request without an Authorization header. The stand-in returns the same
// recorded bodies, so either message means the request reached it without a
// token.
string[] missingTokenMessages =
[
    "Authentication failed. The 'Authorization' header is missing.",
    "Access token is empty.",
];

var appService = new Dictionary<string, string>
{
    ["IDENTITY_ENDPOINT"] = "{endpoint}/msi/token",
    ["IDENTITY_HEADER"] = "stand-in-identity-header",
};
var imds = new Dictionary<string, string> { ["AZURE_POD_IDENTITY_AUTHORITY_HOST"] = "{endpoint}" };
var cloudShell = new Dictionary<string, string> { ["MSI_ENDPOINT"] = "{endpoint}/msi/cloudshell" };
var authorityHost = new Dictionary<string, string> { ["AZURE_AUTHORITY_HOST"] = "{endpoint}" };
var none = new Dictionary<string, string>();

var probes = new List<Probe>();

void Add(string name, Dictionary<string, string> environment, Func<string, Task<string>> run, params string[] variants)
{
    foreach (var variant in variants)
    {
        probes.Add(new Probe($"{name}.{variant}", variant, environment, run));
    }
}

// MSAL.NET: authority and managed identity.
Add("dotnet-msal.authority", none, async endpoint =>
{
    var builder = ConfidentialClientApplicationBuilder.Create(clientId)
        .WithClientSecret(ClientSecret);
#if AZURE_DOUBLE_TEST
    builder = builder
        // WARNING: Don't keep this setting in production code. It turns off authority
        // validation, so the client doesn't confirm that its sign-in server is a genuine
        // Microsoft one. It's off here only because the client can't validate Azure
        // Double's authority:
        // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        // and https://github.com/Azure/double/issues/986
        .WithAuthority($"{endpoint}/{tenantId}", validateAuthority: false)
        .WithInstanceDiscovery(false);
#else
    builder = builder.WithAuthority($"{endpoint}/{tenantId}");
#endif
    var app = builder.Build();
    return TokenDetail((await app.AcquireTokenForClient([ArmScope]).ExecuteAsync()).AccessToken);
}, "loopback", "named");

Add("dotnet-msal.oidc-authority", none, async endpoint =>
{
    var app = ConfidentialClientApplicationBuilder.Create(clientId)
        .WithClientSecret(ClientSecret)
        .WithOidcAuthority($"{endpoint}/{tenantId}/v2.0")
        .Build();
    return TokenDetail((await app.AcquireTokenForClient([ArmScope]).ExecuteAsync()).AccessToken);
}, "loopback");

async Task<string> MsalManagedIdentity(string endpoint)
{
    var app = ManagedIdentityApplicationBuilder.Create(Microsoft.Identity.Client.AppConfig.ManagedIdentityId.SystemAssigned).Build();
    return TokenDetail((await app.AcquireTokenForManagedIdentity(ArmResource).ExecuteAsync()).AccessToken);
}

Add("dotnet-msal.managed-identity-app-service", appService, MsalManagedIdentity, "loopback", "named");
Add("dotnet-msal.managed-identity-imds", imds, MsalManagedIdentity, "loopback", "named");

// Azure.Identity: authority and managed identity.
Add("dotnet-azure-identity.authority", none, async endpoint =>
{
    var credential = new ClientSecretCredential(tenantId, clientId, ClientSecret, new ClientSecretCredentialOptions
    {
        AuthorityHost = new Uri(endpoint),
#if AZURE_DOUBLE_TEST
        // WARNING: Don't keep this setting in production code. It turns off authority
        // validation, so the client doesn't confirm that its sign-in server is a genuine
        // Microsoft one. It's off here only because the client can't validate Azure
        // Double's authority:
        // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        // and https://github.com/Azure/double/issues/986
        DisableInstanceDiscovery = true,
#endif
    });
    return TokenDetail((await credential.GetTokenAsync(new TokenRequestContext([ArmScope]), default)).Token);
}, "loopback", "named");

Add("dotnet-azure-identity.authority-host-variable", authorityHost, async endpoint =>
{
    var credential = new ClientSecretCredential(tenantId, clientId, ClientSecret, new ClientSecretCredentialOptions
    {
#if AZURE_DOUBLE_TEST
        // WARNING: Don't keep this setting in production code. It turns off authority
        // validation, so the client doesn't confirm that its sign-in server is a genuine
        // Microsoft one. It's off here only because the client can't validate Azure
        // Double's authority:
        // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
        // and https://github.com/Azure/double/issues/986
        DisableInstanceDiscovery = true,
#endif
    });
    return TokenDetail((await credential.GetTokenAsync(new TokenRequestContext([ArmScope]), default)).Token);
}, "loopback");

async Task<string> IdentityManagedIdentity(string endpoint)
{
    var credential = new ManagedIdentityCredential(Azure.Identity.ManagedIdentityId.SystemAssigned);
    return TokenDetail((await credential.GetTokenAsync(new TokenRequestContext([ArmScope]), default)).Token);
}

Add("dotnet-azure-identity.managed-identity-app-service", appService, IdentityManagedIdentity, "loopback", "named");
Add("dotnet-azure-identity.managed-identity-imds", imds, IdentityManagedIdentity, "loopback", "named");
Add("dotnet-azure-identity.managed-identity-cloud-shell", cloudShell, IdentityManagedIdentity, "loopback");

// Microsoft Graph SDK for .NET. The credential constructor sends tokens only
// to the Microsoft Graph cloud hosts; the allowed-hosts probe names the
// stand-in host through the authentication provider instead.
async Task<string> GraphUser(GraphServiceClient client)
{
    var user = await client.Users[userId].GetAsync();
    return user?.Id == userId ? $"user {user.DisplayName}" : throw new InvalidOperationException($"unexpected user {user?.Id}");
}

Add("dotnet-msgraph.graph", none, endpoint =>
    GraphUser(new GraphServiceClient(new StaticCredential(), [GraphScope], $"{endpoint}/v1.0")), "loopback", "named");

Add("dotnet-msgraph.graph-allowed-hosts", none, endpoint =>
{
    var provider = new Microsoft.Graph.Authentication.AzureIdentityAuthenticationProvider(
        new StaticCredential(), [new Uri(endpoint).Host], null, isCaeEnabled: true, GraphScope);
    return GraphUser(new GraphServiceClient(provider, $"{endpoint}/v1.0"));
}, "loopback", "named");

// Azure Resource Manager client for .NET.
Add("dotnet-azure-resourcemanager.resource-manager", none, async endpoint =>
{
    var client = new ArmClient(new StaticCredential(), subscriptionId, new ArmClientOptions
    {
        Environment = new ArmEnvironment(new Uri(endpoint), ArmResource),
    });
    var subscription = client.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(subscriptionId));
    ResourceGroupResource group = await subscription.GetResourceGroupAsync(ResourceGroup);
    return $"resource group {group.Data.Name}";
}, "loopback", "named");

// Key Vault secrets client for .NET.
Add("dotnet-azure-keyvault-secrets.vault", none, async endpoint =>
{
    var client = new SecretClient(new Uri(endpoint), new StaticCredential());
    KeyVaultSecret secret = await client.GetSecretAsync("stand-in");
    return secret.Value == SecretValue ? "secret received" : throw new InvalidOperationException($"unexpected secret {secret.Value}");
}, "loopback", "named");

if (args.Length > 0)
{
    var selected = probes.Single(probe => probe.Id == args[0]);
    string outcome;
    string detail;
    try
    {
        detail = await selected.Run(endpoints[selected.Variant]);
        outcome = "accepted";
    }
    catch (Exception error)
    {
        detail = $"{error.GetType().Name}: {error.Message}".ReplaceLineEndings(" ");
        outcome = missingTokenMessages.Any(message => detail.Contains(message, StringComparison.Ordinal)) ? "unauthenticated" : "refused";
    }
    Console.WriteLine(JsonSerializer.Serialize(new Dictionary<string, string> { ["id"] = selected.Id, ["outcome"] = outcome, ["detail"] = detail }));
    return 0;
}

var packages = new[]
{
    "Microsoft.Identity.Client", "Azure.Identity", "Azure.Core", "Microsoft.Graph", "Microsoft.Graph.Core",
    "Microsoft.Kiota.Authentication.Azure", "Azure.ResourceManager", "Azure.Security.KeyVault.Secrets",
};
var versions = packages.ToDictionary(name => name, name =>
    Assembly.Load(new AssemblyName(name)).GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion ?? "unknown");
Console.WriteLine(JsonSerializer.Serialize(new Dictionary<string, Dictionary<string, string>> { ["versions"] = versions }));

var host = Environment.ProcessPath!;
var hostArguments = Path.GetFileNameWithoutExtension(host) == "dotnet" ? new[] { typeof(Probe).Assembly.Location } : [];
foreach (var probe in probes.OrderBy(probe => probe.Id, StringComparer.Ordinal))
{
    var start = new ProcessStartInfo(host) { RedirectStandardOutput = true, RedirectStandardError = true };
    foreach (var argument in hostArguments.Append(probe.Id))
    {
        start.ArgumentList.Add(argument);
    }
    foreach (var (name, value) in probe.Environment)
    {
        start.Environment[name] = value.Replace("{endpoint}", endpoints[probe.Variant]);
    }
    using var child = Process.Start(start)!;
    var standardError = child.StandardError.ReadToEndAsync();
    var lines = (await child.StandardOutput.ReadToEndAsync()).Split('\n', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries);
    await child.WaitForExitAsync();
    var line = lines.LastOrDefault(candidate => candidate.StartsWith('{'));
    if (line is null)
    {
        var last = (await standardError).Split('\n', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries).LastOrDefault() ?? "no output";
        line = JsonSerializer.Serialize(new Dictionary<string, string> { ["id"] = probe.Id, ["outcome"] = "error", ["detail"] = last });
    }
    Console.WriteLine(line);
}
return 0;

static string Required(string name) =>
    Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"{name} is not set");

static string TokenDetail(string token) =>
    token.Count(character => character == '.') == 2 ? "token received" : throw new InvalidOperationException($"unexpected token {token}");

sealed record Probe(string Id, string Variant, Dictionary<string, string> Environment, Func<string, Task<string>> Run);

// Returns a fixed token so a probe isolates the client under test from the credential.
sealed class StaticCredential : TokenCredential
{
    public override AccessToken GetToken(TokenRequestContext requestContext, CancellationToken cancellationToken) =>
        new("stand-in-token", DateTimeOffset.UtcNow.AddHours(1));

    public override ValueTask<AccessToken> GetTokenAsync(TokenRequestContext requestContext, CancellationToken cancellationToken) =>
        new(GetToken(requestContext, cancellationToken));
}
