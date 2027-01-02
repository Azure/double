// Released-client acceptance tests for the managed identity endpoints, through Azure.Identity.
//
// Each test reaches the product only through the released clients (Azure.Identity
// ManagedIdentityCredential.GetTokenAsync, and Azure.Security.KeyVault.Secrets SecretClient for the
// Key Vault case), the documented token endpoints, the sign-in authority's published metadata, and
// the management API. Every token request runs in a fresh child process of this program, so each
// credential starts with an empty token cache and reads its own environment. Tokens never reach a
// log: a child writes its result to a file that only the parent reads.
//
// Azure.Identity 1.21.0 forwards ManagedIdentityCredential to Azure.Core 1.64.0, which calls
// Microsoft.Identity.Client (MSAL.NET). This project pins MSAL.NET 4.93.0 directly. For a request
// without proof of possession, that MSAL.NET release calls the IMDS v1 token endpoint without a
// probe, or the App Service endpoint when IDENTITY_ENDPOINT and IDENTITY_HEADER are set.
//
// Sources:
// - IMDS token request and response:
//   https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token
// - IMDS address: https://learn.microsoft.com/en-us/azure/virtual-machines/instance-metadata-service
// - App Service token request and response:
//   https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference
// - Access token claims (read here as the resource would, never by the client):
//   https://learn.microsoft.com/en-us/entra/identity-platform/access-tokens
// - MSAL.NET 4.93.0 IMDS and App Service requests:
//   https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs
//   https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/4.93.0/src/client/Microsoft.Identity.Client/ManagedIdentity/AppServiceManagedIdentitySource.cs
// - Key Vault challenge handling in Azure.Security.KeyVault.Secrets 4.12.0:
//   https://github.com/Azure/azure-sdk-for-net/blob/Azure.Security.KeyVault.Secrets_4.12.0/sdk/keyvault/Azure.Security.KeyVault.Shared/src/ChallengeBasedAuthenticationPolicy.cs
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Net.Http.Json;
using System.Net.Security;
using System.Net.Sockets;
using System.Reflection;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Tokens;

var tests = typeof(Cases).GetMethods(BindingFlags.Public | BindingFlags.Static)
  .Where(m => m.Name.StartsWith("test_", StringComparison.Ordinal)).ToArray();

if (args.Length >= 1 && args[0] == "--versions")
  return Versions(args.Skip(1).ToArray());
if (args.Length == 4 && args[0] == "--acquire")
  return await Child.Acquire(args[1], args[2], args[3]);
if (args.Length == 4 && args[0] == "--secret")
  return await Child.RoundTripSecret(args[1], args[2], args[3]);
if (args.Length == 2 && args[0] == "--results")
  return await AzureRun.Report(args[1]);
if (args.Length == 1 && args[0] == "test_azure_report")
  return await AzureRun.TestReport();
if (args.Length == 1 && args[0] == "--list")
{
  foreach (var test in tests) Console.WriteLine(test.Name);
  return 0;
}
if (args.Length != 1 || tests.All(t => t.Name != args[0]))
{
  Console.Error.WriteLine("Name one test from --list.");
  return 2;
}
try
{
  await (Task)tests.Single(t => t.Name == args[0]).Invoke(null, null)!;
  Console.WriteLine($"PASS {args[0]}");
  return 0;
}
catch (Exception error)
{
  var cause = error is TargetInvocationException { InnerException: { } inner } ? inner : error;
  // Exception messages can carry request details; report the type and assertion text only.
  Console.WriteLine($"FAIL {args[0]}: {cause.GetType().Name}" +
    (cause is AssertionFailure ? $": {cause.Message}" : ""));
  return 1;
}

// Prints one line per package name: the version of that package this runner resolved and ships,
// read from the runner's dependency manifest. Azure.Identity 1.21.0 forwards its types to
// Azure.Core, so no type's assembly identifies the Azure.Identity package.
static int Versions(string[] names)
{
  var assembly = typeof(Cases).Assembly.Location;
  var deps = JsonNode.Parse(File.ReadAllText(Path.ChangeExtension(assembly, ".deps.json")))!;
  var target = deps["targets"]![deps["runtimeTarget"]!["name"]!.GetValue<string>()]!.AsObject();
  foreach (var name in names)
  {
    var matches = target
      .Where(entry => entry.Key.StartsWith(name + "/", StringComparison.Ordinal)
        && deps["libraries"]![entry.Key]!["type"]!.GetValue<string>() == "package")
      .Select(entry => entry.Key[(name.Length + 1)..]).ToArray();
    if (matches.Length != 1) { Console.Error.WriteLine($"expected one package {name}, got {matches.Length}"); return 2; }
    Console.WriteLine(matches[0]);
  }
  return 0;
}

