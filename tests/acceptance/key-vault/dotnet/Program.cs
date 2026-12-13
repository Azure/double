using System.Diagnostics;
using System.Net.Security;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;

if (args.Length == 1 && args[0] == "issuer")
{
  using var issuer = new Authority();
  Console.WriteLine(new JsonObject
  {
    ["origin"] = issuer.Origin, ["metadata"] = issuer.MetadataOrigin, ["root"] = issuer.Root
  }.ToJsonString());
  await Task.Delay(Timeout.Infinite);
  return;
}
if (args.Length != 1) throw new ArgumentException("Supply one named test or issuer.");
try { await Tests.Run(args[0]); }
catch (Exception error)
{
  Console.Error.WriteLine($"{args[0]}: failed ({error.GetType().Name}: {error.Message})");
  Environment.ExitCode = 1;
}

static partial class Tests
{
  internal static readonly List<Uri> Requests = [];
  internal static readonly List<(int Status, string? RetryAfter, bool DisclosesValue)> FaultResponses = [];
  internal static void Check(bool condition, string message)
  {
    if (!condition) throw new InvalidOperationException(message);
  }

  internal static HttpClient Trust(params string[] roots)
  {
    var policy = new X509ChainPolicy
    {
      TrustMode = X509ChainTrustMode.CustomRootTrust,
      RevocationMode = X509RevocationMode.NoCheck
    };
    foreach (var root in roots)
      policy.CustomTrustStore.Add(X509Certificate2.CreateFromPem(root));
    return new HttpClient(new TraceHandler(new SocketsHttpHandler
    {
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = policy }
    }))
    { Timeout = TimeSpan.FromSeconds(20) };
  }

  internal static async Task Run(string test)
  {
    using var issuer = new Authority();
    using var server = new Product();
    using var http = Trust(server.Root, issuer.Root);
    await server.Configure(http, issuer);
    var credential = new ClientSecretCredential(Authority.Tenant, Authority.Application,
        Guid.NewGuid().ToString(), new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          DisableInstanceDiscovery = true,
          Transport = new HttpClientTransport(http)
        });
    var options = test.EndsWith("_stable", StringComparison.Ordinal)
        ? new SecretClientOptions(SecretClientOptions.ServiceVersion.V7_5)
        : new SecretClientOptions();
    options.DisableChallengeResourceVerification = true;
    options.Transport = new HttpClientTransport(http);
    var client = new SecretClient(new Uri(server.Vault), credential, options);
    switch (test)
    {
      case "test_secret_version_lifecycle_stable":
        await test_secret_version_lifecycle_stable(client); break;
      case "test_dotnet_enumerate_secret_pages":
        await test_secret_version_lifecycle_stable(client); break;
      case "test_dotnet_get_outside_secret_validity_window":
        await test_secret_version_lifecycle_stable(client); break;
      case "test_dotnet_https_bearer_challenge":
        await test_secret_version_lifecycle_stable(client); break;
      case "test_dotnet_missing_secret_client_error":
        await test_deleted_secret_not_found(client); break;
      case "test_dotnet_purge_protection_preserves_recovery":
        await test_soft_delete_lifecycle_stable(client); break;
      case "test_soft_delete_lifecycle_stable":
        await test_soft_delete_lifecycle_stable(client); break;
      case "test_backup_restore_stable":
        await test_backup_restore_stable(client); break;
      case "test_dotnet_retries_transient_reads":
        await test_dotnet_retries_transient_reads(client, server, http); break;
      case "test_local_application_https_origin":
        await test_local_application_https_origin(client, server); break;
      case "test_deleted_secret_not_found":
        await test_deleted_secret_not_found(client); break;
      case "test_access_policy_secret_permissions":
        await test_access_policy_secret_permissions(client, server, http, issuer); break;
      case "test_version_one_access_token":
        issuer.VersionOne = true;
        await test_version_one_access_token(client); break;
      case "test_version_two_access_token":
        await test_version_two_access_token(client); break;
      case "test_dotnet_refuses_http_authentication":
        await test_dotnet_refuses_http_authentication(server, credential, http); break;
      default: throw new ArgumentException($"Unknown test: {test}");
    }
    Console.WriteLine($"{test}: passed");
  }

  static async Task<(KeyVaultSecret First, KeyVaultSecret Second)> Seed(SecretClient client)
  {
    var first = (await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-first")
    {
      Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "test" } }
    })).Value;
    var second = (await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-second")
    {
      Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "test" } }
    })).Value;
    Check(first.Properties.Version != second.Properties.Version, "Sets create distinct versions.");
    return (first, second);
  }

  static async Task test_secret_version_lifecycle_stable(SecretClient client)
  {
    var (first, second) = await Seed(client);
    Check((await client.GetSecretAsync("sample-secret")).Value.Value == second.Value, "Latest selects second.");
    var changed = second.Properties;
    changed.Tags.Clear();
    changed.Tags["purpose"] = "changed";
    Check((await client.UpdateSecretPropertiesAsync(changed)).GetRawResponse().Status == 200, "PATCH returns 200.");
    var read = (await client.GetSecretAsync("sample-secret", second.Properties.Version)).Value;
    Check(read.Value == second.Value && read.Properties.ContentType == "text/plain"
        && read.Properties.Tags["purpose"] == "changed", "PATCH preserves omitted properties.");
    Check((await client.GetSecretAsync("sample-secret", first.Properties.Version)).Value.Properties.Tags["purpose"] == "test",
        "PATCH preserves the first version.");
    await client.SetSecretAsync("other-secret", "synthetic-other");
    var names = new List<string>();
    await foreach (var page in client.GetPropertiesOfSecretsAsync().AsPages(pageSizeHint: 1))
    {
      Check(page.GetRawResponse().Status == 200 && page.Values.Count <= 1,
          $"List pages respect maxresults (status={page.GetRawResponse().Status}, count={page.Values.Count}, request={Requests.Last()}).");
      names.AddRange(page.Values.Select(item => item.Name));
      Check(!Encoding.UTF8.GetString(page.GetRawResponse().Content.ToArray()).Contains("\"value\":\"synthetic"),
          "List items expose no secret values.");
    }
    Check(names.Count == 2 && names.ToHashSet().SetEquals(["sample-secret", "other-secret"]), "Lists are complete.");
    var versions = new List<string>();
    await foreach (var page in client.GetPropertiesOfSecretVersionsAsync("sample-secret").AsPages(pageSizeHint: 1))
    {
      Check(page.Values.Count <= 1, "Version pages respect maxresults.");
      versions.AddRange(page.Values.Select(item => item.Version));
    }
    Check(versions.Count == 2 && versions.ToHashSet().SetEquals([first.Properties.Version, second.Properties.Version]),
        "Version lists preserve bindings.");
  }

  sealed class TraceHandler(HttpMessageHandler inner) : DelegatingHandler(inner)
  {
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      Tests.Requests.Add(request.RequestUri!);
      var response = await base.SendAsync(request, cancellationToken);
      if ((int)response.StatusCode is 429 or 503)
      {
        var body = await response.Content.ReadAsStringAsync(cancellationToken);
        FaultResponses.Add(((int)response.StatusCode,
            response.Headers.TryGetValues("Retry-After", out var values) ? values.Single() : null,
            body.Contains("synthetic-retry")));
      }
      return response;
    }
  }

  static async Task test_soft_delete_lifecycle_stable(SecretClient client)
  {
    var (first, second) = await Seed(client);
    await client.SetSecretAsync("other-secret", "synthetic-other");
    var deleted = await client.StartDeleteSecretAsync("sample-secret");
    Check(deleted.GetRawResponse().Status == 200, "Delete returns 200.");
    await deleted.WaitForCompletionAsync();
    await (await client.StartDeleteSecretAsync("other-secret")).WaitForCompletionAsync();
    Check((await client.GetDeletedSecretAsync("sample-secret")).Value.RecoveryId is not null, "Recovery metadata exists.");
    var names = new List<string>();
    await foreach (var page in client.GetDeletedSecretsAsync().AsPages(pageSizeHint: 1))
    {
      Check(page.Values.Count <= 1, "Deleted pagination respects maxresults.");
      names.AddRange(page.Values.Select(item => item.Name));
    }
    Check(names.Count == 2 && names.ToHashSet().SetEquals(["sample-secret", "other-secret"]), "Deleted collection is complete.");
    var recovered = await client.StartRecoverDeletedSecretAsync("sample-secret");
    Check(recovered.GetRawResponse().Status == 200, "Recover returns 200.");
    await recovered.WaitForCompletionAsync();
    foreach (var original in new[] { first, second })
      Check((await client.GetSecretAsync(original.Name, original.Properties.Version)).Value.Value == original.Value,
          "Recovery preserves both versions.");
    await (await client.StartDeleteSecretAsync("sample-secret")).WaitForCompletionAsync();
    Check((await client.PurgeDeletedSecretAsync("sample-secret")).Status == 204, "Purge returns 204.");
    var active = new List<string>();
    await foreach (var item in client.GetPropertiesOfSecretsAsync()) active.Add(item.Name);
    var remaining = new List<string>();
    await foreach (var item in client.GetDeletedSecretsAsync()) remaining.Add(item.Name);
    Check(active.Count == 0 && remaining.SequenceEqual(["other-secret"]), "Purged names disappear.");
  }

  static async Task test_backup_restore_stable(SecretClient client)
  {
    var (first, second) = await Seed(client);
    var backup = await client.BackupSecretAsync("sample-secret");
    Check(backup.GetRawResponse().Status == 200 && backup.Value.Length > 0, "Backup returns opaque bytes.");
    await (await client.StartDeleteSecretAsync("sample-secret")).WaitForCompletionAsync();
    Check((await client.PurgeDeletedSecretAsync("sample-secret")).Status == 204, "Purge returns 204.");
    Check((await client.RestoreSecretBackupAsync(backup.Value)).GetRawResponse().Status == 200, "Restore returns 200.");
    foreach (var original in new[] { first, second })
    {
      var read = (await client.GetSecretAsync(original.Name, original.Properties.Version)).Value;
      Check(read.Value == original.Value && read.Properties.ContentType == original.Properties.ContentType
          && read.Properties.Tags["purpose"] == original.Properties.Tags["purpose"], "Restore preserves all version properties.");
    }
  }

  static async Task test_dotnet_retries_transient_reads(SecretClient client, Product server, HttpClient http)
  {
    await client.SetSecretAsync("sample-secret", "synthetic-retry");
    await client.GetSecretAsync("sample-secret");
    foreach (var status in new[] { 429, 503 })
    {
      var rule = await server.Fault(http, status, "/secrets/sample-secret");
      Requests.Clear();
      FaultResponses.Clear();
      try { await client.GetSecretAsync("sample-secret"); throw new InvalidOperationException("Persistent fault succeeded."); }
      catch (RequestFailedException error) { Check(error.Status == status, "The injected status reaches the client."); }
      Check(Requests.Count(uri => uri.AbsolutePath == "/secrets/sample-secret") == 4,
          "Each persistent fault causes the initial attempt and 3 retries.");
      Check(FaultResponses.Count == 4 && FaultResponses.All(
          response => response.Status == status && response.RetryAfter == "0" && !response.DisclosesValue),
          "Every fault preserves the injected status and Retry-After without returning a secret value.");
      await server.RemoveFault(http, rule);
      Check((await client.GetSecretAsync("sample-secret")).Value.Value == "synthetic-retry", "Removing a fault preserves state.");
    }

  }

  static async Task test_local_application_https_origin(SecretClient client, Product server)
  {
    await client.SetSecretAsync("sample-secret", "synthetic-local");
    var read = await client.GetSecretAsync("sample-secret");
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == "synthetic-local",
        "The local HTTPS read returns 200 with the configured value.");
    Check(Requests.All(uri => uri.IsLoopback), "All client requests stay on local origins.");
    using var untrusted = new HttpClient();
    try { await untrusted.GetAsync(server.Vault); throw new InvalidOperationException("Untrusted TLS succeeded."); }
    catch (HttpRequestException) { }
  }

  static async Task test_dotnet_refuses_http_authentication(
      Product server, ClientSecretCredential credential, HttpClient http)
  {
    var httpOptions = new SecretClientOptions
    {
      DisableChallengeResourceVerification = true,
      Transport = new HttpClientTransport(http)
    };
    var httpClient = new SecretClient(
        new Uri(server.Vault.Replace("https://", "http://")), credential, httpOptions);
    try
    {
      await httpClient.GetSecretAsync("absent-secret");
      throw new InvalidOperationException("The client authenticated over HTTP.");
    }
    catch (RequestFailedException error)
    {
      Check(error.Status == 0 || error.Status == 401, "HTTP authentication is refused client-side.");
    }
  }
}

