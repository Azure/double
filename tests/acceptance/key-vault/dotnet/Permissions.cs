using System.Text.Json.Nodes;
using Azure;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;

static partial class Tests
{
  static async Task test_deleted_secret_not_found(SecretClient client)
  {
    var name = $"deleted-{Guid.NewGuid():N}";
    await client.SetSecretAsync(name, "synthetic-first");
    await client.SetSecretAsync(name, "synthetic-second");
    var deleted = await client.StartDeleteSecretAsync(name);
    Check(deleted.GetRawResponse().Status == 200, "Delete returns 200.");
    await deleted.WaitForCompletionAsync();
    try
    {
      await client.GetSecretAsync(name);
      throw new InvalidOperationException("A deleted secret was returned through the active route.");
    }
    catch (RequestFailedException error)
    {
      Check(error.Status == 404 && error.ErrorCode == "SecretNotFound", "The released client reports SecretNotFound.");
      Check(!error.Message.Contains("synthetic-second"), "The error contains no deleted value.");
    }
  }

  static async Task test_version_one_access_token(SecretClient client)
  {
    var name = $"version-one-{Guid.NewGuid():N}";
    var secret = await client.SetSecretAsync(name, "synthetic-version-one");
    var read = await client.GetSecretAsync(name, secret.Value.Properties.Version);
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == secret.Value.Value,
        "A signature-validated v1 access token authorizes the released client.");
  }

  static async Task test_version_two_access_token(SecretClient client)
  {
    var name = $"version-two-{Guid.NewGuid():N}";
    var secret = await client.SetSecretAsync(name, "synthetic-version-two");
    var read = await client.GetSecretAsync(name, secret.Value.Properties.Version);
    Check(read.GetRawResponse().Status == 200 && read.Value.Value == secret.Value.Value,
        "A signature-validated v2 access token authorizes the released client.");
  }

  static async Task ExpectForbidden(Func<Task> operation)
  {
    try
    {
      await operation();
      throw new InvalidOperationException("An operation without its permission succeeded.");
    }
    catch (RequestFailedException error)
    {
      Check(error.Status == 403, "The authenticated request without permission returns 403.");
      Check(!error.Message.Contains("synthetic-value"), "A denied request returns no secret value.");
    }
  }

  static async Task<string> Snapshot(SecretClient observer)
  {
    var active = new SortedDictionary<string, JsonNode>();
    await foreach (var secret in observer.GetPropertiesOfSecretsAsync())
    {
      await foreach (var version in observer.GetPropertiesOfSecretVersionsAsync(secret.Name))
      {
        var read = await observer.GetSecretAsync(secret.Name, version.Version);
        active.Add(read.Value.Id.ToString(), JsonNode.Parse(read.GetRawResponse().Content.ToString())!);
      }
    }
    var deleted = new SortedDictionary<string, JsonNode>();
    await foreach (var item in observer.GetDeletedSecretsAsync())
    {
      var read = await observer.GetDeletedSecretAsync(item.Name);
      deleted.Add(item.Name, JsonNode.Parse(read.GetRawResponse().Content.ToString())!);
    }
    return System.Text.Json.JsonSerializer.Serialize(new { active, deleted });
  }

  static Task Reset(SecretClient observer) => Unreported(async () =>
  {
    var active = new List<string>();
    await foreach (var item in observer.GetPropertiesOfSecretsAsync()) active.Add(item.Name);
    foreach (var name in active)
      await (await observer.StartDeleteSecretAsync(name)).WaitForCompletionAsync();
    var deleted = new List<string>();
    await foreach (var item in observer.GetDeletedSecretsAsync()) deleted.Add(item.Name);
    foreach (var name in deleted)
      Check((await observer.PurgeDeletedSecretAsync(name)).Status == 204, "The fixture purges its deleted names.");
    foreach (var name in deleted) await WaitForPurge(observer, name);
  });

  static async Task test_access_policy_secret_permissions(
      SecretClient client, Product server, HttpClient http, Authority issuer)
  {
    var credential = new ClientSecretCredential(Authority.Tenant, Authority.ObserverApplication,
        Guid.NewGuid().ToString(), new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          Transport = new HttpClientTransport(http)
        });
    var observer = new SecretClient(new Uri(server.Vault), credential, new SecretClientOptions
    {
      Transport = new HttpClientTransport(http)
    });
    var permissions = new[] { "set", "get", "list", "delete", "recover", "purge", "backup", "restore" };
    foreach (var user in new[] { false, true })
    {
      issuer.UserCaller = user;
      server.GrantPrincipal = user ? Authority.User : Authority.Principal;
      client = FreshClient(server, http, issuer);
      foreach (var operation in new[]
      {
      "set", "get", "update", "list", "versions", "delete", "deleted-get", "deleted-list",
      "recover", "purge", "backup", "restore"
    })
      {
        var name = $"permission-{Guid.NewGuid():N}";
        var removed = $"removed-{Guid.NewGuid():N}";
        var first = await observer.SetSecretAsync(name, "synthetic-value-first");
        var latest = await observer.SetSecretAsync(name, "synthetic-value-second");
        await observer.SetSecretAsync(removed, "synthetic-value-deleted");
        await (await observer.StartDeleteSecretAsync(removed)).WaitForCompletionAsync();
        var backup = await observer.BackupSecretAsync(name);
        if (operation == "restore")
        {
          await (await observer.StartDeleteSecretAsync(name)).WaitForCompletionAsync();
          await observer.PurgeDeletedSecretAsync(name);
        }
        var permission = operation switch
        {
          "update" => "set",
          "versions" or "deleted-list" => "list",
          "deleted-get" => "get",
          _ => operation
        };
        async Task Invoke()
        {
          switch (operation)
          {
            case "set":
              Check((await client.SetSecretAsync(name, "synthetic-value-third")).GetRawResponse().Status == 200,
                  "A permitted set succeeds.");
              Check((await observer.GetSecretAsync(name)).Value.Value == "synthetic-value-third",
                  "The permitted set stores the supplied value."); break;
            case "get":
              var read = await client.GetSecretAsync(name);
              Check(read.GetRawResponse().Status == 200 && read.Value.Value == latest.Value.Value,
                  "A permitted get returns the stored value."); break;
            case "update":
              latest.Value.Properties.ContentType = "text/plain";
              Check((await client.UpdateSecretPropertiesAsync(latest.Value.Properties)).GetRawResponse().Status == 200,
                  "A permitted property update succeeds.");
              var updated = (await observer.GetSecretAsync(name)).Value;
              Check(updated.Properties.ContentType == "text/plain" && updated.Value == latest.Value.Value,
                  "The permitted property update preserves the value."); break;
            case "list":
              var names = new List<string>();
              await foreach (var page in client.GetPropertiesOfSecretsAsync().AsPages())
              {
                Check(page.GetRawResponse().Status == 200, "A permitted list succeeds.");
                names.AddRange(page.Values.Select(item => item.Name));
              }
              Check(names.SequenceEqual([name]), "The permitted list returns the active fixture."); break;
            case "versions":
              var versions = new List<string>();
              await foreach (var page in client.GetPropertiesOfSecretVersionsAsync(name).AsPages())
              {
                Check(page.GetRawResponse().Status == 200, "A permitted version list succeeds.");
                versions.AddRange(page.Values.Select(item => item.Version));
              }
              Check(versions.Count == 2 && versions.ToHashSet().SetEquals(
                  [first.Value.Properties.Version, latest.Value.Properties.Version]),
                  "The permitted version list returns both versions."); break;
            case "delete":
              var deletion = await client.StartDeleteSecretAsync(name);
              Check(deletion.GetRawResponse().Status == 200, "A permitted deletion succeeds."); break;
            case "deleted-get":
              var deleted = await client.GetDeletedSecretAsync(removed);
              // The published Get Deleted Secret example omits "value" from the response body, so the
              // deserialized secret carries no value here; the fixture's identity is checked instead.
              Check(deleted.GetRawResponse().Status == 200 && deleted.Value.Value is null
                  && deleted.Value.Name == removed,
                  "A permitted deleted-secret get returns the fixture without a value."); break;
            case "deleted-list":
              var deletedNames = new List<string>();
              await foreach (var page in client.GetDeletedSecretsAsync().AsPages())
              {
                Check(page.GetRawResponse().Status == 200, "A permitted deleted-secret list succeeds.");
                deletedNames.AddRange(page.Values.Select(item => item.Name));
              }
              Check(deletedNames.SequenceEqual([removed]), "The permitted deleted list returns the fixture."); break;
            case "recover":
              var recovery = await client.StartRecoverDeletedSecretAsync(removed);
              Check(recovery.GetRawResponse().Status == 200, "A permitted recovery succeeds.");
              Check((await observer.GetSecretAsync(removed)).Value.Value == "synthetic-value-deleted",
                  "The permitted recovery restores the value."); break;
            case "purge":
              Check((await client.PurgeDeletedSecretAsync(removed)).Status == 204, "A permitted purge succeeds."); break;
            case "backup":
              var bytes = await client.BackupSecretAsync(name);
              Check(bytes.GetRawResponse().Status == 200 && bytes.Value.Length > 0, "A permitted backup returns bytes.");
              await (await observer.StartDeleteSecretAsync(name)).WaitForCompletionAsync();
              await observer.PurgeDeletedSecretAsync(name);
              await observer.RestoreSecretBackupAsync(bytes.Value);
              Check((await observer.GetSecretAsync(name, first.Value.Properties.Version)).Value.Value == first.Value.Value
                  && (await observer.GetSecretAsync(name)).Value.Value == latest.Value.Value,
                  "The permitted backup preserves both versions."); break;
            case "restore":
              Check((await client.RestoreSecretBackupAsync(backup.Value)).GetRawResponse().Status == 200,
                  "A permitted restoration succeeds.");
              Check((await observer.GetSecretAsync(name, first.Value.Properties.Version)).Value.Value == first.Value.Value,
                  "Restoration preserves the first version.");
              Check((await observer.GetSecretAsync(name)).Value.Value == latest.Value.Value,
                  "Restoration preserves the latest version."); break;
          }
        }
        await server.Permissions(http);
        var before = await Snapshot(observer);
        ErrorResponses.Clear();
        await ExpectForbidden(Invoke);
        Check(ErrorResponses.Any(response => response.Status == 403 && response.Envelope),
            "Denied operations return a JSON error envelope.");
        Check(await Snapshot(observer) == before, "Denied operations preserve all observable secret state.");
        await server.Permissions(http, permission);
        await Invoke();
        await Reset(observer);
      }
      await server.Permissions(http, "get");
      var final = await observer.SetSecretAsync($"get-only-{Guid.NewGuid():N}", "synthetic-value-get-only");
      Check((await client.GetSecretAsync(final.Value.Name)).Value.Value == final.Value.Value, "A get-only caller can read.");
      await ExpectForbidden(async () => { await foreach (var _ in client.GetPropertiesOfSecretsAsync()) { } });
      await ExpectForbidden(async () => { await client.SetSecretAsync(final.Value.Name, "synthetic-value-denied"); });
      Check((await observer.GetSecretAsync(final.Value.Name)).Value.Value == final.Value.Value, "A denied set preserves the value.");
      await server.Permissions(http, permissions);
      await server.Permissions(http);
      await Reset(observer);
    }
    issuer.UserCaller = true;
    client = FreshClient(server, http, issuer);
    var grouped = await observer.SetSecretAsync("group-secret", "synthetic-group");
    await ExpectForbidden(() => client.GetSecretAsync(grouped.Value.Name));
    await server.ChangeConfiguration(http, document =>
        document["grants"]![Authority.Group] = new JsonArray("get"));
    Check((await client.GetSecretAsync(grouped.Value.Name)).Value.Value == grouped.Value.Value,
        "A direct group member receives GET access through its group grant.");
  }
}