static class Cases
{
  // A system-assigned identity, through the fixed IMDS address.
  public static async Task test_imds_system_assigned()
  {
    var host = await Host.Prepare(nameof(test_imds_system_assigned), userAssigned: false);
    var result = await Child.Run("imds", "system", Host.KeyVault + "/.default", host.HeaderValue, appService: false);
    Host.Check(result.Ok, "the credential returned a token");
    await host.Validate(result.Token!, host.SystemObject, host.SystemClient, Host.KeyVault);
    var entry = await host.LastEntry("/metadata/identity/oauth2/token");
    Host.Check(entry["method"]!.GetValue<string>() == "GET", "IMDS request method is GET");
    Host.Check(entry["status"]!.GetValue<int>() == 200, "IMDS answered 200");
    var query = entry["query"]!.GetValue<string>();
    Host.Check(query.Contains("api-version=2018-02-01"), "IMDS request names api-version 2018-02-01");
    Host.Check(query.Contains("resource="), "IMDS request names a resource");
    foreach (var selector in new[] { "client_id=", "object_id=", "msi_res_id=" })
      Host.Check(!query.Contains(selector), $"system-assigned request sends no {selector}");
  }

  // A user-assigned identity, selected by its client ID, through the fixed IMDS address.
  public static async Task test_imds_user_assigned_client_id()
  {
    var host = await Host.Prepare(nameof(test_imds_user_assigned_client_id), userAssigned: true);
    var result = await Child.Run("imds", "client:" + host.UserClient, Host.KeyVault + "/.default", host.HeaderValue, appService: false);
    Host.Check(result.Ok, "the credential returned a token");
    await host.Validate(result.Token!, host.UserObject, host.UserClient, Host.KeyVault);
    var entry = await host.LastEntry("/metadata/identity/oauth2/token");
    Host.Check(entry["method"]!.GetValue<string>() == "GET", "IMDS request method is GET");
    Host.Check(entry["status"]!.GetValue<int>() == 200, "IMDS answered 200");
    var query = entry["query"]!.GetValue<string>();
    Host.Check(query.Contains("client_id=REDACTED"), "the request names the identity by client_id");
    Host.Check(query.Contains("api-version=2018-02-01"), "IMDS request names api-version 2018-02-01");
  }

  // A system-assigned identity, through IDENTITY_ENDPOINT and X-IDENTITY-HEADER.
  public static async Task test_app_service_system_assigned()
  {
    var host = await Host.Prepare(nameof(test_app_service_system_assigned), userAssigned: false);
    var result = await Child.Run("app-service", "system", Host.KeyVault + "/.default", host.HeaderValue, appService: true);
    Host.Check(result.Ok, "the credential returned a token");
    await host.Validate(result.Token!, host.SystemObject, host.SystemClient, Host.KeyVault);
    var entry = await host.LastEntry(new Uri(Host.AppServiceEndpoint).AbsolutePath);
    Host.Check(entry["method"]!.GetValue<string>() == "GET", "the App Service request method is GET");
    Host.Check(entry["status"]!.GetValue<int>() == 200, "the App Service endpoint answered 200");
    Host.Check(entry["query"]!.GetValue<string>().Contains("api-version=2019-08-01"), "the request names api-version 2019-08-01");

    // The documented response fields, each a string in the published sample.
    using var request = new HttpRequestMessage(HttpMethod.Get,
      $"{Host.AppServiceEndpoint}?resource={Uri.EscapeDataString(Host.KeyVault)}&api-version=2019-08-01");
    request.Headers.Add("X-IDENTITY-HEADER", host.HeaderValue);
    using var response = await Host.Http.SendAsync(request);
    Host.Check(response.StatusCode == HttpStatusCode.OK, "a documented App Service request gets 200");
    var body = (await response.Content.ReadFromJsonAsync<JsonObject>())!;
    foreach (var field in new[] { "access_token", "expires_on", "resource", "token_type", "client_id" })
      Host.Check(body[field]?.GetValueKind() == JsonValueKind.String, $"{field} is a string");
    Host.Check(body["client_id"]!.GetValue<string>() == host.SystemClient, "client_id is the identity's client ID");
    Host.Check(body["resource"]!.GetValue<string>() == Host.KeyVault, "resource echoes the request");
    Host.Check(long.Parse(body["expires_on"]!.GetValue<string>()) > DateTimeOffset.UtcNow.ToUnixTimeSeconds(), "expires_on is in the future");
    await host.Validate(body["access_token"]!.GetValue<string>(), host.SystemObject, host.SystemClient, Host.KeyVault);
  }

