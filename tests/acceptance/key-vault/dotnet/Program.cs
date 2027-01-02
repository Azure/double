using System.Diagnostics;
using System.Net.Security;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;

if (args.Length is 1 or 2 && args[0] is "issuer" or "issuer-oidc")
{
  using var issuer = new Authority { LocalOidc = args[0] == "issuer-oidc" };
  Console.WriteLine(new JsonObject
  {
    ["origin"] = issuer.Origin,
    ["credentialAuthority"] = issuer.CredentialAuthority,
    ["metadata"] = issuer.MetadataOrigin,
    ["root"] = issuer.Root,
    ["hostCertificate"] = args.Length == 2 ? issuer.ExportHostCertificate(args[1]) : null
  }.ToJsonString());
  await Task.Delay(Timeout.Infinite);
  return;
}
if (args is ["--results", var results])
{
  await Tests.RunOnAzure(results);
  return;
}
if (args.Length != 1) throw new ArgumentException("Supply one named test, issuer, or --results and a path.");
try
{
  if (args[0] == "test_certificate_trace") await Tests.TestCertificateTrace();
  else if (args[0] == "test_azure_case_answers") await Tests.TestAzureCaseAnswers();
  else
  {
    await Tests.Run(args[0]);
    Tests.WriteExchanges();
  }
}
catch (Exception error)
{
  if (args[0] is "test_dotnet_certificate_client_credentials" or "test_dotnet_unregistered_certificate")
    Console.Error.WriteLine($"{args[0]}: failed ({error.GetType().Name})");
  else
    Console.Error.WriteLine($"{args[0]}: failed ({error.GetType().Name}: {error.Message})");
  Environment.ExitCode = 1;
}

static partial class Tests
{
  internal static readonly List<Uri> Requests = [];
  internal static readonly List<(int Status, string? RetryAfter, bool DisclosesValue)> FaultResponses = [];
  internal static readonly List<(Uri Uri, string Method, bool Authenticated, int Status, string? Challenge)> Responses = [];
  internal static readonly List<(int Status, bool Envelope)> ErrorResponses = [];
  internal static readonly List<(string Path, string? Scope)> TokenRequests = [];
  // Each connection the acceptance transport opened, by the address it reached.
  internal static readonly List<IPEndPoint> Connections = [];

  // The tests that run with every API version.
  static readonly Dictionary<string, Func<SecretClient, Task>> VersionedTests = new()
  {
    [nameof(test_secret_version_lifecycle_stable)] = test_secret_version_lifecycle_stable,
    [nameof(test_soft_delete_lifecycle_stable)] = test_soft_delete_lifecycle_stable,
    [nameof(test_backup_restore_stable)] = test_backup_restore_stable,
    [nameof(test_dotnet_enumerate_secret_pages)] = test_dotnet_enumerate_secret_pages
  };

  internal static void Check(bool condition, string message)
  {
    if (!condition) throw new InvalidOperationException(message);
  }

  internal static HttpClient Trust(params string[] roots) => Trust(new TraceHandler(), roots);

