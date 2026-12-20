using System.Text.Json.Nodes;
using Azure;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;

static partial class Tests
{
  internal static async Task ExpectStatus(Func<Task> action, int status, string? code = null)
  {
    try { await action(); }
    catch (RequestFailedException error)
    {
      Check(error.Status == status && (code is null || error.ErrorCode == code)
          && !string.IsNullOrEmpty(error.Message), "The released client exposes the expected service error.");
      return;
    }
    throw new InvalidOperationException($"Expected a service error with status {status}.");
  }

  static SecretClient FreshClient(Product server, HttpClient http, Authority issuer, bool observer = false)
  {
    var credential = new ClientSecretCredential(Authority.Tenant,
        observer ? Authority.ObserverApplication : Authority.Application, Guid.NewGuid().ToString(),
        new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          Transport = new HttpClientTransport(http)
        });
    var options = new SecretClientOptions
    {
      Transport = new HttpClientTransport(http)
    };
    options.Retry.MaxRetries = 3;
    return new SecretClient(new Uri(server.Vault), credential, options);
  }

  static async Task test_dotnet_disabled_secret_transition(SecretClient client)
  {
    var original = (await client.SetSecretAsync("sample-secret", "synthetic-enabled")).Value;
    var initial = await client.GetSecretAsync(original.Name);
    Check(initial.GetRawResponse().Status == 200 && initial.Value.Value == original.Value, "Enabled GET returns 200.");
    foreach (var enabled in new[] { false, true })
    {
      var update = await client.UpdateSecretPropertiesAsync(
          new SecretProperties(original.Id) { Enabled = enabled });
      Check(update.GetRawResponse().Status == 200 && update.Value.Enabled == enabled, "Enabled PATCH returns 200.");
      if (!enabled) await ExpectStatus(() => client.GetSecretAsync(original.Name, original.Properties.Version), 403, "Forbidden");
    }
    var final = await client.GetSecretAsync(original.Name);
    var read = final.Value;
    Check(final.GetRawResponse().Status == 200 && read.Value == original.Value && read.Properties.Version == original.Properties.Version,
        "Re-enabling preserves the version and value.");
    Check((await VersionSet(client, original.Name)).SetEquals([original.Properties.Version]), "PATCH creates no version.");
  }

  static async Task test_dotnet_unsupported_api_version_error(
      SecretClient client, Product server, ClientSecretCredential credential, HttpClient http)
  {
    var options = new SecretClientOptions(SecretClientOptions.ServiceVersion.V7_1)
    {
      Transport = new HttpClientTransport(http)
    };
    var older = new SecretClient(new Uri(server.Vault), credential, options);
    try
    {
      await older.SetSecretAsync("unsupported-write", "never-stored");
      throw new InvalidOperationException("Expected a service error with status 400.");
    }
    catch (RequestFailedException error)
    {
      var body = JsonNode.Parse(error.GetRawResponse()!.Content.ToString());
      Check(error.Status == 400 && error.ErrorCode == "BadParameter"
          && (string?)body?["error"]?["message"]
              == "Azure Double doesn't serve api-version 7.1. It serves 7.4, 7.5 and 2026-04-01, the newest.",
          "A version the client accepts and the vault doesn't serve gets the vault's own error.");
    }
    await ExpectStatus(() => client.GetSecretAsync("unsupported-write"), 404, "SecretNotFound");
  }

  static async Task test_dotnet_malformed_backup_error(SecretClient client)
  {
    await ExpectStatus(() => client.RestoreSecretBackupAsync("synthetic-not-a-backup"u8.ToArray()),
        400, "Malformed backup blob");
    var count = 0;
    await foreach (var _ in client.GetPropertiesOfSecretsAsync()) count++;
    Check(count == 0, "Invalid backup creates no secret.");
  }

  static async Task test_dotnet_missing_secret_client_error(SecretClient client)
  {
    await ExpectStatus(() => client.GetSecretAsync("absent-secret"), 404, "SecretNotFound");
    Check((await client.SetSecretAsync("absent-secret", "synthetic-present")).GetRawResponse().Status == 200,
        "SET after absent GET succeeds.");
    var read = await client.GetSecretAsync("absent-secret");
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == "synthetic-present"
        && read.GetRawResponse().Headers.TryGetValue("x-ms-request-id", out var id)
        && !string.IsNullOrEmpty(id), "Successful GET includes a request ID and the stored value.");
  }

  static async Task test_dotnet_get_outside_secret_validity_window(SecretClient client)
  {
    foreach (var future in new[] { true, false })
    {
      var date = DateTimeOffset.FromUnixTimeSeconds(Authority.Time + (future ? 3600 : -3600));
      var secret = new KeyVaultSecret(future ? "future-secret" : "expired-secret", "synthetic-validity");
      secret.Properties.Enabled = true;
      if (future) secret.Properties.NotBefore = date;
      else secret.Properties.ExpiresOn = date;
      await client.SetSecretAsync(secret);
      var read = await client.GetSecretAsync(secret.Name);
      Check(read.GetRawResponse().Status == 200 && read.Value.Value == secret.Value
          && (future ? read.Value.Properties.NotBefore : read.Value.Properties.ExpiresOn) == date,
          "Secret validity properties alone do not deny GET.");
    }
  }

  static async Task test_dotnet_enumerate_secret_pages(SecretClient client)
  {
    var versions = new HashSet<string>();
    for (var index = 0; index < 30; index++)
    {
      if (index < 29) await client.SetSecretAsync($"active-{index}", $"synthetic-active-{index}");
      versions.Add((await client.SetSecretAsync("versioned-secret", $"synthetic-version-{index}")).Value.Properties.Version);
      await client.SetSecretAsync($"deleted-{index}", $"synthetic-deleted-{index}");
      await (await client.StartDeleteSecretAsync($"deleted-{index}")).WaitForCompletionAsync();
    }
    async Task<List<string>> Walk(AsyncPageable<SecretProperties> items, bool version)
    {
      var result = new List<string>();
      await foreach (var page in items.AsPages())
      {
        MetadataPage(page.GetRawResponse(), page.Values.Count, version);
        result.AddRange(page.Values.Select(item => version ? item.Version : item.Name));
      }
      return result;
    }
    var names = await Walk(client.GetPropertiesOfSecretsAsync(), false);
    Check(names.Count == 30 && names.ToHashSet().SetEquals(
        Enumerable.Range(0, 29).Select(index => $"active-{index}").Append("versioned-secret")), "All active names appear once.");
    var listedVersions = await Walk(client.GetPropertiesOfSecretVersionsAsync("versioned-secret"), true);
    Check(listedVersions.Count == 30 && listedVersions.ToHashSet().SetEquals(versions), "All versions appear once.");
    var deleted = new List<string>();
    await foreach (var page in client.GetDeletedSecretsAsync().AsPages())
    {
      MetadataPage(page.GetRawResponse(), page.Values.Count);
      deleted.AddRange(page.Values.Select(item => item.Name));
    }
    Check(deleted.Count == 30 && deleted.ToHashSet().SetEquals(
        Enumerable.Range(0, 30).Select(index => $"deleted-{index}")), "All deleted names appear once.");
  }

  static void MetadataPage(Response response, int count, bool versioned = false)
  {
    Check(response.Status == 200 && count <= 25, "Default metadata pages contain at most 25 items.");
    var document = JsonNode.Parse(response.Content.ToString())!;
    Check(document["value"]!.AsArray().All(item => !item!.AsObject().ContainsKey("value")),
        "List bodies contain metadata only.");
    foreach (var item in document["value"]!.AsArray())
    {
      var id = new Uri(item!["id"]!.GetValue<string>());
      Check(IsLocal(id) && id.AbsolutePath.Split('/', StringSplitOptions.RemoveEmptyEntries).Length
          == (versioned ? 3 : 2), "Metadata IDs carry a version only in a version list.");
    }
    if (document["nextLink"]?.GetValue<string>() is { Length: > 0 } next)
      Check(IsLocal(new Uri(next)), "Continuation origins stay local.");
    Check(!Requests.Last().Query.Contains("maxresults"), "The .NET client sends no maxresults.");
  }

  static async Task test_dotnet_https_bearer_challenge(SecretClient client, Product server, Authority issuer)
  {
    Responses.Clear();
    var set = await client.SetSecretAsync(new KeyVaultSecret("sample-secret", "synthetic-challenge")
    { Properties = { ContentType = "text/plain", Tags = { ["purpose"] = "challenge" } } });
    var writes = Responses.Where(response => response.Method == "PUT" && response.Uri.AbsolutePath.StartsWith("/secrets/")).ToList();
    Check(writes.Count >= 2 && writes[0].Status == 401 && !writes[0].Authenticated,
        "The cold request receives an unauthenticated 401.");
    BearerChallenge(writes[0].Challenge, server, issuer);
    Check(writes[^1].Status == 200 && writes[^1].Authenticated && set.GetRawResponse().Status == 200,
        "The authenticated resend returns 200.");
    var read = await client.GetSecretAsync("sample-secret");
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == "synthetic-challenge"
        && read.Value.Properties.ContentType == "text/plain" && read.Value.Properties.Tags["purpose"] == "challenge",
        "The authenticated resend preserves the JSON body.");
    var audience = VaultAudience(server);
    Check(issuer.Statistics()["scopes"]!.AsArray().Any(scope => scope!.GetValue<string>() == $"{audience}/.default"),
        "The credential requests the challenged resource scope.");
    Check(issuer.Statistics()["requests"]![$"/{Authority.Tenant}/oauth2/v2.0/token"]!.GetValue<int>() > 0,
        "The credential authenticates in the challenged tenant.");
  }

  static async Task test_dotnet_default_challenge_verification_needs_a_subdomain_host(
      Product server, ClientSecretCredential credential, HttpClient http)
  {
    var client = new SecretClient(new Uri(server.Vault), credential,
        new SecretClientOptions { Transport = new HttpClientTransport(http) });
    Check((await client.SetSecretAsync("sample-secret", "synthetic-default-verification"))
        .GetRawResponse().Status == 200, "The localhost subdomain passes default challenge verification.");
  }

  static string VaultAudience(Product server)
  {
    var uri = new Uri(server.Vault);
    return $"{uri.Scheme}://azure-double.localhost:{uri.Port}";
  }

  static void BearerChallenge(string? challenge, Product server, Authority issuer)
  {
    Check(challenge is not null && challenge.StartsWith("Bearer ", StringComparison.OrdinalIgnoreCase),
        "The response has a Bearer challenge.");
    var fields = challenge![7..].Split(',').Select(field => field.Trim().Split('=', 2))
        .ToDictionary(field => field[0], field => field[1].Trim('"'), StringComparer.OrdinalIgnoreCase);
    Check(fields["resource"] == VaultAudience(server)
        && fields["authorization"] == $"{issuer.MetadataOrigin}{Authority.Tenant}",
        "The challenge supplies the configured tenant and the vault's own host as the resource.");
  }

  static async Task<HashSet<string>> VersionSet(SecretClient client, string name)
  {
    var versions = new HashSet<string>();
    await foreach (var item in client.GetPropertiesOfSecretVersionsAsync(name)) versions.Add(item.Version);
    return versions;
  }

  static async Task RejectedToken(SecretClient observer, Product server, HttpClient http, Authority issuer, bool write)
  {
    var before = (await observer.GetSecretAsync("sample-secret")).Value;
    var versions = await VersionSet(observer, before.Name);
    var invalid = FreshClient(server, http, issuer);
    Responses.Clear();
    ErrorResponses.Clear();
    await ExpectStatus(async () =>
    {
      if (write) await invalid.SetSecretAsync(before.Name, "synthetic-rejected");
      else await invalid.GetSecretAsync(before.Name);
    }, 401);
    var rejected = Responses.Where(response => response.Uri.AbsolutePath.StartsWith("/secrets/")
        && response.Status == 401).ToList();
    Check(rejected.Count >= 2 && rejected.Any(response => response.Authenticated), "Both missing and rejected bearers receive 401.");
    foreach (var response in rejected) BearerChallenge(response.Challenge, server, issuer);
    Check(ErrorResponses.Count >= 2 && ErrorResponses.All(response => response.Status == 401 && response.Envelope),
        "Rejected tokens return the documented JSON error envelope.");
    var read = (await observer.GetSecretAsync(before.Name)).Value;
    Check(read.Value == before.Value && read.Properties.Version == before.Properties.Version
        && (await VersionSet(observer, before.Name)).SetEquals(versions), "Rejected tokens preserve value and version set.");
  }

  static async Task test_dotnet_token_validation(SecretClient client, Product server, HttpClient http, Authority issuer)
  {
    await client.SetSecretAsync("sample-secret", "synthetic-token");
    var observer = FreshClient(server, http, issuer, true);
    foreach (var versionOne in new[] { true, false })
    {
      issuer.VersionOne = versionOne;
      var valid = FreshClient(server, http, issuer);
      var read = await valid.GetSecretAsync("sample-secret");
      Check(read.GetRawResponse().Status == 200 && read.Value.Value == "synthetic-token", "Valid v1 and v2 tokens permit GET.");
      foreach (var variant in new[] { "signature", "issuer", "tenant", "audience", "expired" })
      {
        issuer.Variant = variant;
        await RejectedToken(observer, server, http, issuer, true);
        issuer.Variant = null;
      }
    }
  }

  static async Task test_dotnet_key_vault_audience_alias(SecretClient client, Product server, HttpClient http, Authority issuer)
  {
    await client.SetSecretAsync("sample-secret", "synthetic-audience");
    var observer = FreshClient(server, http, issuer, true);
    foreach (var versionOne in new[] { true, false })
    {
      issuer.VersionOne = versionOne;
      foreach (var audience in new[] { VaultAudience(server), "cfa8b339-82a2-471a-a3c9-0fc0be7a4093" })
      {
        var token = issuer.Mint(new JsonObject { ["aud"] = audience });
        var request = new HttpRequestMessage(HttpMethod.Get,
            $"{server.Vault}secrets/sample-secret?api-version=2026-04-01");
        request.Headers.Authorization = new System.Net.Http.Headers.AuthenticationHeaderValue("Bearer", token);
        var response = await http.SendAsync(request);
        var read = JsonNode.Parse(await response.Content.ReadAsStringAsync());
        Check(response.StatusCode == System.Net.HttpStatusCode.OK && read!["value"]!.GetValue<string>() == "synthetic-audience",
            "Both the vault's own audience and the Key Vault audience alias permit GET.");
      }
      issuer.Variant = "audience";
      await RejectedToken(observer, server, http, issuer, false);
      issuer.Variant = null;
    }
  }

  static async Task test_dotnet_purge_protection_preserves_recovery(SecretClient client, Product server, HttpClient http)
  {
    await server.ChangeConfiguration(http, document => document["purgeProtection"] = true);
    var original = (await client.SetSecretAsync("protected-secret", "synthetic-protected")).Value;
    await (await client.StartDeleteSecretAsync(original.Name)).WaitForCompletionAsync();
    try
    {
      await client.PurgeDeletedSecretAsync(original.Name);
      throw new InvalidOperationException("Early purge succeeded with purge protection.");
    }
    catch (RequestFailedException error) { Check(error.Status >= 400, "Early purge returns a non-success response."); }
    Check((await client.GetDeletedSecretAsync(original.Name)).Value.Properties.Version == original.Properties.Version,
        "Early purge preserves the deleted version.");
    await (await client.StartRecoverDeletedSecretAsync(original.Name)).WaitForCompletionAsync();
    var read = (await client.GetSecretAsync(original.Name, original.Properties.Version)).Value;
    Check(read.Value == original.Value, "Recovery after rejected purge restores the original value.");
  }

  static async Task test_https_authority_certificate(Product server, HttpClient http, Authority issuer)
  {
    issuer.HttpsMetadata = true;
    await server.ChangeConfiguration(http, document => document["authority"] = issuer.MetadataOrigin);
    Check(Environment.GetEnvironmentVariable("AZURE_DOUBLE_AUTHORITY_ROOT") is null, "No environment authority root is set.");
    var client = FreshClient(server, http, issuer);
    var secret = await client.SetSecretAsync("certificate-secret", "synthetic-certificate");
    Check(secret.GetRawResponse().Status == 200
        && (await client.GetSecretAsync(secret.Value.Name)).Value.Value == secret.Value.Value,
        "The product's --trust-root permits HTTPS discovery and key retrieval.");
  }
}