  // A request whose X-IDENTITY-HEADER isn't the host's IDENTITY_HEADER gets 403 and no token; the
  // same credential with the host's value then gets one.
  public static async Task test_app_service_wrong_header()
  {
    var host = await Host.Prepare(nameof(test_app_service_wrong_header), userAssigned: false);
    var wrong = await Child.Run("app-service", "system", Host.KeyVault + "/.default", host.HeaderValue + "-wrong", appService: true);
    Host.Check(!wrong.Ok, "the credential returned no token");
    Host.Check(wrong.Error is "AuthenticationFailedException" or "CredentialUnavailableException",
      $"the credential failed with an authentication exception, not {wrong.Error}");
    var refused = await host.LastEntry(new Uri(Host.AppServiceEndpoint).AbsolutePath);
    Host.Check(refused["status"]!.GetValue<int>() == 403, $"the endpoint answered 403, not {refused["status"]}");
    // Only Azure Double's request log says what answered.
    if (!AzureRun.Active)
      Host.Check(refused["answeredBy"]!.GetValue<string>() == "identity-header", "the header check answered");

    var right = await Child.Run("app-service", "system", Host.KeyVault + "/.default", host.HeaderValue, appService: true);
    Host.Check(right.Ok, "the same request with the host's IDENTITY_HEADER returned a token");
    await host.Validate(right.Token!, host.SystemObject, host.SystemClient, Host.KeyVault);
  }

  // A client ID that names no identity assigned to the host gets no token.
  public static async Task test_imds_unmatched_client_id()
  {
    var host = await Host.Prepare(nameof(test_imds_unmatched_client_id), userAssigned: true);
    var result = await Child.Run("imds", "client:" + Guid.NewGuid(), Host.KeyVault + "/.default", host.HeaderValue, appService: false);
    await host.CheckNoToken(result);
    var entry = await host.LastEntry("/metadata/identity/oauth2/token");
    Host.Check(entry["query"]!.GetValue<string>().Contains("client_id=REDACTED"), "the request names the identity by client_id");
  }

  // A host with no assigned identity gets no token.
  public static async Task test_imds_without_assignment()
  {
    var host = await Host.Prepare(nameof(test_imds_without_assignment), userAssigned: false, systemAssigned: false);
    var result = await Child.Run("imds", "system", Host.KeyVault + "/.default", host.HeaderValue, appService: false);
    await host.CheckNoToken(result);
  }

  // The token a system-assigned identity gets through IMDS is accepted by the product's Key Vault:
  // the released SecretClient, given the released ManagedIdentityCredential, sets and reads a secret.
  public static async Task test_imds_token_accepted_by_key_vault()
  {
    var host = await Host.Prepare(nameof(test_imds_token_accepted_by_key_vault), userAssigned: false);
    await host.GrantKeyVault(host.SystemObject, "set", "get");
    var result = await Child.Secret(host);
    Host.Check(result.Ok, $"the secret round trip through Key Vault succeeded ({result.Error})");
    // Key Vault's challenge named the resource for the vault's name, and the token Key Vault
    // accepted is for that resource: the client asked the credential for the challenged resource.
    Host.Check(result.Resource == host.Cloud.VaultResource, "Key Vault's challenge named the resource for the vault's name");
    Host.Check(result.Token is not null, "Key Vault accepted a bearer token");
    await host.Validate(result.Token!, host.SystemObject, host.SystemClient, host.Cloud.VaultResource);
    var entry = await host.LastEntry("/metadata/identity/oauth2/token");
    Host.Check(entry["method"]!.GetValue<string>() == "GET", "IMDS request method is GET");
    Host.Check(entry["status"]!.GetValue<int>() == 200, "IMDS answered 200");
    Host.Check(entry["query"]!.GetValue<string>().Contains("api-version=2018-02-01"), "IMDS request names api-version 2018-02-01");
  }
}