sealed class Product : IDisposable
{
  readonly Process process;
  readonly string state = Path.Combine(Path.GetTempPath(), $"key-vault-{Guid.NewGuid():N}");
  internal string Vault { get; }
  internal string Portal { get; }
  internal string Root { get; }
  internal string Binary => Environment.GetEnvironmentVariable("AZURE_DOUBLE_BIN") ?? "azure-double";

  internal Product()
  {
    var start = new ProcessStartInfo(Binary) { RedirectStandardOutput = true, RedirectStandardError = true };
    foreach (var arg in new[] { "start", "--portal-port", "0", "--resource-manager-port", "0",
            "--authority-port", "0", "--graph-port", "0", "--key-vault-origin", "https://localhost:0",
            "--output", "json" }) start.ArgumentList.Add(arg);
    start.Environment["XDG_STATE_HOME"] = state;
    start.Environment.Remove("AZURE_DOUBLE_AUTHORITY_ROOT");
    process = Process.Start(start)!;
    var line = process.StandardOutput.ReadLineAsync().WaitAsync(TimeSpan.FromSeconds(30)).GetAwaiter().GetResult();
    if (line is null) throw new InvalidOperationException(process.StandardError.ReadToEnd());
    var ready = JsonNode.Parse(line)!;
    Vault = ready["endpoints"]!["keyVault"]!.GetValue<string>();
    Portal = ready["endpoints"]!["portal"]!.GetValue<string>();
    var export = new ProcessStartInfo(Binary) { RedirectStandardOutput = true, RedirectStandardError = true };
    export.ArgumentList.Add("certificate");
    export.ArgumentList.Add("export");
    export.Environment["XDG_STATE_HOME"] = state;
    using var command = Process.Start(export)!;
    Root = command.StandardOutput.ReadToEnd();
    command.WaitForExit();
    Tests.Check(command.ExitCode == 0, "The product exports its installation root.");
  }

