using System.Diagnostics;
using System.Net;
using System.Net.Http.Headers;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;

// Runs the cases against a temporary Azure vault. Only the setup differs from a run against Azure Double.
static partial class Tests
{
  const string AzureVaultSuffix = ".vault.azure.net";

  // The method, status, and error code of each response the vault gave the current case.
  internal static readonly List<string> Answers = [];

  // The temporary vault that an Azure run tests, or null in a run against Azure Double.
  static Uri? azureVault;

  sealed record AzureCase(string Id, string Test, Func<AzureClients, Task>? Run, string? Skipped);

  const string DotnetOnly = "The Azure run starts only the .NET client.";
  const string OwnTokens = "The case signs its own tokens, and Azure accepts only the tokens it issues.";
  const string OwnCertificates = "The case signs in at Azure Double with a certificate that Azure Double issued.";

  // Every case the suite requires. The challenge case comes first, because the client remembers a vault's
  // challenge for the life of the process, and the case needs a request that has none yet. The vault is new, so
  // that case needs no reset.
  static readonly AzureCase[] AzureCases =
  [
    Runs("https-bearer-challenge", "Scenarios.cs::test_dotnet_https_bearer_challenge",
        clients => test_dotnet_https_bearer_challenge(clients.Client(), "https://vault.azure.net", clients.Authority)),
    RunsEachVersion("secret-version-lifecycle", "Program.cs::test_secret_version_lifecycle_stable"),
    RunsEachVersion("enumerate-secret-pages", "Scenarios.cs::test_dotnet_enumerate_secret_pages"),
    RunsEachVersion("delete-recover-purge", "Program.cs::test_soft_delete_lifecycle_stable"),
    RunsEachVersion("backup-restore-versions", "Program.cs::test_backup_restore_stable"),
    Runs("disabled-secret-transition", "Scenarios.cs::test_dotnet_disabled_secret_transition",
        clients => test_dotnet_disabled_secret_transition(clients.Client())),
    Runs("read-outside-validity-window", "Scenarios.cs::test_dotnet_get_outside_secret_validity_window",
        clients => test_dotnet_get_outside_secret_validity_window(clients.Client())),
    Runs("missing-secret-error-and-request-id", "Scenarios.cs::test_dotnet_missing_secret_client_error",
        clients => test_dotnet_missing_secret_client_error(clients.Client())),
    Runs("malformed-backup-error", "Scenarios.cs::test_dotnet_malformed_backup_error",
        clients => test_dotnet_malformed_backup_error(clients.Client())),
    Skips("permission-isolation", "Permissions.cs::test_access_policy_secret_permissions",
        "The case changes its callers' permissions in Azure Double's portal, and the Azure run has one caller."),
    Skips("v1-v2-token-validation", "Scenarios.cs::test_dotnet_token_validation", OwnTokens),
    Skips("key-vault-audience-alias", "Scenarios.cs::test_dotnet_key_vault_audience_alias", OwnTokens),
    Skips("retry-read-without-mutation", "Program.cs::test_dotnet_retries_transient_reads",
        "The case makes the vault fail on demand, and Azure can't be told to fail."),
    Skips("dotnet-refuses-http-authentication", "Program.cs::test_dotnet_refuses_http_authentication",
        "The case needs a vault that also answers plain HTTP, and Azure Key Vault answers only HTTPS."),
    Skips("purge-protection-preserves-recovery", "Scenarios.cs::test_dotnet_purge_protection_preserves_recovery",
        "The run can't purge a vault that has purge protection, so the vault would outlive the run."),
    Skips("https-authority-metadata", "Scenarios.cs::test_https_authority_certificate",
        "The case checks which certificates Azure Double trusts."),
    Skips("unsupported-api-version-error", "Scenarios.cs::test_dotnet_unsupported_api_version_error",
        "The case expects Azure Double's own message for an API version that only Azure serves."),
    Skips("certificate-client-credentials", "Certificates.cs::test_dotnet_certificate_client_credentials",
        OwnCertificates),
    Skips("unregistered-certificate-refused", "Certificates.cs::test_dotnet_unregistered_certificate",
        OwnCertificates),
    Skips("python-latest-property-update", "", DotnetOnly),
    Skips("python-enumerate-secret-pages", "", DotnetOnly),
    Skips("python-retry-read-without-mutation", "", DotnetOnly),
    Skips("python-https-and-http-authentication", "", DotnetOnly),
    Skips("python-unsupported-api-version-error", "", DotnetOnly),
    Skips("python-unconfigured-vault-name", "", DotnetOnly),
    Skips("python-wildcard-vault-name", "", DotnetOnly),
    Skips("python-certificate-needs-instance-discovery", "", DotnetOnly),
  ];

  static AzureCase Runs(string id, string test, Func<AzureClients, Task> run) => new(id, test, run, null);