sealed class AssertionFailure(string message) : Exception(message);

// Requests holds what the child sent, only in a run against Azure, which has no request log.
sealed record Acquired(bool Ok, string? Token, string? Error, string? Resource = null, SentRequest[]? Requests = null);

// The addresses this run's product serves at. The product picks the authority's and the vault's
// ports when it starts, and the cloud field of the portal's /api/status names them: the authority's
// address and, for the wildcard Key Vault origin https://*.vault.azure-double.localhost:0, the
// vaults' DNS suffix with the port the product picked.
sealed record Cloud(string Authority, string VaultSuffix, string VaultName = Cloud.WildcardVaultName)
{
  // The vault's name under the wildcard origin: the Key Vault configuration's vaultName takes the
  // place of the *, and the product answers no other name.
  internal const string WildcardVaultName = "managed-identity";

  // The vault's address.
  internal string Vault => $"https://{VaultName}.{VaultSuffix}/";

  // The resource Key Vault names in its challenge for every vault under the wildcard origin: the
  // origin without its *. label, as every public-cloud vault shares https://vault.azure.net. The
  // vault's host is a subdomain of it, so the client's default challenge check accepts it.
  internal string VaultResource => $"https://{VaultSuffix}";

  internal static async Task<Cloud> Read()
  {
    var status = (await Host.Http.GetFromJsonAsync<JsonObject>(Host.Portal + "/api/status"))!;
    var cloud = status["cloud"] as JsonObject;
    var authority = cloud?["authority"]?.GetValue<string>();
    var suffix = cloud?["keyVaultDnsSuffix"]?.GetValue<string>();
    Host.Check(authority is not null && authority.StartsWith("http://localhost:", StringComparison.Ordinal),
      "/api/status names the authority's loopback address");
    Host.Check(suffix is not null && suffix.StartsWith("vault.azure-double.localhost:", StringComparison.Ordinal),
      "/api/status names the vaults' DNS suffix and port");
    return new Cloud(authority!, suffix!);
  }
}

sealed class Host
{
  internal static readonly HttpClient Http = new(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(30) };
  // The portal, at the port the acceptance check waits on. The product picks the authority's and
  // the vault's ports when it starts, and each test reads them from the portal (Cloud.Read).
  internal const string Portal = "http://localhost:7400";
  internal static string AppServiceEndpoint => AzureRun.AppServiceEndpoint ?? "http://169.254.169.254/MSI/token";
  internal const string KeyVault = "https://vault.azure.net";
  internal const string Management = "https://management.azure.com";
  // The product's installation root, which issues the vault's certificate. The client image copies
  // it here from the product image.
  internal const string ProductRoot = "/acceptance/product-root.pem";
  // Public first-party application IDs of the two resources.
  const string KeyVaultApp = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093";
  const string ManagementApp = "797f4846-ba00-4fd7-ba43-dac1f8f63013";

  internal string Tenant = "", SystemObject = "", SystemClient = "", UserObject = "", UserClient = "";
  internal string HeaderValue = "", Secret = "";
  internal Cloud Cloud = null!;
  // The service time the test stops the product's clock at, and checks each token's exp against.
  internal DateTimeOffset Instant;

  internal static void Check(bool condition, string what)
  {
    if (!condition) throw new AssertionFailure(what);
  }

  // A GUID derived from the run's seed, so every value is synthetic and differs between runs.
  static string Id(string seed, string test, string label)
  {
    var bytes = SHA256.HashData(Encoding.UTF8.GetBytes($"{seed}|{test}|{label}"))[..16];
    bytes[7] = (byte)((bytes[7] & 0x0F) | 0x40);
    bytes[8] = (byte)((bytes[8] & 0x3F) | 0x80);
    return new Guid(bytes).ToString();
  }

