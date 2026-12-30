// Runs each locked App Configuration scenario with the released Azure.Data.AppConfiguration 1.11.2
// and Azure.Identity 1.21.0 clients against Azure Double, offline. Each test creates its own store
// through the management API and reads the store's connection string from the response; no
// credential is written in this file.
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Data.AppConfiguration;
using Azure.Identity;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return;
}

var tests = new Dictionary<string, Func<Task>>
{
    ["appconfig-set-and-get-setting-metadata"] = test_set_and_get_setting_metadata,
    ["appconfig-same-key-different-labels"] = test_same_key_different_labels,
    ["appconfig-add-if-absent"] = test_add_if_absent,
    ["appconfig-update-if-match"] = test_update_if_match,
    ["appconfig-read-if-changed"] = test_read_if_changed,
    ["appconfig-list-filters-pages-select"] = test_list_filters_pages_select,
    ["appconfig-delete-then-not-found"] = test_delete_then_not_found,
    ["appconfig-read-only-lock"] = test_read_only_lock,
    ["appconfig-list-revisions"] = test_list_revisions,
    ["appconfig-typed-settings"] = test_typed_settings,
    ["appconfig-hmac-wrong-secret"] = test_hmac_wrong_secret,
    ["appconfig-entra-token-flow"] = test_entra_token_flow,
    ["appconfig-entra-token-rejected"] = test_entra_token_rejected,
    ["appconfig-entra-write-without-role"] = test_entra_write_without_role,
    ["appconfig-entra-write-as-reader"] = test_entra_write_as_reader,
    ["appconfig-entra-role-through-group"] = test_entra_role_through_group,
    ["appconfig-entra-write-from-another-tenant"] = test_entra_write_from_another_tenant,
    ["appconfig-page-of-another-store"] = test_page_of_another_store,
    ["appconfig-weak-etag"] = test_weak_etag,
    ["appconfig-quoted-wildcard"] = test_quoted_wildcard,
    ["appconfig-whole-etag"] = test_whole_etag,
    ["appconfig-lock-before-condition"] = test_lock_before_condition,
    ["appconfig-invalid-key"] = test_invalid_key,
};

if (args is ["--results", var results])
{
    var cases = new List<object>();
    foreach (var test in tests)
    {
        Gen.Scenario = test.Key;
        string outcome, detail;
        try
        {
            await test.Value();
            (outcome, detail) = ("passed", "The released client matched the expected result.");
        }
        catch (RequestFailedException error)
        {
            (outcome, detail) = ("failed", error.Status == 0
                ? "The client received no HTTP response."
                : $"Unexpected status {error.Status}.");
        }
        catch (ScenarioFailure error)
        {
            (outcome, detail) = ("failed", error.Message);
        }
        catch (Exception error)
        {
            (outcome, detail) = ("failed", error.GetType().Name + ": " + error.Message);
        }
        cases.Add(new
        {
            id = test.Key,
            outcome,
            detail,
            tests = new[] { $"tests/acceptance/app-configuration/dotnet/Program.cs::{TestName(test.Key)}" },
        });
    }
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    if (Environment.GetEnvironmentVariable("APP_CONFIGURATION_GENERATED") is { } generated)
        File.WriteAllText(generated, JsonSerializer.Serialize(new { seed = Gen.Seed, values = Gen.Values }));
    return;
}
await tests.Single(test => TestName(test.Key) == args.Single()).Value();

static string TestName(string id) => "test_" + id["appconfig-".Length..].Replace('-', '_');

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool condition, string message)
{
    if (!condition) throw new ScenarioFailure(message);
}

static string Setting(string name, string fallback) => Environment.GetEnvironmentVariable(name) ?? fallback;

// The portal listener, which serves the management API.
static string Portal() => Setting("APP_CONFIGURATION_PORTAL", "http://127.0.0.1:7400/");

// The instance's Microsoft Entra authority.
static string Authority() => Setting("APP_CONFIGURATION_AUTHORITY", "https://localhost:7402/");

static HttpClient Http() => new(new SocketsHttpHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(30) };

// Creates a store with a name of its own through the management API, and returns its endpoint and
// connection string. A store with a tenant takes that tenant's tokens, and grants a data role to
// each object ID in `grants`.
static async Task<(string Endpoint, string ConnectionString)> CreateStore(string? tenant = null, Dictionary<string, string>? grants = null)
{
    using var http = Http();
    var name = Gen.Store();
    var store = new JsonObject { ["name"] = name };
    if (tenant != null) store["tenant"] = tenant;
    if (grants != null) store["grants"] = JsonSerializer.SerializeToNode(grants);
    using var response = await http.PostAsync($"{Portal()}api/management/app-configuration/stores",
        new StringContent(store.ToJsonString(), Encoding.UTF8, "application/json"));
    Check(response.IsSuccessStatusCode, $"The management API creates the store: {(int)response.StatusCode}.");
    var created = JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
    return (created["endpoint"]!.GetValue<string>(), created["connectionString"]!.GetValue<string>());
}