  internal static HttpClient Trust(DelegatingHandler observer, params string[] roots)
  {
    var policy = new X509ChainPolicy
    {
      TrustMode = X509ChainTrustMode.CustomRootTrust,
      RevocationMode = X509RevocationMode.NoCheck
    };
    foreach (var root in roots)
      policy.CustomTrustStore.Add(X509Certificate2.CreateFromPem(root));
    observer.InnerHandler = new SocketsHttpHandler
    {
      UseProxy = false,
      ConnectCallback = async (context, cancellationToken) =>
      {
        var host = context.DnsEndPoint.Host;
        if (host != "localhost" && !host.EndsWith(".localhost", StringComparison.OrdinalIgnoreCase)
            && !(IPAddress.TryParse(host, out var address) && IPAddress.IsLoopback(address)))
          throw new InvalidOperationException("Acceptance transport accepts only loopback URLs.");
        var socket = new Socket(SocketType.Stream, ProtocolType.Tcp);
        try
        {
          await socket.ConnectAsync(IPAddress.Loopback, context.DnsEndPoint.Port, cancellationToken);
          lock (Connections) Connections.Add((IPEndPoint)socket.RemoteEndPoint!);
          return new NetworkStream(socket, ownsSocket: true);
        }
        catch { socket.Dispose(); throw; }
      },
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = policy }
    };
    return new HttpClient(observer)
    { Timeout = TimeSpan.FromSeconds(20) };
  }

  internal static async Task Run(string test)
  {
    using var issuer = new Authority();
    // The certificate cases sign in at the product's own authority, so only they start it.
    using var server = new Product(issuer, signIn: test is "test_dotnet_certificate_client_credentials"
        or "test_dotnet_unregistered_certificate");
    using var http = Trust(server.Root, issuer.Root);
    await server.Configure(http, issuer);
    var credential = new ClientSecretCredential(Authority.Tenant, Authority.Application,
        Guid.NewGuid().ToString(), new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          Transport = new HttpClientTransport(http)
        });
    var options = new SecretClientOptions();
    options.Transport = new HttpClientTransport(http);
    options.Retry.MaxRetries = 3;
    var client = new SecretClient(new Uri(server.Vault), credential, options);
    RecordVault(new Uri(server.Vault), Authority.Tenant);
    if (KeyTests.TryGetValue(test, out var keyTest) || CertificateTests.TryGetValue(test, out keyTest))
    {
      await keyTest(server, http, issuer, credential);
      Console.WriteLine($"{test}: passed");
      return;
    }
    if (VersionedTests.TryGetValue(test, out var versioned))
    {
      await EachVersion(client, version => new SecretClient(new Uri(server.Vault), credential,
          new SecretClientOptions(version) { Transport = new HttpClientTransport(http) }), versioned);
      Console.WriteLine($"{test}: passed");
      return;
    }
    switch (test)
    {
      case "test_dotnet_get_outside_secret_validity_window":
        await test_dotnet_get_outside_secret_validity_window(client); break;
      case "test_dotnet_https_bearer_challenge":
        await test_dotnet_https_bearer_challenge(client, VaultAudience(server),
            $"{issuer.MetadataOrigin}{Authority.Tenant}"); break;
      case "test_dotnet_default_challenge_verification_needs_a_subdomain_host":
        await test_dotnet_default_challenge_verification_needs_a_subdomain_host(server, credential, http); break;
      case "test_dotnet_missing_secret_client_error":
        await test_dotnet_missing_secret_client_error(client); break;
      case "test_dotnet_purge_protection_preserves_recovery":
        await test_dotnet_purge_protection_preserves_recovery(client, server, http); break;
      case "test_dotnet_disabled_secret_transition":
        await test_dotnet_disabled_secret_transition(client); break;
      case "test_dotnet_malformed_backup_error":
        await test_dotnet_malformed_backup_error(client); break;
      case "test_dotnet_unsupported_api_version_error":
        await test_dotnet_unsupported_api_version_error(client, server, credential, http); break;
      case "test_dotnet_key_vault_audience_alias":
        await test_dotnet_key_vault_audience_alias(client, server, http, issuer); break;
      case "test_dotnet_token_validation":
        await test_dotnet_token_validation(client, server, http, issuer); break;
      case "test_https_authority_certificate":
        await test_https_authority_certificate(server, http, issuer); break;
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
      case "test_dotnet_certificate_client_credentials":
        await test_dotnet_certificate_client_credentials(server, http, issuer); break;
      case "test_dotnet_unregistered_certificate":
        await test_dotnet_unregistered_certificate(server, http, issuer); break;
      default: throw new ArgumentException($"Unknown test: {test}");
    }
    Console.WriteLine($"{test}: passed");
  }

  // `client` empties the vault before each version, and `create` returns a client for that version.
  static async Task EachVersion(SecretClient client,
      Func<SecretClientOptions.ServiceVersion, SecretClient> create, Func<SecretClient, Task> test)
  {
    foreach (var version in new[] { SecretClientOptions.ServiceVersion.V7_4,
        SecretClientOptions.ServiceVersion.V7_5, SecretClientOptions.ServiceVersion.V2026_04_01 })
    {
      await Reset(client);
      await test(create(version));
    }
  }

  static async Task<(KeyVaultSecret First, KeyVaultSecret Second)> Seed(SecretClient client)
  {
    var firstResponse = await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-one")
    {
      Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "test" } }
    });
    var secondResponse = await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-two")
    {
      Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "test" } }
    });
    Check(firstResponse.GetRawResponse().Status == 200 && secondResponse.GetRawResponse().Status == 200,
        "Both SET requests return 200.");
    var first = firstResponse.Value;
    var second = secondResponse.Value;
    foreach (var response in new[] { firstResponse, secondResponse })
    {
      var earliest = EarliestTime(response.GetRawResponse());
      var attributes = JsonNode.Parse(response.GetRawResponse().Content.ToString())!["attributes"];
      Check(attributes?["created"] is JsonValue created && created.TryGetValue<long>(out var creationTime)
          && creationTime >= earliest && creationTime <= earliest + 60
          && attributes?["updated"] is JsonValue updated && updated.TryGetValue<long>(out var updateTime)
          && updateTime >= earliest && updateTime <= earliest + 60
          && IsServiceUrl(response.Value.Id)
          && response.Value.Id.GetLeftPart(UriPartial.Authority) == client.VaultUri.GetLeftPart(UriPartial.Authority)
          && response.Value.Properties.Name == "sample-secret",
          "Generated identities stay at the service and dates use its clock.");
    }

    Check(first.Properties.Version != second.Properties.Version, "Sets create distinct versions.");
    return (first, second);
  }

  // Whether a URL stays on this machine or, in an Azure run, at the temporary vault.
  internal static bool IsServiceUrl(Uri uri) => azureVault is { } vault
      ? uri.GetLeftPart(UriPartial.Authority) == vault.GetLeftPart(UriPartial.Authority)
      : uri.IsLoopback || uri.Host.EndsWith(".localhost", StringComparison.OrdinalIgnoreCase);

  // The start of the minute in which the service must have handled a request. Azure's clock isn't the clock of
  // this machine, so an Azure run reads it from the response.
  static long EarliestTime(Response response) => azureVault is null
      ? Authority.Time
      : response.Headers.Date!.Value.ToUnixTimeSeconds() - 30;

  static async Task test_secret_version_lifecycle_stable(SecretClient client)
  {
    var (first, second) = await Seed(client);
    var latestResponse = await client.GetSecretAsync("sample-secret");
    Check(latestResponse.GetRawResponse().Status == 200 && latestResponse.Value.Value == second.Value,
        "Latest GET returns 200 and selects second.");
    var changed = new SecretProperties(first.Id) { ContentType = "application/json" };
    Check((await client.UpdateSecretPropertiesAsync(changed)).GetRawResponse().Status == 200, "PATCH returns 200.");
    var read = await client.GetSecretAsync("sample-secret", first.Properties.Version);
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == first.Value
        && read.Value.Properties.ContentType == "application/json"
        && read.Value.Properties.Tags["purpose"] == "test"
        && read.Value.Properties.Enabled == first.Properties.Enabled, "PATCH preserves omitted properties and value.");
    var selectedResponse = await client.GetSecretAsync("sample-secret", second.Properties.Version);
    var latest = selectedResponse.Value;
    Check(selectedResponse.GetRawResponse().Status == 200 && latest.Value == second.Value && latest.Properties.ContentType == "text/plain"
        && latest.Properties.Tags["purpose"] == "test", "PATCH preserves the second version.");
    var versions = new List<string>();
    await foreach (var page in client.GetPropertiesOfSecretVersionsAsync("sample-secret").AsPages())
    {
      Check(page.GetRawResponse().Status == 200, "Version list returns 200.");
      versions.AddRange(page.Values.Select(item => item.Version));
    }
    Check(versions.Count == 2 && versions.ToHashSet().SetEquals([first.Properties.Version, second.Properties.Version]),
        "Version lists preserve bindings.");
  }

  sealed class TraceHandler : DelegatingHandler
  {
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      Tests.Requests.Add(request.RequestUri!);
      if (request.RequestUri!.AbsolutePath.EndsWith("/oauth2/v2.0/token", StringComparison.Ordinal))
      {
        var form = await request.Content!.ReadAsStringAsync(cancellationToken);
        TokenRequests.Add((request.RequestUri.AbsolutePath, form.Split('&')
            .Where(field => field.StartsWith("scope=", StringComparison.Ordinal))
            .Select(field => WebUtility.UrlDecode(field[6..]).Split(' ')[0]).SingleOrDefault()));
      }
      var sent = await Sent(request, cancellationToken);
      // A probe is a request to the observed vault without a token: read the vault's state just before it is sent
      // and as soon as its response arrives, before the client resends it.
      var probing = ProbeObserver is { } observer && request.RequestUri.Host == observer.Host
          && !request.Headers.Contains("Authorization") ? ProbeObserver : null;
      var before = probing is { } beforeProbe ? await beforeProbe.State() : null;
      var response = await base.SendAsync(request, cancellationToken);
      if (probing is { } afterProbe)
        Probes.Add((request.RequestUri, request.Content is not null && request.Content.Headers.ContentLength is not 0,
            before!, await afterProbe.State()));
      await Record(request, sent, response, cancellationToken);
      Responses.Add((request.RequestUri!, request.Method.Method,
          request.Headers.Contains("Authorization"), (int)response.StatusCode,
          response.Headers.TryGetValues("WWW-Authenticate", out var challenges) ? string.Join(", ", challenges) : null));
      if (request.RequestUri.Host == azureVault?.Host)
        Answers.Add($"{request.Method} {(int)response.StatusCode} {await ErrorCode(response)}".TrimEnd());
      if ((int)response.StatusCode is 401 or 403)
      {
        // An OAuth token error sets `error` to a string; a Key Vault error sets it to an object.
        ErrorResponses.Add(((int)response.StatusCode,
            await Error(response) is { } error
            && error["code"] is JsonValue code && code.TryGetValue<string>(out _)
            && error["message"] is JsonValue message && message.TryGetValue<string>(out _)));
      }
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
    var deleted = await client.StartDeleteSecretAsync("sample-secret");
    Check(deleted.GetRawResponse().Status == 200, "Delete returns 200.");
    await deleted.WaitForCompletionAsync(new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token);
    var representation = (await client.GetDeletedSecretAsync("sample-secret")).Value;
    Check(representation.RecoveryId is not null && IsServiceUrl(representation.RecoveryId)
        && representation.DeletedOn.HasValue && representation.ScheduledPurgeDate > representation.DeletedOn,
        "Deletion returns recovery metadata at the service and ordered dates.");
    foreach (var original in new[] { first, second })
      await ExpectStatus(() => client.GetSecretAsync(original.Name, original.Properties.Version), 404);
    var names = new List<string>();
    await foreach (var page in client.GetDeletedSecretsAsync().AsPages())
    {
      Check(page.GetRawResponse().Status == 200, "Deleted enumeration returns 200.");
      names.AddRange(page.Values.Select(item => item.Name));
    }
    Check(names.SequenceEqual(["sample-secret"]), "Deleted collection contains the deleted name.");
    var recovered = await client.StartRecoverDeletedSecretAsync("sample-secret");
    Check(recovered.GetRawResponse().Status == 200, "Recover returns 200.");
    await recovered.WaitForCompletionAsync(new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token);
    foreach (var original in new[] { first, second })
      Check((await client.GetSecretAsync(original.Name, original.Properties.Version)).Value.Value == original.Value,
          "Recovery preserves both versions.");
    await (await client.StartDeleteSecretAsync("sample-secret")).WaitForCompletionAsync(
        new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token);
    Check((await client.PurgeDeletedSecretAsync("sample-secret")).Status == 204, "Purge returns 204.");
    await ExpectStatus(() => client.PurgeDeletedSecretAsync("sample-secret"), 404, "SecretNotFound");
    await ExpectStatus(() => client.GetDeletedSecretAsync("sample-secret"), 404);
    await ExpectStatus(() => client.GetSecretAsync("sample-secret", first.Properties.Version), 404);
    Check(Requests.Any(uri => uri.AbsolutePath == "/deletedsecrets/sample-secret")
        && Requests.All(uri => !uri.AbsolutePath.Contains("/operations/")), "Polling uses resource GET routes.");
    var active = new List<string>();
    await foreach (var item in client.GetPropertiesOfSecretsAsync()) active.Add(item.Name);
    var remaining = new List<string>();
    await foreach (var item in client.GetDeletedSecretsAsync()) remaining.Add(item.Name);
    Check(active.Count == 0 && remaining.Count == 0, "Purged names disappear.");
  }

  static async Task test_backup_restore_stable(SecretClient client)
  {
    var (first, second) = await Seed(client);
    first.Properties.Tags["purpose"] = "backup-first";
    second.Properties.Tags["purpose"] = "backup-second";
    foreach (var original in new[] { first, second })
      Check((await client.UpdateSecretPropertiesAsync(original.Properties)).GetRawResponse().Status == 200,
          "Backup fixtures have distinct version tags.");
    var backup = await client.BackupSecretAsync("sample-secret");
    Check(backup.GetRawResponse().Status == 200 && backup.Value.Length > 0, "Backup returns opaque bytes.");
    await (await client.StartDeleteSecretAsync("sample-secret")).WaitForCompletionAsync(
        new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token);
    Check((await client.PurgeDeletedSecretAsync("sample-secret")).Status == 204, "Purge returns 204.");
    await WaitForPurge(client, "sample-secret");
    Check((await client.RestoreSecretBackupAsync(backup.Value)).GetRawResponse().Status == 200, "Restore returns 200.");
    foreach (var original in new[] { first, second })
    {
      var read = (await client.GetSecretAsync(original.Name, original.Properties.Version)).Value;
      Check(read.Value == original.Value && read.Properties.ContentType == original.Properties.ContentType
          && read.Properties.Tags["purpose"] == original.Properties.Tags["purpose"], "Restore preserves all version properties.");
    }
    Check((await VersionSet(client, first.Name)).SetEquals([first.Properties.Version, second.Properties.Version]),
        "Restore preserves the exact version set.");
  }

  static async Task test_dotnet_retries_transient_reads(SecretClient client, Product server, HttpClient http)
  {
    var original = (await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-retry")
    { Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "retry" } } })).Value;
    await client.GetSecretAsync(original.Name);
    foreach (var status in new[] { 429, 503 })
    {
      var rule = await server.Fault(http, status, "/secrets/sample-secret");
      Requests.Clear();
      FaultResponses.Clear();
      var pending = client.GetSecretAsync(original.Name,
          cancellationToken: new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token);
      try
      {
        var deadline = DateTime.UtcNow.AddSeconds(10);
        while (FaultResponses.Count == 0 && DateTime.UtcNow < deadline) await Task.Delay(10);
        Check(FaultResponses.Count > 0 && FaultResponses[0].Status == status
            && FaultResponses[0].RetryAfter == "1", "The pending call observes Retry-After: 1.");
      }
      finally { await server.RemoveFault(http, rule); }
      var read = (await pending).Value;
      Check(read.Value == original.Value && read.Properties.Version == original.Properties.Version
          && read.Properties.ContentType == original.Properties.ContentType
          && read.Properties.Tags["purpose"] == "retry", "The retry preserves values and properties.");
      var versions = new List<string>();
      await foreach (var item in client.GetPropertiesOfSecretVersionsAsync(original.Name)) versions.Add(item.Version);
      Check(versions.SequenceEqual([original.Properties.Version]), "Retried GET creates no version.");
    }

  }

  static async Task test_local_application_https_origin(SecretClient client, Product server)
  {
    await client.SetSecretAsync("sample-secret", "synthetic-local");
    var read = await client.GetSecretAsync("sample-secret");
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == "synthetic-local",
        "The local HTTPS read returns 200 with the configured value.");
    Check(Requests.All(IsServiceUrl), "All client requests stay on local origins.");
    using var untrusted = new HttpClient();
    try { await untrusted.GetAsync(server.Vault); throw new InvalidOperationException("Untrusted TLS succeeded."); }
    catch (HttpRequestException) { }
  }

  static async Task test_dotnet_refuses_http_authentication(
      Product server, ClientSecretCredential credential, HttpClient http)
  {
    using var probe = await http.GetAsync(server.HttpVault);
    Check(probe.RequestMessage!.RequestUri!.Scheme == "http", "The negative subcase has a responding plain HTTP listener.");
    var httpOptions = new SecretClientOptions
    {
      Transport = new HttpClientTransport(http)
    };
    var httpClient = new SecretClient(
        new Uri(server.HttpVault), credential, httpOptions);
    Responses.Clear();
    try
    {
      await httpClient.GetSecretAsync("absent-secret");
      throw new InvalidOperationException("The client authenticated over HTTP.");
    }
    catch (Exception error) when (error is RequestFailedException or InvalidOperationException
        && error.Message != "The client authenticated over HTTP.")
    {
      Check(!Responses.Any(response => response.Uri.Scheme == "http" && response.Authenticated),
          "No authenticated HTTP request reaches the plain listener.");
    }
  }
}