  // Replaces a management document, sending If-Match with the current ETag when one exists.
  static async Task Replace(string route, JsonObject document, string what)
  {
    using var current = await Http.GetAsync(route);
    using var put = new HttpRequestMessage(HttpMethod.Put, route)
    {
      Content = JsonContent.Create(new JsonObject { ["document"] = document }),
    };
    if (current.IsSuccessStatusCode && current.Headers.ETag is { } etag)
      put.Headers.TryAddWithoutValidation("If-Match", etag.Tag);
    using var configured = await Http.SendAsync(put);
    Check(configured.IsSuccessStatusCode, $"{what} answered {(int)configured.StatusCode}");
  }

  // Stops the product's service time at this client's current UTC instant, to the millisecond, so
  // the product issues and checks every token of the test at the instant the test chose.
  static async Task<DateTimeOffset> StopClock()
  {
    var instant = DateTimeOffset.FromUnixTimeMilliseconds(DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
    using (var stopped = await Http.PostAsJsonAsync(Portal + "/api/management/time/stop", new JsonObject()))
      Check(stopped.StatusCode == HttpStatusCode.OK, $"stopping the service time answered {(int)stopped.StatusCode}");
    var text = instant.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'", CultureInfo.InvariantCulture);
    using var set = await Http.PutAsJsonAsync(Portal + "/api/management/time", new JsonObject { ["instant"] = text });
    Check(set.StatusCode == HttpStatusCode.OK, $"setting the service time answered {(int)set.StatusCode}");
    var answer = (await set.Content.ReadFromJsonAsync<JsonObject>())!;
    Check(answer["mode"]?.GetValue<string>() == "overriddenStopped"
      && DateTimeOffset.Parse(answer["instant"]!.GetValue<string>(), CultureInfo.InvariantCulture) == instant,
      "the service time is stopped at the test's instant");
    return instant;
  }

  // Seeds a tenant through the management API and assigns the host's identities to it.
  internal static async Task<Host> Prepare(string test, bool userAssigned, bool systemAssigned = true)
  {
    if (AzureRun.Active) return AzureRun.Host();
    var seed = Guid.NewGuid().ToString();
    var header = Environment.GetEnvironmentVariable("IDENTITY_HEADER");
    Check(!string.IsNullOrEmpty(header), "the host sets IDENTITY_HEADER");
    var cloud = await Cloud.Read();
    var instant = await StopClock();
    var host = new Host
    {
      Cloud = cloud, Instant = instant,
      Tenant = Id(seed, test, "tenant"),
      SystemObject = Id(seed, test, "system-object"), SystemClient = Id(seed, test, "system-client"),
      UserObject = Id(seed, test, "user-object"), UserClient = Id(seed, test, "user-client"),
      HeaderValue = header!, Secret = "synthetic-" + Id(seed, test, "secret"),
    };
    var subscription = Id(seed, test, "subscription");
    var principals = new JsonArray
    {
      new JsonObject
      {
        ["id"] = host.SystemObject, ["appId"] = host.SystemClient, ["displayName"] = "vm-1",
        ["servicePrincipalType"] = "ManagedIdentity",
        ["alternativeNames"] = new JsonArray("isExplicit=False",
          $"/subscriptions/{subscription}/resourceGroups/mi/providers/Microsoft.Compute/virtualMachines/vm-1"),
      },
      new JsonObject
      {
        ["id"] = host.UserObject, ["appId"] = host.UserClient, ["displayName"] = "identity-1",
        ["servicePrincipalType"] = "ManagedIdentity",
        ["alternativeNames"] = new JsonArray("isExplicit=True",
          $"/subscriptions/{subscription}/resourceGroups/mi/providers/Microsoft.ManagedIdentity/userAssignedIdentities/identity-1"),
      },
      new JsonObject
      {
        // The local vault's challenge resource is a name of the same resource service principal.
        ["id"] = Id(seed, test, "key-vault"), ["appId"] = KeyVaultApp, ["displayName"] = "Azure Key Vault",
        ["servicePrincipalNames"] = new JsonArray(KeyVault, KeyVaultApp, cloud.VaultResource),
      },
      new JsonObject
      {
        ["id"] = Id(seed, test, "management"), ["appId"] = ManagementApp, ["displayName"] = "Windows Azure Service Management API",
        ["servicePrincipalNames"] = new JsonArray(Management + "/", "https://management.core.windows.net/", ManagementApp),
      },
    };
    var document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = host.Tenant, ["displayName"] = "Synthetic managed identity tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "synthetic.example", ["isDefault"] = true }),
      },
      ["servicePrincipals"] = principals,
    };
    using (var imported = await Http.PostAsJsonAsync(Portal + "/api/management/tenants", new { document }))
      Check(imported.IsSuccessStatusCode, $"tenant import answered {(int)imported.StatusCode}");