static async Task<ConfigurationClient> Client()
{
    var (_, connectionString) = await CreateStore();
    return new ConfigurationClient(connectionString, new ConfigurationClientOptions());
}

static async Task test_set_and_get_setting_metadata()
{
    var client = await Client();
    var tags = new Dictionary<string, string> { [Gen.Text("tag-name-1")] = Gen.Text("tag-value-1"), [Gen.Text("tag-name-2")] = Gen.Text("tag-value-2") };
    var value = Gen.Text("value");
    var contentType = Gen.Record("content-type", "text/x-" + Gen.Hex("content-type"));
    var description = Gen.Text("description");
    var sent = new ConfigurationSetting(Gen.Key("color"), value) { ContentType = contentType, Description = description };
    foreach (var tag in tags) sent.Tags[tag.Key] = tag.Value;
    var put = client.SetConfigurationSetting(sent);
    var get = client.GetConfigurationSetting(Gen.Key("color"));
    foreach (var response in new[] { put, get })
    {
        var raw = response.GetRawResponse();
        var setting = response.Value;
        Check(raw.Status == 200, $"The answer is 200, not {raw.Status}.");
        Check(setting.Key == Gen.Key("color") && setting.Label == null, "The key matches and the label is null.");
        Check(setting.Value == value && setting.ContentType == contentType, "The value and content type match.");
        Check(setting.Description == description, "The description matches.");
        Check(setting.Tags.Count == tags.Count && tags.All(tag => setting.Tags[tag.Key] == tag.Value), "The tags match.");
        Check(setting.IsReadOnly == false, "The setting isn't locked.");
        Check(setting.ETag != default && !string.IsNullOrEmpty(setting.ETag.ToString()), "The setting has an ETag.");
        Check(raw.Headers.ETag == setting.ETag, "The ETag header equals the body's etag.");
        Check(setting.LastModified.HasValue, "The setting has a last-modified time.");
    }
    Check(get.Value.ETag == put.Value.ETag, "The read returns the write's ETag.");
    Check(get.Value.LastModified == put.Value.LastModified, "The read returns the write's last-modified time.");
}

static async Task test_same_key_different_labels()
{
    var client = await Client();
    var blue = client.SetConfigurationSetting(Gen.Key("theme"), "blue", "a");
    var green = client.SetConfigurationSetting(Gen.Key("theme"), "green", "b");
    Check(blue.GetRawResponse().Status == 200 && green.GetRawResponse().Status == 200, "Each write answers 200.");
    var a = client.GetConfigurationSetting(Gen.Key("theme"), "a").Value;
    var b = client.GetConfigurationSetting(Gen.Key("theme"), "b").Value;
    Check(a.Value == "blue" && a.Label == "a", "Label a reads blue.");
    Check(b.Value == "green" && b.Label == "b", "Label b reads green.");
    Check(a.ETag != b.ETag, "Each key-value has its own ETag.");
}