sealed class Product : IDisposable
{
  readonly Process process;
  readonly string state = Path.Combine(Environment.CurrentDirectory, "target", $"key-vault-{Guid.NewGuid():N}");
  internal string Vault { get; }
  internal string Portal { get; }
  internal string AuthorityOrigin { get; }
  internal string HttpVault => Portal;
  internal string Root { get; }
  internal string GrantPrincipal { get; set; } = Authority.Principal;
  internal string Binary => Environment.GetEnvironmentVariable("AZURE_DOUBLE_BIN") ?? "azure-double";

  readonly string[] services;

  internal Product(Authority authority, bool signIn = false)
  {
    services = signIn ? ["key-vault", "authority"] : ["key-vault"];
    var start = new ProcessStartInfo(Binary) { RedirectStandardOutput = true, RedirectStandardError = true };
    // The vault reads the issuer's HTTPS metadata with what the product trusts.
    var issuerRoot = Path.Combine(state, "issuer-root.pem");
    Directory.CreateDirectory(state);
    File.WriteAllText(issuerRoot, authority.Root);
    foreach (var arg in new[] { "start", "--portal-port", "0", "--resource-manager-port", "0",
            "--authority-origin", "https://localhost:0", "--graph-port", "0", "--key-vault-origin", "https://vault.azure-double.localhost:0",
            "--host-certificate", authority.ExportHostCertificate(state), "--trust-root", issuerRoot,
            "--output", "json" }) start.ArgumentList.Add(arg);
    foreach (var service in services)
    {
      start.ArgumentList.Add("--service");
      start.ArgumentList.Add(service);
    }
    start.Environment["XDG_STATE_HOME"] = state;
    start.Environment.Remove("AZURE_DOUBLE_AUTHORITY_ROOT");
    start.Environment.Remove("AZURE_DOUBLE_SEED");
    process = Process.Start(start)!;
    var line = process.StandardOutput.ReadLineAsync().WaitAsync(TimeSpan.FromSeconds(30)).GetAwaiter().GetResult();
    if (line is null) throw new InvalidOperationException(process.StandardError.ReadToEnd());
    var ready = JsonNode.Parse(line)!;
    Vault = ready["endpoints"]!["keyVault"]!.GetValue<string>();
    Portal = ready["endpoints"]!["portal"]!.GetValue<string>();
    AuthorityOrigin = ready["endpoints"]!["authority"]!.GetValue<string>();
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
    var status = JsonNode.Parse(await http.GetStringAsync(Portal + "api/status"))!;
    var running = status["providers"]!["running"]!.AsArray()
      .Select(service => service!["name"]!.GetValue<string>()).Order().ToArray();
    Tests.Check(running.SequenceEqual(new[] { "arm", "clock", "directory", "faults" }.Concat(services).Order()),
      $"The instance runs only Key Vault and what it needs, not {string.Join(", ", running)}.");
    var document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = Authority.Tenant,
        ["displayName"] = "Synthetic Tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "synthetic.example", ["isDefault"] = true })
      },
      ["users"] = new JsonArray(new JsonObject
      {
        ["id"] = Authority.User,
        ["displayName"] = "Synthetic User",
        ["accountEnabled"] = true,
        ["userPrincipalName"] = "caller@synthetic.example"
      }),
      ["groups"] = new JsonArray(new JsonObject
      {
        ["id"] = Authority.Group,
        ["displayName"] = "Synthetic Group",
        ["securityEnabled"] = true,
        ["mailEnabled"] = false,
        ["groupTypes"] = new JsonArray(),
        ["members@odata.bind"] = new JsonArray($"https://graph.microsoft.com/v1.0/users/{Authority.User}")
      }),
      ["servicePrincipals"] = new JsonArray(
        new JsonObject
        {
          ["id"] = Authority.Principal,
          ["appId"] = Authority.Application,
          ["displayName"] = "Synthetic Application"
        },
        new JsonObject
        {
          ["id"] = Authority.ObserverPrincipal,
          ["appId"] = Authority.ObserverApplication,
          ["displayName"] = "Synthetic Observer"
        })
    };
    var imported = await http.PostAsync($"{Portal}api/management/tenants", Json(new JsonObject { ["document"] = document }));
    Tests.Check(imported.IsSuccessStatusCode, "The shared tenant imports.");
    var config = new JsonObject
    {
      ["tenant"] = Authority.Tenant,
      ["authority"] = authority.MetadataOrigin,
      ["grants"] = new JsonObject
      {
        [Authority.Principal] =
            new JsonArray("set", "get", "list", "delete", "recover", "purge", "backup", "restore"),
        [Authority.User] = new JsonArray(),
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
      "--retry-after", "1", "--body",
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
    => await ChangeConfiguration(http, document =>
        document["grants"]![GrantPrincipal] = new JsonArray(
            permissions.Select(permission => (JsonNode?)JsonValue.Create(permission)).ToArray()));

  internal async Task ChangeConfiguration(HttpClient http, Action<JsonNode> change)
  {
    using var current = await http.GetAsync($"{Portal}api/management/key-vault/configuration");
    Tests.Check(current.IsSuccessStatusCode, "The test reads its vault configuration.");
    var record = JsonNode.Parse(await current.Content.ReadAsStringAsync())!;
    var document = record["document"]!.DeepClone();
    change(document);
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