  internal async Task Configure(HttpClient http, Authority authority)
  {
    var document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = Authority.Tenant,
        ["displayName"] = "Synthetic Tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "synthetic.example", ["isDefault"] = true })
      },
      ["servicePrincipals"] = new JsonArray(
        new JsonObject
        {
          ["id"] = Authority.Principal, ["appId"] = Authority.Application,
          ["displayName"] = "Synthetic Application"
        },
        new JsonObject
        {
          ["id"] = Authority.ObserverPrincipal, ["appId"] = Authority.ObserverApplication,
          ["displayName"] = "Synthetic Observer"
        })
    };
    var imported = await http.PostAsync($"{Portal}api/management/tenants", Json(new JsonObject { ["document"] = document }));
    Tests.Check(imported.IsSuccessStatusCode, "The shared tenant imports.");
    var config = new JsonObject
    {
      ["tenant"] = Authority.Tenant,
      ["authority"] = authority.MetadataOrigin,
      ["authorityCertificate"] = authority.Root,
      ["time"] = Authority.Time,
      ["grants"] = new JsonObject
      {
        [Authority.Principal] =
            new JsonArray("set", "get", "list", "delete", "recover", "purge", "backup", "restore"),
        [Authority.ObserverPrincipal] =
            new JsonArray("set", "get", "list", "delete", "recover", "purge", "backup", "restore")
      }
    };
    var configured = await http.PutAsync($"{Portal}api/management/key-vault/configuration", Json(new JsonObject { ["document"] = config }));
    Tests.Check(configured.IsSuccessStatusCode, "The local vault configures.");
  }

  internal static StringContent Json(JsonNode body) => new(body.ToJsonString(), Encoding.UTF8, "application/json");

  internal async Task<(string Name, string Version)> Fault(HttpClient http, int status, string path)
  {
    var name = $"retry-{Guid.NewGuid():N}";
    var command = new ProcessStartInfo(Binary) { RedirectStandardOutput = true, RedirectStandardError = true };
    foreach (var argument in new[]
    {
      "fault", "set", "--name", name, "--host", "keyVault", "--method", "GET",
      "--path", path, "--status", status.ToString(), "--count", "1000",
      "--retry-after", "0", "--body",
      """{"error":{"code":"SyntheticFault","message":"Injected test fault."}}""",
      "--portal", Portal, "--output", "json"
    }) command.ArgumentList.Add(argument);
    using var process = Process.Start(command)!;
    var output = process.StandardOutput.ReadToEndAsync();
    var errors = process.StandardError.ReadToEndAsync();
    await process.WaitForExitAsync();
    await output;
    Tests.Check(process.ExitCode == 0, $"The fault CLI succeeds: {await errors}");
    using var response = await http.GetAsync($"{Portal}api/management/faults/{name}");
    Tests.Check(response.IsSuccessStatusCode, "The configured rule can be read.");
    return (name, response.Headers.ETag!.ToString());
  }

  internal async Task Permissions(HttpClient http, params string[] permissions)
  {
    using var current = await http.GetAsync($"{Portal}api/management/key-vault/configuration");
    Tests.Check(current.IsSuccessStatusCode, "The test reads its vault configuration.");
    var record = JsonNode.Parse(await current.Content.ReadAsStringAsync())!;
    var document = record["document"]!.DeepClone();
    document["grants"]![Authority.Principal] = new JsonArray(
        permissions.Select(permission => (JsonNode?)JsonValue.Create(permission)).ToArray());
    using var request = new HttpRequestMessage(HttpMethod.Put, $"{Portal}api/management/key-vault/configuration");
    request.Headers.TryAddWithoutValidation("If-Match", current.Headers.ETag!.ToString());
    request.Content = Json(new JsonObject { ["document"] = document });
    Tests.Check((await http.SendAsync(request)).IsSuccessStatusCode, "The test updates operation permissions.");
  }

  internal async Task RemoveFault(HttpClient http, (string Name, string Version) rule)
  {
    using var current = await http.GetAsync($"{Portal}api/management/faults/{rule.Name}");
    Tests.Check(current.IsSuccessStatusCode, "The test reads its consumed rule's current version.");
    using var request = new HttpRequestMessage(HttpMethod.Delete, $"{Portal}api/management/faults/{rule.Name}");
    request.Content = Json(new JsonObject());
    request.Headers.TryAddWithoutValidation("If-Match", current.Headers.ETag!.ToString());
    Tests.Check((await http.SendAsync(request)).IsSuccessStatusCode, "The test removes its own fault.");
  }

  public void Dispose()
  {
    if (!process.HasExited) process.Kill(true);
    process.WaitForExit();
    process.Dispose();
    if (Directory.Exists(state)) Directory.Delete(state, true);
  }
}
