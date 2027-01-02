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

  const string OwnTokens = "The case signs its own tokens, and Azure accepts only the tokens it issues.";
  const string OwnCertificates = "The case signs in at Azure Double with a certificate that Azure Double issued.";
  const string NoCertificatePermissions = "The application of the Azure run can use only secrets, so it can't create a certificate.";
  const string NoKeyPermissions = "The application of the Azure run can use only secrets, so it can't create a key.";

  // Every .NET case the suite requires. run_azure.py has the Python cases. The challenge case comes first, because
  // the client remembers a vault's challenge for the life of the process, and the case needs a request that has
  // none yet. The vault is new, so that case needs no reset.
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
        "The case calls the portal of Azure Double over plain HTTP."),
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
    Skips("keys-create-and-read", "Keys.cs::test_dotnet_keys_create_and_read", NoKeyPermissions),
    Skips("keys-versions", "Keys.cs::test_dotnet_keys_versions", NoKeyPermissions),
    Skips("keys-list-paged", "Keys.cs::test_dotnet_keys_list_paged", NoKeyPermissions),
    Skips("keys-update", "Keys.cs::test_dotnet_keys_update", NoKeyPermissions),
    Skips("crypto-sign-and-verify", "Keys.cs::test_dotnet_crypto_sign_and_verify", NoKeyPermissions),
    Skips("crypto-wrap-and-encrypt", "Keys.cs::test_dotnet_crypto_wrap_and_encrypt", NoKeyPermissions),
    Skips("import-key-and-sign", "Keys.cs::test_dotnet_import_key_and_sign", NoKeyPermissions),
    Skips("soft-delete-lifecycle", "Keys.cs::test_dotnet_key_soft_delete_lifecycle", NoKeyPermissions),
    Skips("key-not-found", "Keys.cs::test_dotnet_key_not_found", NoKeyPermissions),
    Skips("forbidden", "Keys.cs::test_dotnet_key_forbidden", NoKeyPermissions),
    Skips("disabled-and-not-permitted", "Keys.cs::test_dotnet_key_disabled_and_not_permitted", NoKeyPermissions),
    Skips("challenge-probe-without-token", "Keys.cs::test_dotnet_key_challenge_probe", NoKeyPermissions),
    Skips("bearer-after-challenge", "Keys.cs::test_dotnet_key_bearer_after_challenge", NoKeyPermissions),
    Skips("kvc-create-self-signed", "CertificateScenarios.cs::test_kvc_create_self_signed", NoCertificatePermissions),
    Skips("kvc-x509-public-part", "CertificateScenarios.cs::test_kvc_x509_public_part", NoCertificatePermissions),
    Skips("kvc-download-pkcs12", "CertificateScenarios.cs::test_kvc_download_pkcs12", NoCertificatePermissions),
    Skips("kvc-download-pem-versioned", "CertificateScenarios.cs::test_kvc_download_pem_versioned", NoCertificatePermissions),
    Skips("kvc-existing-keeps-working", "CertificateScenarios.cs::test_kvc_existing_keeps_working", NoCertificatePermissions),
    Skips("kvc-second-version", "CertificateScenarios.cs::test_kvc_second_version", NoCertificatePermissions),
    Skips("kvc-list-pages", "CertificateScenarios.cs::test_kvc_list_pages", NoCertificatePermissions),
    Skips("kvc-policy-read-update", "CertificateScenarios.cs::test_kvc_policy_read_update", NoCertificatePermissions),
    Skips("kvc-update-properties", "CertificateScenarios.cs::test_kvc_update_properties", NoCertificatePermissions),
    Skips("kvc-import-pfx", "CertificateScenarios.cs::test_kvc_import_pfx", NoCertificatePermissions),
    Skips("kvc-import-pem", "CertificateScenarios.cs::test_kvc_import_pem", NoCertificatePermissions),
    Skips("kvc-pending-read", "CertificateScenarios.cs::test_kvc_pending_read", NoCertificatePermissions),
    Skips("kvc-pending-cancel", "CertificateScenarios.cs::test_kvc_pending_cancel", NoCertificatePermissions),
    Skips("kvc-pending-delete", "CertificateScenarios.cs::test_kvc_pending_delete", NoCertificatePermissions),
    Skips("kvc-soft-delete-cycle", "CertificateScenarios.cs::test_kvc_soft_delete_cycle", NoCertificatePermissions),
    Skips("kvc-not-found", "CertificateScenarios.cs::test_kvc_not_found", NoCertificatePermissions),
    Skips("kvc-forbidden-status", "CertificateScenarios.cs::test_kvc_forbidden_status", NoCertificatePermissions),
    Skips("kvc-merge", "CertificateScenarios.cs::test_kvc_merge", NoCertificatePermissions),
    Skips("kvc-mixed-case-name", "CertificateScenarios.cs::test_kvc_mixed_case_name", NoCertificatePermissions),
    Skips("kvc-key-signs", "CertificateScenarios.cs::test_kvc_key_signs", NoCertificatePermissions),
    Skips("kvc-deleted-name-conflict", "CertificateScenarios.cs::test_kvc_deleted_name_conflict", NoCertificatePermissions),
    Skips("kvc-challenge-probe", "CertificateScenarios.cs::test_kvc_challenge_probe", NoCertificatePermissions),
    Skips("kvc-bearer-after-challenge", "CertificateScenarios.cs::test_kvc_bearer_after_challenge", NoCertificatePermissions),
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
    RecordVault(clients.Vault, Setting("KEY_VAULT_AZURE_TENANT"));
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
        responses = item.Run is null ? [] : Answers.ToArray(),
        exchanges = outcome == "passed" ? Exchanges.ToArray() : []
      });
    }
    await File.WriteAllTextAsync(results, JsonSerializer.Serialize(new
    {
      started,
      replacements = Replacements,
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
      Exchanges.Clear();
      if (reset is not null) await Unreported(reset);
      foreach (var list in new System.Collections.IList[] { Requests, Responses, TokenRequests }) list.Clear();
      ForgetChallenge();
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

  // The client keeps the vault's challenge for the life of the process. A test against Azure Double
  // runs in a process of its own and starts with the challenge, so each case here starts with it too.
  static void ForgetChallenge()
  {
    var policy = typeof(SecretClient).Assembly.GetTypes()
        .FirstOrDefault(type => type.Name == "ChallengeBasedAuthenticationPolicy");
    var clear = policy?.GetMethod("ClearCache", BindingFlags.Static | BindingFlags.NonPublic | BindingFlags.Public)
        ?? throw new InvalidOperationException("This Azure.Security.KeyVault.Secrets release has no way to forget a vault's challenge.");
    clear.Invoke(null, null);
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
    await TestPurgedNames();
    Console.WriteLine("Azure case answer checks passed.");
  }

  // Checks that only a purged name is set or restored again after a conflict, and that the report holds every
  // other conflict. The synthetic vault has a success ready after each conflict, for a request sent again.
  static async Task TestPurgedNames()
  {
    const string Address = "https://synthetic.vault.azure.net/secrets";
    const string Success = $$"""{"id":"{{Address}}/a/1"}""";
    static string Refusal(string message) => $$$"""{"error":{"code":"Conflict","message":"{{{message}}}"}}""";
    var conflict = Refusal("Synthetic conflict.");
    var restoreConflict = Refusal($"There was a conflict restoring the secret '{Address}/a/1'.");
    var otherRestoreConflict = Refusal($"There was a conflict restoring the secret '{Address}/b/1'. See '{Address}/a/1'.");
    var unknownRestoreConflict = Refusal($"Synthetic conflict. See '{Address}/a/1'.");
    var vault = new SyntheticVault();
    using var client = new HttpClient(new TraceHandler { InnerHandler = new PurgedNameHandler { InnerHandler = vault } });
    async Task Sends(string what, int requests, string answer, HttpMethod method, string path, params (int, string)[] answers)
    {
      vault.Answers = new(answers);
      Answers.Clear();
      using var request = new HttpRequestMessage(method, $"https://synthetic{AzureVaultSuffix}/{path}");
      using var response = await client.SendAsync(request);
      Check(answers.Length - vault.Answers.Count == requests && Answers.SequenceEqual([answer]), what);
    }
    Task Purge() => Sends("A purge is sent once.", 1, "DELETE 204", HttpMethod.Delete, "deletedsecrets/a", (204, ""));
    Task Set(string what, int requests, string answer, string name) =>
        Sends(what, requests, answer, HttpMethod.Put, $"secrets/{name}", (409, conflict), (200, Success));
    Task Restore(string what, int requests, string answer, string refusal) =>
        Sends(what, requests, answer, HttpMethod.Post, "secrets/restore", (409, refusal), (200, Success));

    azureVault = new Uri($"https://synthetic{AzureVaultSuffix}");
    await Set("A conflict for a name that wasn't purged is reported.", 1, "PUT 409 Conflict", "a");
    await Restore("A restore conflict for a name that wasn't purged is reported.", 1, "POST 409 Conflict", restoreConflict);
    await Purge();
    await Set("A conflict for another name is reported.", 1, "PUT 409 Conflict", "b");
    await Restore("A restore conflict for another name is reported.", 1, "POST 409 Conflict", otherRestoreConflict);
    await Restore("A restore conflict that doesn't name its secret is reported.", 1, "POST 409 Conflict", unknownRestoreConflict);
    await Set("A purged name is set again.", 2, "PUT 200", "a");
    await Set("A conflict for a name that was set again is reported.", 1, "PUT 409 Conflict", "a");
    await Purge();
    await Restore("A purged name is restored again.", 2, "POST 200", restoreConflict);
    await Set("A conflict for a name that was restored is reported.", 1, "PUT 409 Conflict", "a");
  }

  // Answers each request with the next of the given answers.
  sealed class SyntheticVault : HttpMessageHandler
  {
    internal Queue<(int Status, string Body)> Answers = new();

    protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      var (status, body) = Answers.Dequeue();
      return Task.FromResult(new HttpResponseMessage((HttpStatusCode)status) { Content = new StringContent(body) });
    }
  }

  // Runs setup, and leaves its responses out of the report, which holds only those to the case's own calls.
  static async Task Unreported(Func<Task> setup)
  {
    var (before, recorded) = (Answers.Count, Exchanges.Count);
    try { await setup(); }
    finally
    {
      Answers.RemoveRange(before, Answers.Count - before);
      Exchanges.RemoveRange(recorded, Exchanges.Count - recorded);
    }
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
  // sends such a request again for up to a minute, and the report doesn't hold those refusals. It does that only
  // for a name that it saw purged and not taken since. Any other conflict is the case's answer.
  sealed class PurgedNameHandler : DelegatingHandler
  {
    readonly HashSet<string> purged = new(StringComparer.OrdinalIgnoreCase);

    protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
    {
      var path = request.RequestUri!.AbsolutePath.Split('/');
      var restores = request.Method == HttpMethod.Post && path is ["", "secrets", "restore"];
      var waited = Stopwatch.StartNew();
      while (true)
      {
        var response = await base.SendAsync(request, cancellationToken);
        if (request.Method == HttpMethod.Delete && path is ["", "deletedsecrets", var deleted] && response.IsSuccessStatusCode)
          purged.Add(deleted);
        var name = request.Method == HttpMethod.Put && path is ["", "secrets", var set] ? set
            : restores ? await RestoredName(response) : null;
        if (name is null || !purged.Contains(name)) return response;
        if (response.IsSuccessStatusCode) purged.Remove(name);
        if (response.StatusCode != HttpStatusCode.Conflict || waited.Elapsed > TimeSpan.FromMinutes(1)) return response;
        response.Dispose();
        await Task.Delay(TimeSpan.FromSeconds(1), cancellationToken);
      }
    }

    // A backup doesn't show which secret it holds, but Azure's answer to restoring it does: a success in its id,
    // and a conflict at the start of its message. An address elsewhere can be another secret's.
    static async Task<string?> RestoredName(HttpResponseMessage response)
    {
      const string Refusal = "There was a conflict restoring the secret '";
      string? address = null;
      if (response.IsSuccessStatusCode) address = (string?)(await Document(response))?["id"];
      else if ((string?)(await Error(response))?["message"] is { } message && message.StartsWith(Refusal, StringComparison.Ordinal))
        address = message[Refusal.Length..].Split('\'')[0];
      return Uri.TryCreate(address, UriKind.Absolute, out var secret)
          && secret.AbsolutePath.Split('/') is ["", "secrets", var name, _] ? name : null;
    }
  }

  static async Task<string?> ErrorCode(HttpResponseMessage response) => response.IsSuccessStatusCode
      ? null
      : (string?)(await Error(response))?["code"];

  static async Task<JsonObject?> Error(HttpResponseMessage response) =>
      (await Document(response))?["error"] as JsonObject;

  // What a response holds, or null when its body isn't Key Vault's JSON, such as a gateway's page.
  static async Task<JsonObject?> Document(HttpResponseMessage response)
  {
    try { return JsonNode.Parse(await response.Content.ReadAsStringAsync()) as JsonObject; }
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