  static AzureCase RunsEachVersion(string id, string test) =>
      new(id, test, clients => EachVersion(clients.Client(), clients.Client, VersionedTests[test.Split("::")[1]]), null);

  static AzureCase Skips(string id, string test, string reason) => new(id, test, null, reason);

  internal static async Task RunOnAzure(string results)
  {
    var clients = new AzureClients(new Uri(Setting("KEY_VAULT_ENDPOINT")), Setting("KEY_VAULT_AZURE_TENANT"),
        Setting("KEY_VAULT_AZURE_CLIENT"), Setting("KEY_VAULT_AZURE_SECRET"));
    azureVault = clients.Vault;
    var started = await clients.WaitForAccess();
    var cases = new List<object>();
    foreach (var item in AzureCases)
    {
      var (outcome, detail) = item.Run is { } run ? await Outcome(clients, cases.Count > 0 ? () => Reset(clients.Client()) : null, run) : ("skipped", item.Skipped!);
      cases.Add(new
      {
        id = item.Id,
        outcome,
        detail,
        tests = item.Test.Length == 0 ? [] : new[] { $"tests/acceptance/key-vault/dotnet/{item.Test}" },
        responses = item.Run is null ? [] : Answers.ToArray()
      });
    }
    await File.WriteAllTextAsync(results, JsonSerializer.Serialize(new
    {
      started,
      versions = new[] { "Azure.Security.KeyVault.Secrets", "Azure.Identity", "Azure.Core" }
          .ToDictionary(name => name, Version),
      cases
    }));
  }

  // The detail is for people to share, so it holds neither the vault's name nor the tenant.
  static async Task<(string Outcome, string Detail)> Outcome(AzureClients clients, Func<Task>? reset,
      Func<AzureClients, Task> run)
  {
    var timer = Stopwatch.StartNew();
    try
    {
      // The report holds a case's own answers, also when its reset fails.
      Answers.Clear();
      if (reset is not null) await Unreported(reset);
      foreach (var list in new System.Collections.IList[] { Requests, Responses, TokenRequests }) list.Clear();
      await run(clients);
      return ("passed", "The released .NET client matched the expected result.");
    }
    catch (RequestFailedException error)
    {
      return ("failed", $"Unexpected SDK status {error.Status}, code {error.ErrorCode}.");
    }
    catch (InvalidOperationException error)
    {
      return ("failed", clients.Redact(error.Message));
    }
    catch (Exception error)
    {
      return ("failed", error.GetType().Name);
    }
    finally
    {
      Console.Error.WriteLine($"A case ended after {timer.Elapsed.TotalSeconds:F0} seconds.");
    }
  }

  // Checks what a report holds, without a vault.
  internal static async Task TestAzureCaseAnswers()
  {
    var clients = new AzureClients(new Uri($"https://synthetic{AzureVaultSuffix}"), "tenant", "application", "secret");
    Task Answer(string answer)
    {
      Answers.Add(answer);
      return Task.CompletedTask;
    }
    await Outcome(clients, null, _ => Answer("GET 200"));
    Check(Answers.SequenceEqual(["GET 200"]), "A case's answers are kept.");
    var ran = false;
    var (outcome, detail) = await Outcome(clients, async () =>
    {
      await Answer("DELETE 500");
      throw new RequestFailedException(500, "Synthetic failure.");
    }, _ =>
    {
      ran = true;
      return Task.CompletedTask;
    });
    Check(outcome == "failed" && detail.Contains("500") && !ran, "A failed reset fails its case.");
    Check(Answers.Count == 0, "A failed reset leaves neither its own answers nor those of the case before.");
    await Outcome(clients, () => Answer("DELETE 200"), _ => Answer("GET 404"));
    Check(Answers.SequenceEqual(["GET 404"]), "A reset's answers are left out.");
    Console.WriteLine("Azure case answer checks passed.");
  }

  // Runs setup, and leaves its responses out of the report, which holds only those to the case's own calls.
  static async Task Unreported(Func<Task> setup)
  {
    var before = Answers.Count;
    try { await setup(); }
    finally { Answers.RemoveRange(before, Answers.Count - before); }
  }

  // Azure purges a secret after it answers the request. Azure Double purges it at once.
  static Task WaitForPurge(SecretClient client, string name) => Unreported(async () =>
  {
    if (azureVault is null) return;
    var waited = Stopwatch.StartNew();
    while (true)
    {
      try { await client.GetDeletedSecretAsync(name); }
      catch (RequestFailedException error) when (error.Status == 404) { return; }
      Check(waited.Elapsed < TimeSpan.FromMinutes(2), "Azure didn't purge a secret in 2 minutes.");
      await Task.Delay(TimeSpan.FromSeconds(1));
    }
  });

