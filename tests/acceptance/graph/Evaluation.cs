using System.Net;
using System.Net.Http.Headers;
using System.Net.Http.Json;
using System.Net.Security;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using static Fixture;

static class Values
{
  public static readonly string Seed = Environment.GetEnvironmentVariable("GRAPH_SEED")
      ?? Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(8));
  public static string Scenario = "preparation";
  public static string Test = "";
  public static bool External => Environment.GetEnvironmentVariable("GRAPH_EXTERNAL") == "1";
  static readonly Dictionary<(string Scenario, string Field), string> generated = [];
  /// The suite's case that a test method checks.
  public static string ScenarioOf(string method) => method switch
  {
    "test_v1_application_user_read" => "read-directory-resources",
    "test_v1_delegated_profile" => "read-own-profile-over-trusted-https",
    "test_v1_wrong_issuer_rejected" => "reject-invalid-authentication",
    _ => method[5..].Replace('_', '-')
  };
  static int next;
  public static int Next() => ++next;
  public static string Order(string value) => Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Seed + ":" + value)));
  public static string Record(string field, string value)
  {
    generated[(Scenario, Test + ":" + field)] = value;
    return value;
  }
  public static string Name(string field) => Record(field, field + "-" + Order(Scenario + ":" + Test + ":" + field)[..12].ToLowerInvariant());
  public static string Guid(string field) => Record(field, new Guid(SHA256.HashData(Encoding.UTF8.GetBytes(Seed + ":" + Scenario + ":" + Test + ":" + field))[..16]).ToString());
  public static void Save()
  {
    if (Environment.GetEnvironmentVariable("GRAPH_GENERATED") is string path)
      File.WriteAllText(path, JsonSerializer.Serialize(new
      {
        seed = Seed,
        generated = generated.Select(x => new { scenario = x.Key.Scenario, field = x.Key.Field, value = x.Value })
      }));
  }
}

static class Independent
{
  public static async Task Verify(Fixture f)
  {
    using var http = new HttpClient(new SocketsHttpHandler
    {
      UseProxy = false,
      AllowAutoRedirect = false,
      SslOptions = new SslClientAuthenticationOptions { CertificateChainPolicy = f.GraphTrustPolicy() }
    });
    http.Timeout = TimeSpan.FromSeconds(15);
    async Task<JsonNode> Read(string path, string? bearer = null, int status = 200)
    {
      using var request = new HttpRequestMessage(HttpMethod.Get, f.Origin + "v1.0/" + path);
      request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", bearer ?? f.Token());
      using var response = await http.SendAsync(request);
      Check((int)response.StatusCode == status, $"Independent read {path}: expected {status}, got {(int)response.StatusCode}");
      return JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
    }
    foreach (var collection in new[] { "groups", "users" })
    {
      var actual = (await Read(collection))["value"]!.AsArray();
      var expected = f.Document[collection]!.AsArray();
      SetEqual(actual.Select(x => x!["id"]!.ToString()), expected.Select(x => x!["id"]!.ToString()).ToArray());
      foreach (var resource in expected)
      {
        var id = resource!["id"]!.ToString();
        var read = await Read(collection + "/" + id);
        Check(read["id"]!.ToString() == id && read["displayName"]!.ToString() == resource["displayName"]!.ToString(), "Independent resource differs from input");
      }
    }
    var guest = await Read("me", f.Token(oid: f.Guest));
    Check(guest["id"]!.ToString() == f.Guest, "Principal isolation failed");
    var before = await f.Http.GetStringAsync(f.Portal + "api/management/tenants/" + f.Tenant);
    await Read("users/" + f.U, f.Token(badSignature: true), 401);
    Check(await f.Http.GetStringAsync(f.Portal + "api/management/tenants/" + f.Tenant) == before, "Rejected authentication changed state");
    using (var conditional = new HttpRequestMessage(HttpMethod.Post, f.Portal + "api/management/tenants")
    { Content = JsonContent.Create(new { document = f.Document }) })
    {
      conditional.Headers.Add("If-Match", "\"0\"");
      using var rejected = await f.Http.SendAsync(conditional);
      Check((int)rejected.StatusCode == 412, "Stale conditional import was not rejected");
    }
    Check(await f.Http.GetStringAsync(f.Portal + "api/management/tenants/" + f.Tenant) == before, "Rejected conditional import changed state");
    var otherTenant = Values.Guid("other-tenant");
    var otherName = Values.Name("other-name");
    var other = f.Document.DeepClone();
    other["organization"]!["id"] = otherTenant;
    other["organization"]!["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "other." + f.Domain },
        new JsonObject { ["name"] = "other.tenant." + f.Domain });
    other["users"]![0]!["displayName"] = otherName;
    foreach (var user in other["users"]!.AsArray())
      user!["userPrincipalName"] = Values.Record("other-principal-" + user["id"], user["userPrincipalName"]!.ToString().Replace("@", "@other."));
    using (var imported = await f.Http.PostAsJsonAsync(f.Portal + "api/management/tenants", new { document = other }))
      Check(imported.IsSuccessStatusCode, "Second tenant import failed: " + await imported.Content.ReadAsStringAsync());
    var otherToken = f.Token(tenant: otherTenant, issuer: f.Issuer + "/" + otherTenant + "/v2.0");
    Check((await Read("users/" + f.U, otherToken))["displayName"]!.ToString() == otherName, "Second tenant read differs");
    Check((await Read("users/" + f.U))["displayName"]!.ToString() == f.Document["users"]![0]!["displayName"]!.ToString(), "Tenant isolation failed");
    var added = Values.Guid("added-user");
    var name = Values.Name("added-name");
    f.Document["users"]!.AsArray().Add(new JsonObject
    {
      ["id"] = added,
      ["displayName"] = name,
      ["userPrincipalName"] = Values.Record("added-principal", "added@" + f.Domain),
      ["userType"] = "Member"
    });
    await f.Import();
    Check((await Read("users/" + added))["displayName"]!.ToString() == name, "Creation invisible to second client");
    name = Values.Name("updated-name");
    f.Document["users"]!.AsArray().Last()!["displayName"] = name;
    await f.Import();
    Check((await Read("users/" + added))["displayName"]!.ToString() == name, "Update invisible to second client");
    f.Document["users"]!.AsArray().RemoveAt(f.Document["users"]!.AsArray().Count - 1);
    await f.Import();
    await Read("users/" + added, status: 404);
    var remaining = (await Read("users"))["value"]!.AsArray();
    Check(remaining.All(x => x!["id"]!.ToString() != added), "Deleted resource remained in list");
  }
}