    // The host's identity assignment: which service principals this host's endpoints issue for.
    await Replace(Portal + "/api/management/managed-identity/configuration", new JsonObject
    {
      ["tenant"] = host.Tenant,
      ["systemAssigned"] = systemAssigned ? host.SystemObject : null,
      ["userAssigned"] = userAssigned ? new JsonArray(host.UserObject) : new JsonArray(),
    }, "managed identity configuration");
    return host;
  }

  // Configures the product's Key Vault for this tenant, the local authority, one grant and the vault's name.
  internal async Task GrantKeyVault(string objectId, params string[] permissions)
  {
    if (AzureRun.Active)
    {
      await AzureRun.WaitForRole(this);
      return;
    }
    await Replace(Portal + "/api/management/key-vault/configuration", new JsonObject
    {
      ["tenant"] = Tenant,
      ["authority"] = Cloud.Authority + "/",
      ["grants"] = new JsonObject { [objectId] = new JsonArray(permissions.Select(p => (JsonNode)p!).ToArray()) },
      ["vaultName"] = Cloud.VaultName,
    }, "Key Vault configuration");
  }

  // The client got no token because the IMDS endpoint answered 400.
  internal async Task CheckNoToken(Acquired result)
  {
    Check(!result.Ok, "the credential returned no token");
    Check(result.Error is "AuthenticationFailedException" or "CredentialUnavailableException",
      $"the credential failed with an authentication exception, not {result.Error}");
    var refused = await LastEntry("/metadata/identity/oauth2/token");
    Check(refused["status"]!.GetValue<int>() == 400, $"IMDS answered 400, not {refused["status"]}");
  }

  // The newest request-log entry for the managed identity listener at this path.
  internal async Task<JsonObject> LastEntry(string path)
  {
    if (AzureRun.Active) return AzureRun.LastEntry(path);
    var entries = (await Http.GetFromJsonAsync<JsonArray>(Portal + "/api/management/requests?host=managedIdentity"))!;
    var entry = entries.LastOrDefault(e => e!["path"]?.GetValue<string>() == path);
    Check(entry != null, $"the request log has a managed identity request at {path}");
    return entry!.AsObject();
  }

  // Validates the token as the resource would: signature against the authority's published keys,
  // issuer, audience and lifetime, then that it expires after the test's instant, then the identity
  // claims. A v1.0 token's audience can be the resource or its application ID. Azure Double sends the
  // first, and Azure sends the second for Key Vault:
  // https://learn.microsoft.com/en-us/entra/identity-platform/access-token-claims-reference
  // Reading the metadata over plain HTTP from a loopback authority is for this emulator only.
  internal async Task Validate(string token, string objectId, string clientId, string resource)
  {
    var metadata = (await Http.GetFromJsonAsync<JsonObject>($"{Cloud.Authority}/{Tenant}/.well-known/openid-configuration"))!;
    var issuer = metadata["issuer"]!.GetValue<string>();
    Check(issuer == $"https://sts.windows.net/{Tenant}/", "the v1 metadata names the tenant's sts.windows.net issuer");
    var keysUri = metadata["jwks_uri"]!.GetValue<string>();
    if (AzureRun.Active) Check(keysUri.StartsWith(Cloud.Authority + "/", StringComparison.Ordinal), "the authority publishes the signing keys");
    else Check(new Uri(keysUri).IsLoopback, "the signing keys are published on loopback");
    var keys = new JsonWebKeySet(await Http.GetStringAsync(keysUri));
    var parameters = new TokenValidationParameters
    {
      ValidateIssuerSigningKey = true, RequireSignedTokens = true, IssuerSigningKeys = keys.GetSigningKeys(),
      ValidAlgorithms = [SecurityAlgorithms.RsaSha256],
      ValidateIssuer = true, ValidIssuer = issuer,
      ValidateAudience = true, ValidAudience = AzureRun.Active ? KeyVaultApp : resource,
      ValidateLifetime = true, RequireExpirationTime = true, ClockSkew = TimeSpan.FromMinutes(5),
    };
    var result = await new JsonWebTokenHandler().ValidateTokenAsync(token, parameters);
    Check(result.IsValid, $"the token validates ({result.Exception?.GetType().Name})");
    var jwt = (JsonWebToken)result.SecurityToken;
    Check(long.Parse(jwt.GetClaim("exp").Value, CultureInfo.InvariantCulture) > Instant.ToUnixTimeSeconds(),
      "the token's exp is after the test's instant");
    Check(jwt.GetClaim("ver").Value == "1.0", "ver is 1.0");
    Check(jwt.GetClaim("tid").Value == Tenant, "tid is the tenant");
    Check(jwt.GetClaim("oid").Value == objectId, "oid is the identity's service principal");
    Check(jwt.GetClaim("appid").Value == clientId, "appid is the identity's client ID");
  }
}