  // Azure refuses to set or restore a purged secret's name for a while after the deleted secret is gone. This
  // sends such a request again for up to a minute, and the report doesn't hold those refusals. A conflict that
  // lasts longer, that a recoverable secret causes, or that answers another request is the case's answer.
  sealed class PurgedNameHandler : DelegatingHandler
  {
    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      var takesName = request.Method == HttpMethod.Put
          || (request.Method == HttpMethod.Post && request.RequestUri!.AbsolutePath == "/secrets/restore");
      if (!takesName) return await base.SendAsync(request, cancellationToken);
      var waited = Stopwatch.StartNew();
      while (true)
      {
        var response = await base.SendAsync(request, cancellationToken);
        if (response.StatusCode != HttpStatusCode.Conflict || waited.Elapsed > TimeSpan.FromMinutes(1)) return response;
        await response.Content.LoadIntoBufferAsync(cancellationToken);
        var inner = (await Error(response))?["innererror"] as JsonObject;
        if ((string?)inner?["code"] == "ObjectIsDeletedButRecoverable") return response;
        response.Dispose();
        await Task.Delay(TimeSpan.FromSeconds(1), cancellationToken);
      }
    }
  }

  static async Task<string?> ErrorCode(HttpResponseMessage response) => response.IsSuccessStatusCode
      ? null
      : (string?)(await Error(response))?["code"];

  // The error a response describes, or null when its body isn't Key Vault's JSON, such as a gateway's page.
  static async Task<JsonObject?> Error(HttpResponseMessage response)
  {
    try { return (JsonNode.Parse(await response.Content.ReadAsStringAsync()) as JsonObject)?["error"] as JsonObject; }
    catch (JsonException) { return null; }
  }

  static string Setting(string name) =>
      Environment.GetEnvironmentVariable(name) ?? throw new InvalidOperationException($"Set {name}.");

  static string Version(string assembly) =>
      Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
          .InformationalVersion.Split('+')[0];

  // Creates clients that sign in as the run's temporary application. Each has its own credential, so the first
  // request of a case also asks for a token.
  sealed class AzureClients
  {
    readonly HttpClient http = new(new TraceHandler
    {
      InnerHandler = new PurgedNameHandler { InnerHandler = new SocketsHttpHandler() }
    });
    readonly string tenant, application, secret;

    internal AzureClients(Uri vault, string tenant, string application, string secret)
    {
      Check(vault.Scheme == "https" && vault.IsDefaultPort && vault.AbsolutePath == "/"
          && vault.Host.EndsWith(AzureVaultSuffix, StringComparison.Ordinal), "Use an Azure Key Vault address.");
      (Vault, this.tenant, this.application, this.secret) = (vault, tenant, application, secret);
    }

    internal Uri Vault { get; }

    internal string Authority => $"https://login.microsoftonline.com/{tenant}";

    internal string Redact(string text) => text.Replace(Vault.Host, "<vault>").Replace(tenant, "<tenant>");

    internal SecretClient Client() => Client(new SecretClientOptions());

    internal SecretClient Client(SecretClientOptions.ServiceVersion version) => Client(new SecretClientOptions(version));

    SecretClient Client(SecretClientOptions options)
    {
      options.Transport = new HttpClientTransport(http);
      return new SecretClient(Vault, Credential(), options);
    }

    ClientSecretCredential Credential() => new(tenant, application, secret,
        new ClientSecretCredentialOptions { Transport = new HttpClientTransport(http) });

    // A new application, its role, and the vault's host name take a while to work everywhere, so this waits for
    // several answers in a row. It doesn't use SecretClient, which would remember the vault's challenge.
    // Returns Azure's time of the last answer.
    internal async Task<DateTimeOffset> WaitForAccess()
    {
      const int enough = 5;
      var waited = Stopwatch.StartNew();
      var answers = 0;
      while (true)
      {
        string problem;
        try
        {
          var token = await Credential().GetTokenAsync(new TokenRequestContext(["https://vault.azure.net/.default"]), default);
          using var request = new HttpRequestMessage(HttpMethod.Get, new Uri(Vault, "secrets?api-version=7.5"));
          request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", token.Token);
          using var response = await http.SendAsync(request);
          if (response.IsSuccessStatusCode && ++answers == enough)
            return response.Headers.Date ?? throw new InvalidOperationException("Azure's response has no Date header.");
          if (!response.IsSuccessStatusCode) answers = 0;
          problem = $"status {(int)response.StatusCode}";
        }
        catch (Exception error) when (error is AuthenticationFailedException or HttpRequestException
            or TaskCanceledException)
        {
          answers = 0;
          problem = error.GetType().Name;
        }
        Check(waited.Elapsed < TimeSpan.FromMinutes(10), $"The vault didn't accept the new application in 10 minutes: {problem}.");
        Console.Error.WriteLine($"Waiting for the new application and vault: {problem}");
        await Task.Delay(TimeSpan.FromSeconds(5));
      }
    }
  }
}