static async Task test_add_if_absent()
{
    var client = await Client();
    var added = client.AddConfigurationSetting(Gen.Key("added"), "v1", "prod");
    var status = added.GetRawResponse().Status;
    Check((status == 200 || status == 201) && added.Value.Value == "v1", "The first add stores v1.");
    try
    {
        client.AddConfigurationSetting(Gen.Key("added"), "v2", "prod");
        throw new ScenarioFailure("The second add succeeded.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 412, $"The second add fails with 412, not {error.Status}.");
        Check(error.GetRawResponse()?.Content.ToMemory().Length is null or 0, "The 412 has no body.");
    }
    Check(client.GetConfigurationSetting(Gen.Key("added"), "prod").Value.Value == "v1", "The value stays v1.");
}

static async Task test_update_if_match()
{
    var client = await Client();
    client.SetConfigurationSetting(Gen.Key("counter"), "v1");
    var read = client.GetConfigurationSetting(Gen.Key("counter")).Value;
    var e1 = read.ETag;
    read.Value = "v2";
    var updated = client.SetConfigurationSetting(read, onlyIfUnchanged: true);
    Check(updated.GetRawResponse().Status == 200 && updated.Value.Value == "v2", "The matching update writes v2.");
    var e2 = updated.Value.ETag;
    Check(e2 != e1, "The update gives a new ETag.");
    var stale = new ConfigurationSetting(Gen.Key("counter"), "v3", null, e1);
    try
    {
        client.SetConfigurationSetting(stale, onlyIfUnchanged: true);
        throw new ScenarioFailure("The stale update succeeded.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 412, $"The stale update fails with 412, not {error.Status}.");
    }
    var after = client.GetConfigurationSetting(Gen.Key("counter")).Value;
    Check(after.Value == "v2" && after.ETag == e2, "The failed update changes nothing.");
}

static async Task test_read_if_changed()
{
    var client = await Client();
    client.SetConfigurationSetting(Gen.Key("watched"), "v1");
    var read = client.GetConfigurationSetting(Gen.Key("watched")).Value;
    var unchanged = client.GetConfigurationSetting(read, onlyIfChanged: true);
    Check(unchanged.GetRawResponse().Status == 304 && !unchanged.HasValue, "An unchanged setting answers 304 with no value.");
    client.SetConfigurationSetting(Gen.Key("watched"), "v2");
    var changed = client.GetConfigurationSetting(read, onlyIfChanged: true);
    Check(changed.GetRawResponse().Status == 200 && changed.Value.Value == "v2", "A changed setting answers 200 with v2.");
    Check(changed.Value.ETag != read.ETag, "The changed setting has a new ETag.");
}

static async Task test_list_filters_pages_select()
{
    var client = await Client();
    for (var index = 0; index < 150; index++) client.SetConfigurationSetting($"app:item:{index:000}", $"value-{index}", "prod");
    for (var index = 0; index < 10; index++) client.SetConfigurationSetting($"app:item:{index:000}", "test-value", "test");
    for (var index = 0; index < 5; index++) client.SetConfigurationSetting($"other:{index:000}", "other-value", "prod");
    var selector = new SettingSelector
    {
        KeyFilter = "app:item:*",
        LabelFilter = "prod",
        Fields = SettingFields.Key | SettingFields.Label | SettingFields.Value,
    };
    var seen = new HashSet<(string, string?, string?)>();
    var pages = client.GetConfigurationSettings(selector).AsPages().ToList();
    // One page would pass every check below without the client following a next link.
    Check(pages.Count >= 2, $"The client follows a next link to at least two pages, not {pages.Count}.");
    for (var index = 0; index < pages.Count; index++)
    {
        var page = pages[index];
        Check(page.GetRawResponse().Status == 200, "Every page answers 200.");
        var last = index == pages.Count - 1;
        Check(last == (page.ContinuationToken == null), "Every page but the last has a next link.");
        foreach (var setting in page.Values)
        {
            Check(seen.Add((setting.Key, setting.Label, setting.Value)), "Each setting comes once.");
            Check(setting.ContentType == null && setting.LastModified == null && setting.ETag == default,
                "Each item carries only the selected fields.");
        }
    }
    var expected = Enumerable.Range(0, 150).Select(index => ($"app:item:{index:000}", (string?)"prod", (string?)$"value-{index}"));
    Check(seen.SetEquals(expected), $"The pages hold exactly the 150 matching settings, not {seen.Count}.");
    foreach (var page in pages)
    {
        using var body = JsonDocument.Parse(page.GetRawResponse().Content.ToMemory());
        foreach (var item in body.RootElement.GetProperty("items").EnumerateArray())
            Check(item.EnumerateObject().All(field => field.Name is "key" or "label" or "value"), "No item carries other fields.");
    }
}

static async Task test_delete_then_not_found()
{
    var client = await Client();
    client.SetConfigurationSetting(Gen.Key("removed"), "v1");
    var deleted = client.DeleteConfigurationSetting(Gen.Key("removed"));
    var status = deleted.Status;
    Check(status == 200 || status == 204, $"The delete answers 200 or 204, not {status}.");
    if (status == 200)
    {
        var body = JsonNode.Parse(deleted.Content.ToString())!;
        Check(body["key"]!.GetValue<string>() == Gen.Key("removed") && body["value"]!.GetValue<string>() == "v1", "The delete returns the key-value.");
    }
    try
    {
        client.GetConfigurationSetting(Gen.Key("removed"));
        throw new ScenarioFailure("The deleted setting was read.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 404, $"The read fails with 404, not {error.Status}.");
    }
}

static async Task test_read_only_lock()
{
    var client = await Client();
    client.SetConfigurationSetting(Gen.Key("frozen"), "v1");
    var locked = client.SetReadOnly(Gen.Key("frozen"), true);
    Check(locked.GetRawResponse().Status == 200 && locked.Value.IsReadOnly == true && locked.Value.Value == "v1", "The lock answers 200 with locked true.");
    try
    {
        client.SetConfigurationSetting(Gen.Key("frozen"), "v2");
        throw new ScenarioFailure("The write to the read-only setting succeeded.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 409, $"The write fails with 409, not {error.Status}.");
        var raw = error.GetRawResponse()!;
        Check(raw.Headers.ContentType?.StartsWith("application/problem+json") == true, "The 409 is application/problem+json.");
        var problem = JsonNode.Parse(raw.Content.ToString())!;
        Check(problem["type"]!.GetValue<string>() == "https://azconfig.io/errors/key-locked", "The problem type is key-locked.");
        Check(problem["status"]!.GetValue<int>() == 409, "The problem status is 409.");
    }
    Check(client.GetConfigurationSetting(Gen.Key("frozen")).Value.Value == "v1", "The value stays v1.");
    var unlocked = client.SetReadOnly(Gen.Key("frozen"), false);
    Check(unlocked.GetRawResponse().Status == 200 && unlocked.Value.IsReadOnly == false, "The unlock answers 200 with locked false.");
    var written = client.SetConfigurationSetting(Gen.Key("frozen"), "v3");
    Check(written.GetRawResponse().Status == 200 && written.Value.Value == "v3" && written.Value.IsReadOnly == false, "The write goes through.");
}

static async Task test_list_revisions()
{
    var client = await Client();
    foreach (var value in new[] { "v1", "v2", "v3" }) client.SetConfigurationSetting(Gen.Key("history"), value);
    var revisions = new List<ConfigurationSetting>();
    foreach (var page in client.GetRevisions(Gen.Key("history")).AsPages())
    {
        Check(page.GetRawResponse().Status == 200, "Every page answers 200.");
        revisions.AddRange(page.Values);
    }
    Check(revisions.Count == 3 && revisions.All(revision => revision.Key == Gen.Key("history")), "Three revisions of the key.");
    Check(revisions.Select(revision => revision.Value).Order().SequenceEqual(new[] { "v1", "v2", "v3" }), "The revisions hold v1, v2, and v3.");
    Check(revisions.Select(revision => revision.ETag).Distinct().Count() == 3, "Each revision has its own ETag.");
    Check(revisions.All(revision => revision.LastModified.HasValue), "Each revision has a last-modified time.");
}

static async Task test_typed_settings()
{
    var client = await Client();
    var flag = client.SetConfigurationSetting(new FeatureFlagConfigurationSetting("beta", isEnabled: true));
    var secretId = new Uri("https://contoso.vault.azure.net/secrets/db-password");
    var reference = client.SetConfigurationSetting(new SecretReferenceConfigurationSetting("db-password", secretId));
    Check(flag.GetRawResponse().Status == 200 && reference.GetRawResponse().Status == 200, "Each write answers 200.");
    var readFlag = client.GetConfigurationSetting(".appconfig.featureflag/beta");
    var readReference = client.GetConfigurationSetting("db-password");
    Check(readFlag.Value.ContentType == flag.Value.ContentType && readFlag.Value.Value == flag.Value.Value, "The flag round-trips.");
    Check(readReference.Value.ContentType == reference.Value.ContentType && readReference.Value.Value == reference.Value.Value, "The reference round-trips.");
    Check(readFlag.Value is FeatureFlagConfigurationSetting { FeatureId: "beta", IsEnabled: true } typed
        && typed.Key == ".appconfig.featureflag/beta", "The client reads a FeatureFlagConfigurationSetting.");
    Check(readReference.Value is SecretReferenceConfigurationSetting secret && secret.SecretId == secretId,
        "The client reads a SecretReferenceConfigurationSetting.");
}

static async Task test_hmac_wrong_secret()
{
    var (_, connectionString) = await CreateStore();
    var wrong = Convert.ToBase64String(Guid.NewGuid().ToByteArray().Concat(Guid.NewGuid().ToByteArray()).ToArray());
    var parts = connectionString.Split(';').Select(part => part.StartsWith("Secret=") ? $"Secret={wrong}" : part);
    var client = new ConfigurationClient(string.Join(';', parts));
    try
    {
        client.GetConfigurationSetting(Gen.Key("any"));
        throw new ScenarioFailure("The request signed with a wrong secret succeeded.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 401, $"The request fails with 401, not {error.Status}.");
        var challenge = error.GetRawResponse()?.Headers.TryGetValue("WWW-Authenticate", out var value) == true ? value : null;
        Check(challenge == "HMAC-SHA256 error=\"invalid_token\" error_description=\"Invalid Signature\", Bearer",
            $"The challenge names the invalid signature, not {challenge}.");
    }
}

// Imports a tenant with a client application for each name, each with a generated secret and a
// service principal, and the App Configuration resource, through the management API. Returns the
// tenant's ID and, for each application, its service principal's object ID and the credential it
// signs in with.
static async Task<(string Tenant, Caller[] Callers)> ImportTenant(string name, params string[] applications)
{
    var tenant = Gen.Id(name);
    var registrations = new JsonArray();
    var principals = new JsonArray(new JsonObject
    {
        ["id"] = Guid.NewGuid().ToString(),
        ["appId"] = Guid.NewGuid().ToString(),
        ["servicePrincipalNames"] = new JsonArray("https://appconfig.azure.com"),
    });
    var callers = new List<Caller>();
    foreach (var application in applications)
    {
        var appId = Gen.Id(application);
        var objectId = Gen.Id(application + "-principal");
        var secret = Convert.ToBase64String(Guid.NewGuid().ToByteArray());
        registrations.Add(new JsonObject
        {
            ["id"] = Guid.NewGuid().ToString(),
            ["appId"] = appId,
            ["passwordCredentials"] = new JsonArray(new JsonObject
            {
                ["keyId"] = Guid.NewGuid().ToString(),
                ["secretText"] = secret,
                ["startDateTime"] = "2020-01-01T00:00:00Z",
                ["endDateTime"] = "2099-01-01T00:00:00Z",
            }),
        });
        principals.Add(new JsonObject { ["id"] = objectId, ["appId"] = appId });
        callers.Add(new Caller(objectId, new ClientSecretCredential(tenant, appId, secret, new ClientSecretCredentialOptions
        {
            AuthorityHost = new Uri(Authority()),
#if AZURE_DOUBLE_TEST
            // WARNING: Don't keep this setting in production code. It turns off authority
            // validation, so the client doesn't confirm that its sign-in server is a genuine
            // Microsoft one. It's off here only because the client can't validate Azure
            // Double's authority:
            // https://github.com/Azure/double/blob/main/docs/services/entra/README.md#differences-from-azure
            // and https://github.com/Azure/double/issues/986
            DisableInstanceDiscovery = true,
#endif
        })));
    }
    var document = new JsonObject
    {
        ["organization"] = new JsonObject { ["id"] = tenant, ["displayName"] = "Synthetic Tenant" },
        ["applications"] = registrations,
        ["servicePrincipals"] = principals,
    };
    using var http = Http();
    using var imported = await http.PostAsync($"{Portal()}api/management/tenants",
        new StringContent(new JsonObject { ["document"] = document }.ToJsonString(), Encoding.UTF8, "application/json"));
    Check(imported.IsSuccessStatusCode, $"The tenant imports: {(int)imported.StatusCode}.");
    return (tenant, callers.ToArray());
}

// Creates a group of `tenant` that holds `member`, a path such as groups/<object-id>, through the
// management API, and returns the group's object ID.
static async Task<string> CreateGroup(string tenant, string name, string member)
{
    var id = Gen.Id(name);
    var group = new JsonObject
    {
        ["displayName"] = name,
        ["members@odata.bind"] = new JsonArray($"https://graph.microsoft.com/v1.0/{member}"),
    };
    using var http = Http();
    using var created = await http.PutAsync($"{Portal()}api/management/tenants/{tenant}/groups/{id}",
        new StringContent(new JsonObject { ["resource"] = group }.ToJsonString(), Encoding.UTF8, "application/json"));
    Check(created.IsSuccessStatusCode, $"The management API creates the group: {(int)created.StatusCode}.");
    return id;
}

static async Task test_entra_token_flow()
{
    var (tenant, callers) = await ImportTenant("tenant", "application");
    var (endpoint, _) = await CreateStore(tenant, new() { [callers[0].ObjectId] = "App Configuration Data Owner" });
    Check(endpoint.StartsWith("https://"), "The store endpoint is https, which bearer authentication requires.");
    var client = new ConfigurationClient(new Uri(endpoint), callers[0].Credential);
    var put = client.SetConfigurationSetting(Gen.Key("entra"), "v1");
    Check(put.GetRawResponse().Status == 200 && put.Value.Value == "v1", "PUT /kv answers 200 with v1.");
    var get = client.GetConfigurationSetting(Gen.Key("entra"));
    Check(get.GetRawResponse().Status == 200 && get.Value.Value == "v1", "GET /kv/{key} answers 200 with v1.");
    var listed = client.GetConfigurationSettings(new SettingSelector { KeyFilter = Gen.Key("entra") }).Select(setting => setting.Key).ToList();
    Check(listed.SequenceEqual(new[] { Gen.Key("entra") }), "GET /kv lists the one setting.");
    var locked = client.SetReadOnly(Gen.Key("entra"), true);
    Check(locked.GetRawResponse().Status == 200 && locked.Value.IsReadOnly == true, "PUT /locks answers 200 with locked true.");
    var unlocked = client.SetReadOnly(Gen.Key("entra"), false);
    Check(unlocked.GetRawResponse().Status == 200 && unlocked.Value.IsReadOnly == false, "DELETE /locks answers 200 with locked false.");
    var revisions = client.GetRevisions(Gen.Key("entra")).ToList();
    Check(revisions.Any(revision => revision.Value == "v1"), "GET /revisions holds a revision with v1.");
    var deleted = client.DeleteConfigurationSetting(Gen.Key("entra"));
    Check(deleted.Status is 200 or 204, $"DELETE /kv answers 200 or 204, not {deleted.Status}.");
}

static async Task test_entra_token_rejected()
{
    var (endpoint, _) = await CreateStore();
    var client = new ConfigurationClient(new Uri(endpoint), new UnverifiableToken(), new ConfigurationClientOptions());
    try
    {
        client.GetConfigurationSetting(Gen.Key("any"));
        throw new ScenarioFailure("The store accepted a token it can't validate.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 401, $"The request fails with 401, not {error.Status}.");
        var challenge = error.GetRawResponse()?.Headers.TryGetValue("WWW-Authenticate", out var value) == true ? value : "";
        Check(challenge!.Contains("HMAC-SHA256") && challenge.Contains("Bearer error=\"invalid_token\"")
            && challenge.Contains("error_description=\"Authorization token failed validation\""),
            $"The challenge names the failed token, not {challenge}.");
    }
}

// Sends a write, a lock, and a delete that the store must refuse with `status`, and checks with the
// owner's client that each one leaves the setting as the owner wrote it.
static void CheckRefusedWrites(ConfigurationClient owner, ConfigurationClient refused, string key, int status, Action<Response> check)
{
    var written = owner.SetConfigurationSetting(key, "v1");
    Check(written.GetRawResponse().Status == 200, "The data owner's write answers 200.");
    var writes = new (string Name, Action Send)[]
    {
        ("PUT /kv", () => refused.SetConfigurationSetting(key, "v2")),
        ("PUT /locks", () => refused.SetReadOnly(key, true)),
        ("DELETE /kv", () => refused.DeleteConfigurationSetting(key)),
    };
    foreach (var (name, send) in writes)
    {
        try
        {
            send();
        }
        catch (RequestFailedException error)
        {
            Check(error.Status == status, $"{name} fails with {status}, not {error.Status}.");
            check(error.GetRawResponse()!);
            var after = owner.GetConfigurationSetting(key).Value;
            Check(after.Value == "v1" && after.ETag == written.Value.ETag && after.IsReadOnly == false,
                $"The refused {name} leaves the setting unchanged.");
            continue;
        }
        throw new ScenarioFailure($"{name} succeeded.");
    }
}

static async Task test_entra_write_without_role()
{
    var (tenant, callers) = await ImportTenant("tenant", "owner", "stranger");
    var (endpoint, _) = await CreateStore(tenant, new() { [callers[0].ObjectId] = "App Configuration Data Owner" });
    var owner = new ConfigurationClient(new Uri(endpoint), callers[0].Credential);
    var stranger = new ConfigurationClient(new Uri(endpoint), callers[1].Credential);
    CheckRefusedWrites(owner, stranger, Gen.Key("guarded"), 403, _ => { });
    try
    {
        stranger.GetConfigurationSetting(Gen.Key("guarded"));
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 403, $"The read without a role fails with 403, not {error.Status}.");
        return;
    }
    throw new ScenarioFailure("The read without a role succeeded.");
}

static async Task test_entra_write_as_reader()
{
    var (tenant, callers) = await ImportTenant("tenant", "owner", "reader");
    var (endpoint, _) = await CreateStore(tenant, new()
    {
        [callers[0].ObjectId] = "App Configuration Data Owner",
        [callers[1].ObjectId] = "App Configuration Data Reader",
    });
    var owner = new ConfigurationClient(new Uri(endpoint), callers[0].Credential);
    var reader = new ConfigurationClient(new Uri(endpoint), callers[1].Credential);
    CheckRefusedWrites(owner, reader, Gen.Key("guarded"), 403, _ => { });
    Check(reader.GetConfigurationSetting(Gen.Key("guarded")).Value.Value == "v1", "The data reader reads the setting.");
}

static async Task test_entra_role_through_group()
{
    var (tenant, callers) = await ImportTenant("tenant", "owner", "member");
    var inner = await CreateGroup(tenant, "inner-group", $"servicePrincipals/{callers[1].ObjectId}");
    var outer = await CreateGroup(tenant, "outer-group", $"groups/{inner}");
    var (endpoint, _) = await CreateStore(tenant, new()
    {
        [callers[0].ObjectId] = "App Configuration Data Owner",
        [outer] = "App Configuration Data Reader",
    });
    var owner = new ConfigurationClient(new Uri(endpoint), callers[0].Credential);
    var member = new ConfigurationClient(new Uri(endpoint), callers[1].Credential);
    CheckRefusedWrites(owner, member, Gen.Key("guarded"), 403, _ => { });
    Check(member.GetConfigurationSetting(Gen.Key("guarded")).Value.Value == "v1", "The member of the inner group reads the setting.");
}

static async Task test_entra_write_from_another_tenant()
{
    var (tenant, callers) = await ImportTenant("tenant", "owner");
    var (_, others) = await ImportTenant("other-tenant", "outsider");
    var (endpoint, _) = await CreateStore(tenant, new() { [callers[0].ObjectId] = "App Configuration Data Owner" });
    var owner = new ConfigurationClient(new Uri(endpoint), callers[0].Credential);
    var outsider = new ConfigurationClient(new Uri(endpoint), others[0].Credential);
    CheckRefusedWrites(owner, outsider, Gen.Key("guarded"), 401, response =>
    {
        var challenge = response.Headers.TryGetValue("WWW-Authenticate", out var value) ? value : "";
        Check(challenge!.Contains("HMAC-SHA256") && challenge.Contains("Bearer error=\"invalid_token\"")
            && challenge.Contains("The access token is from the wrong issuer."),
            $"The challenge names the wrong issuer, not {challenge}.");
    });
}

static async Task test_page_of_another_store()
{
    var first = await Client();
    var second = await Client();
    for (var index = 0; index < 150; index++)
    {
        first.SetConfigurationSetting($"app:item:{index:000}", "first");
        second.SetConfigurationSetting($"app:item:{index:000}", "second");
    }
    var selector = new SettingSelector { KeyFilter = "app:item:*" };
    var token = first.GetConfigurationSettings(selector).AsPages().First().ContinuationToken;
    Check(token != null, "The first store's first page has a continuation token.");
    var rest = first.GetConfigurationSettings(selector).AsPages(token).SelectMany(page => page.Values).ToList();
    Check(rest.Count is > 0 and < 150 && rest.All(setting => setting.Value == "first"), "The first store continues from its own token.");
    try
    {
        _ = second.GetConfigurationSettings(selector).AsPages(token).ToList();
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 400, $"The second store refuses the token with 400, not {error.Status}.");
        var problem = JsonNode.Parse(error.GetRawResponse()!.Content.ToString())!;
        Check(problem["type"]!.GetValue<string>() == "https://azconfig.io/errors/invalid-argument", "The problem type is invalid-argument.");
        Check(problem["name"]!.GetValue<string>() == "after", "The problem names the after parameter.");
        return;
    }
    throw new ScenarioFailure("The second store continued from the first store's token.");
}

static async Task test_weak_etag()
{
    var client = await Client();
    var written = client.SetConfigurationSetting(Gen.Key("weak"), "v1").Value;
    var weak = new ETag($"W/\"{written.ETag}\"");
    try
    {
        client.SetConfigurationSetting(new ConfigurationSetting(Gen.Key("weak"), "v2", null, weak), onlyIfUnchanged: true);
        throw new ScenarioFailure("The update with a weak ETag succeeded.");
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == 412, $"The update with a weak ETag fails with 412, not {error.Status}.");
    }
    var after = client.GetConfigurationSetting(Gen.Key("weak")).Value;
    Check(after.Value == "v1" && after.ETag == written.ETag, "The refused update changes nothing.");
    var unchanged = client.GetConfigurationSetting(new ConfigurationSetting(Gen.Key("weak"), "v1", null, weak), onlyIfChanged: true);
    Check(unchanged.GetRawResponse().Status == 304 && !unchanged.HasValue, "A read with the weak ETag of the current value answers 304.");
}

static async Task test_quoted_wildcard()
{
    var client = await Client();
    // The client sends an ETag that already has quotes as it is.
    ConfigurationSetting Any(string value) => new(Gen.Key("wildcard"), value, null, new ETag("\"*\""));
    Refused(412, "The update of a missing setting", () => client.SetConfigurationSetting(Any("v0"), onlyIfUnchanged: true));
    client.SetConfigurationSetting(Gen.Key("wildcard"), "v1");
    var updated = client.SetConfigurationSetting(Any("v2"), onlyIfUnchanged: true);
    Check(updated.GetRawResponse().Status == 200 && updated.Value.Value == "v2", "The update of an existing setting goes through.");
    var unchanged = client.GetConfigurationSetting(Any("v2"), onlyIfChanged: true);
    Check(unchanged.GetRawResponse().Status == 304 && !unchanged.HasValue, "The conditional read of an existing setting answers 304.");
    Check(client.SetReadOnly(Any("v2"), true, onlyIfUnchanged: true).Value.IsReadOnly == true, "The lock goes through.");
    Check(client.SetReadOnly(Any("v2"), false, onlyIfUnchanged: true).Value.IsReadOnly == false, "The unlock goes through.");
    Check(client.DeleteConfigurationSetting(Any("v2"), onlyIfUnchanged: true).Status == 200, "The delete goes through.");
}

static async Task test_whole_etag()
{
    var (_, connectionString) = await CreateStore();
    var client = new ConfigurationClient(connectionString);
    var written = client.SetConfigurationSetting(Gen.Key("whole"), "v1").Value;
    void Update(string etag) =>
        client.SetConfigurationSetting(new ConfigurationSetting(Gen.Key("whole"), "v2", null, new ETag(etag)), onlyIfUnchanged: true);
    Refused(412, "The update with the ETag after a comma inside the quotes", () => Update($"\"x,{written.ETag}\""));
    Refused(400, "The update with a second pair of quotes", () => Update($"\"\"{written.ETag}\"\""));
    foreach (var bad in new[] { "\"bad tag\"", "\"bad\ttag\"" })
    {
        Refused(400, "The update with a space or a tab inside the quotes", () => Update(bad));
        Refused(400, "The read with a space or a tab inside the quotes", () =>
            client.GetConfigurationSetting(new ConfigurationSetting(Gen.Key("whole"), "v1", null, new ETag(bad)), onlyIfChanged: true));
        // The client's own writes send If-None-Match only as *, so a policy adds the header here.
        var options = new ConfigurationClientOptions();
        options.AddPolicy(new HeaderPolicy("If-None-Match", bad), HttpPipelinePosition.PerCall);
        var writer = new ConfigurationClient(connectionString, options);
        Refused(400, "The write with a space or a tab inside the quotes of If-None-Match", () =>
            writer.SetConfigurationSetting(Gen.Key("whole"), "v2"));
    }
    var after = client.GetConfigurationSetting(Gen.Key("whole")).Value;
    Check(after.Value == "v1" && after.ETag == written.ETag, "The refused requests change nothing.");
}

static async Task test_lock_before_condition()
{
    var client = await Client();
    client.SetConfigurationSetting(Gen.Key("locked"), "v1");
    client.SetReadOnly(Gen.Key("locked"), true);
    var stale = new ConfigurationSetting(Gen.Key("locked"), "v2", null, new ETag("stale"));
    Refused(409, "The update of a locked setting with a stale ETag", () => client.SetConfigurationSetting(stale, onlyIfUnchanged: true));
    Refused(409, "The delete of a locked setting with a stale ETag", () => client.DeleteConfigurationSetting(stale, onlyIfUnchanged: true));
    Check(client.GetConfigurationSetting(Gen.Key("locked")).Value.Value == "v1", "The value stays v1.");
}

static async Task test_invalid_key()
{
    var client = await Client();
    Refused(400, "The write to a key with a percent sign", () => client.SetConfigurationSetting(Gen.Key("50%"), "v1"));
    Check(!client.GetConfigurationSettings(new SettingSelector()).Any(), "The refused write stores nothing.");
}

static void Refused(int status, string request, Action send)
{
    try
    {
        send();
    }
    catch (RequestFailedException error)
    {
        Check(error.Status == status, $"{request} fails with {status}, not {error.Status}.");
        return;
    }
    throw new ScenarioFailure($"{request} succeeded.");
}

// A token shaped like a JSON Web Token that no authority signed: its signature is random bytes.
sealed class UnverifiableToken : TokenCredential
{
    public override AccessToken GetToken(TokenRequestContext requestContext, CancellationToken cancellationToken)
    {
        static string Part(string text) => Convert.ToBase64String(Encoding.UTF8.GetBytes(text)).TrimEnd('=').Replace('+', '-').Replace('/', '_');
        var payload = $"{{\"aud\":\"https://appconfig.azure.com\",\"tid\":\"{Guid.NewGuid()}\",\"exp\":{DateTimeOffset.UtcNow.AddHours(1).ToUnixTimeSeconds()}}}";
        var token = $"{Part("{\"alg\":\"RS256\",\"typ\":\"JWT\"}")}.{Part(payload)}.{Part(Guid.NewGuid().ToString())}";
        return new AccessToken(token, DateTimeOffset.UtcNow.AddHours(1));
    }

    public override ValueTask<AccessToken> GetTokenAsync(TokenRequestContext requestContext, CancellationToken cancellationToken) =>
        new(GetToken(requestContext, cancellationToken));
}

// Sets one header on each request, before the client signs it.
sealed class HeaderPolicy(string name, string value) : HttpPipelineSynchronousPolicy
{
    public override void OnSendingRequest(HttpMessage message) => message.Request.Headers.SetValue(name, value);
}

// A service principal's object ID and the credential its application signs in with.
sealed record Caller(string ObjectId, TokenCredential Credential);

sealed class ScenarioFailure(string message) : Exception(message);

// The names and values a run generates from APP_CONFIGURATION_SEED, so the run can be reproduced,
// with each one recorded under the scenario that used it.
static class Gen
{
    public static readonly string Seed = Environment.GetEnvironmentVariable("APP_CONFIGURATION_SEED") ?? "0";
    public static string Scenario = "";
    public static readonly Dictionary<string, Dictionary<string, string>> Values = new();
    static int stores;

    static byte[] Hash(string purpose) => SHA256.HashData(Encoding.UTF8.GetBytes(Seed + "/" + Scenario + "/" + purpose));

    public static string Hex(string purpose) => Convert.ToHexString(Hash(purpose))[..12].ToLowerInvariant();

    public static string Record(string name, string value)
    {
        if (!Values.TryGetValue(Scenario, out var values)) Values[Scenario] = values = new();
        values[name] = value;
        return value;
    }

    public static string Key(string name) => Record("key:" + name, Hex("key/" + name) + ":" + name);

    public static string Text(string name) => Record(name, name + "-" + Hex(name));

    public static string Store() => Record("store:" + (++stores), "s" + Hex("store/" + stores));

    public static string Id(string name)
    {
        var bytes = Hash("id/" + name)[..16];
        bytes[7] = (byte)((bytes[7] & 0x0f) | 0x40);
        bytes[8] = (byte)((bytes[8] & 0x3f) | 0x80);
        return Record(name, new Guid(bytes).ToString());
    }
}