static class Child
{
  static readonly string[] Sources =
    ["IDENTITY_ENDPOINT", "IDENTITY_HEADER", "MSI_ENDPOINT", "MSI_SECRET", "IMDS_ENDPOINT",
     "IDENTITY_SERVER_THUMBPRINT", "AZURE_POD_IDENTITY_AUTHORITY_HOST", "AZURE_CLIENT_ID"];

  // Runs one token request in a fresh process with only the settings its host would have.
  internal static Task<Acquired> Run(string source, string identity, string scope, string header, bool appService) =>
    Start(source, ["--acquire", identity, scope], appService ? header : null);

  // Runs the Key Vault round trip in a fresh process with a VM's settings: no App Service variables.
  internal static Task<Acquired> Secret(Host host) => Start("key-vault", ["--secret", host.Cloud.Vault, host.Secret], null);

  static async Task<Acquired> Start(string source, string[] arguments, string? appServiceHeader)
  {
    var output = Path.Combine(Path.GetTempPath(), "mi-" + Guid.NewGuid().ToString("N") + ".json");
    var start = new ProcessStartInfo("dotnet")
    {
      RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false,
    };
    start.ArgumentList.Add(typeof(Child).Assembly.Location);
    foreach (var argument in arguments.Append(output)) start.ArgumentList.Add(argument);
    foreach (var name in Sources) start.Environment.Remove(name);
    if (appServiceHeader is not null)
    {
      start.Environment["IDENTITY_ENDPOINT"] = Host.AppServiceEndpoint;
      start.Environment["IDENTITY_HEADER"] = appServiceHeader;
    }
    using var process = Process.Start(start)!;
    var stdout = process.StandardOutput.ReadToEndAsync();
    var stderr = process.StandardError.ReadToEndAsync();
    if (!process.WaitForExit(120_000)) { process.Kill(true); throw new AssertionFailure($"the {source} request timed out"); }
    var label = arguments[0] == "--acquire" ? arguments[1].Split(':')[0] : "secret";
    Console.WriteLine($"  {source} {label}: exit {process.ExitCode} {(await stdout).Trim()}");
    var log = (await stderr).Trim();
    if (log.Length > 0) Console.WriteLine("  " + log.Replace("\n", "\n  "));
    Host.Check(File.Exists(output), "the child wrote its result");
    var result = JsonSerializer.Deserialize<Acquired>(await File.ReadAllTextAsync(output))!;
    File.Delete(output);
    AzureRun.Requests.AddRange(result.Requests ?? []);
    return result;
  }

  // The child: one ManagedIdentityCredential.GetTokenAsync call with this process's environment.
  internal static async Task<int> Acquire(string identity, string scope, string output)
  {
    var id = identity == "system"
      ? ManagedIdentityId.SystemAssigned
      : ManagedIdentityId.FromUserAssignedClientId(identity["client:".Length..]);
    var requests = AzureRun.Record();
    Acquired result;
    try
    {
      var credential = new ManagedIdentityCredential(id);
      using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(90));
      var token = await credential.GetTokenAsync(new TokenRequestContext([scope]), cancel.Token);
      Host.Check(token.ExpiresOn > DateTimeOffset.UtcNow, "the token expires in the future");
      result = new Acquired(true, token.Token, null);
      Console.WriteLine("token");
    }
    catch (Exception error)
    {
      result = new Acquired(false, null, error.GetType().Name);
      Console.WriteLine("no token: " + error.GetType().Name);
    }
    await File.WriteAllTextAsync(output, JsonSerializer.Serialize(result with { Requests = requests?.ToArray() }));
    return 0;
  }

  // The child: SecretClient with the released ManagedIdentityCredential sets a secret, then reads it
  // back, with the client's default challenge checks.
  internal static async Task<int> RoundTripSecret(string vault, string value, string output)
  {
    var requests = AzureRun.Record();
    var observer = new VaultObserver(AzureRun.Active ? new SocketsHttpHandler { UseProxy = false } : Loopback());
    using var http = new HttpClient(observer) { Timeout = TimeSpan.FromSeconds(30) };
    Acquired result;
    try
    {
      var options = new SecretClientOptions { Transport = new HttpClientTransport(http) };
      var client = new SecretClient(new Uri(vault), new ManagedIdentityCredential(ManagedIdentityId.SystemAssigned), options);
      using var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(100));
      await client.SetSecretAsync("managed-identity-acceptance", value, cancel.Token);
      KeyVaultSecret read = await client.GetSecretAsync("managed-identity-acceptance", cancellationToken: cancel.Token);
      Host.Check(read.Value == value, "the secret reads back unchanged");
      result = new Acquired(true, observer.Accepted, null, observer.Resource);
      Console.WriteLine("secret round trip");
    }
    catch (Exception error)
    {
      result = new Acquired(false, observer.Accepted, error.GetType().Name, observer.Resource);
      Console.WriteLine("no round trip: " + error.GetType().Name);
    }
    await File.WriteAllTextAsync(output, JsonSerializer.Serialize(result with { Requests = requests?.ToArray() }));
    return 0;
  }

  // The vault's transport, as the Key Vault acceptance tests build it. It trusts only the product's
  // installation root and keeps the certificate checks on: the chain, the host name and the dates.
  // It doesn't check revocation, which .NET's TLS client also skips by default. A name under
  // .localhost connects to the loopback address, because the client container has no resolver
  // entry for it, and any other name is refused.
  static SocketsHttpHandler Loopback()
  {
    var policy = new X509ChainPolicy
    {
      TrustMode = X509ChainTrustMode.CustomRootTrust,
      RevocationMode = X509RevocationMode.NoCheck,
    };
    policy.CustomTrustStore.Add(X509Certificate2.CreateFromPem(File.ReadAllText(Host.ProductRoot)));
    return new SocketsHttpHandler
    {
      UseProxy = false,
      ConnectCallback = async (context, cancellationToken) =>
      {
        var name = context.DnsEndPoint.Host;
        if (!name.EndsWith(".localhost", StringComparison.OrdinalIgnoreCase))
          throw new InvalidOperationException("The vault transport connects only .localhost names.");
        var socket = new Socket(SocketType.Stream, ProtocolType.Tcp);
        try
        {
          await socket.ConnectAsync(IPAddress.Loopback, context.DnsEndPoint.Port, cancellationToken);
          return new NetworkStream(socket, ownsSocket: true);
        }
        catch { socket.Dispose(); throw; }
      },
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = policy },
    };
  }

  // Records what Key Vault sent and accepted, so the parent can check the token as the resource
  // would: the resource in Key Vault's bearer challenge, and the bearer token of the last request
  // Key Vault answered with success. It changes no request or response.
  sealed class VaultObserver(HttpMessageHandler inner) : DelegatingHandler(inner)
  {
    internal string? Resource, Accepted;

    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      var response = await base.SendAsync(request, cancellationToken);
      if (response.IsSuccessStatusCode && request.Headers.Authorization is { Scheme: "Bearer", Parameter: { } token })
        Accepted = token;
      foreach (var challenge in response.Headers.WwwAuthenticate)
        if (challenge is { Scheme: "Bearer", Parameter: { } parameters }
            && Regex.Match(parameters, "(?:^|,)\\s*resource=\"([^\"]*)\"") is { Success: true } match)
          Resource = match.Groups[1].Value;
      return response;
    }
  }
}
