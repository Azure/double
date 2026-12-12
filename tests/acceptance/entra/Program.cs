using System.Diagnostics;
using System.Net;
using System.Net.Http.Json;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Identity;
using Microsoft.Identity.Client;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Protocols;
using Microsoft.IdentityModel.Protocols.OpenIdConnect;
using Microsoft.IdentityModel.Tokens;
using Microsoft.Playwright;

return await Acceptance.Run(args);

static partial class Acceptance
{
  internal static readonly HttpClient Http = new(new HttpClientHandler { AllowAutoRedirect = false });
  internal static string Origin = Environment.GetEnvironmentVariable("AUTHORITY_ORIGIN") ?? "https://login.microsoftonline.com";
  internal static string Portal = Environment.GetEnvironmentVariable("PORTAL_ORIGIN") ?? "http://localhost:18080";
  internal static string Tenant = Guid.NewGuid().ToString();
  internal static string Client = Guid.NewGuid().ToString();
  internal static string ClientSp = Guid.NewGuid().ToString();
  internal static string User = Guid.NewGuid().ToString();
  internal static string Resource = Guid.NewGuid().ToString();
  internal static string ResourceSp = Guid.NewGuid().ToString();
  internal static string Role = Guid.NewGuid().ToString();
  internal static string Secret = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
  internal static string Password = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
  internal static string Domain = $"tenant-{Guid.NewGuid():N}.example";
  internal const string DisplayName = "Synthetic Member";
  internal static string Authority => $"{Origin}/{Tenant}";
  internal static string Scope => $"api://{Resource}/access_as_user";
  internal static string DefaultScope => $"api://{Resource}/.default";
  internal static string Callback = "http://localhost:18581/callback";
  internal static JsonObject Document = null!;
  internal static string Phase = "";
  internal static IBrowser Browser = null!;

  internal static async Task<int> Run(string[] args)
  {
    var completed = new Dictionary<string, bool>();
    WriteResults([], completed);
    System.Reflection.MethodInfo[] tests;
    string[] cases;
    try { (tests, cases) = SelectTests(args); }
    catch (ArgumentException exception)
    {
      Console.Error.WriteLine("error: " + exception.Message);
      return 2;
    }
    WriteResults(cases, completed);
    using var playwright = await Playwright.CreateAsync();
    await using var browser = await playwright.Chromium.LaunchAsync(new()
    {
      Headless = true,
      ExecutablePath = Environment.GetEnvironmentVariable("CHROMIUM_EXECUTABLE")
    });
    Browser = browser;
    int failures = 0;
    foreach (var test in tests)
    {
      try
      {
        await Seed();
        Phase = test.Name;
        await (Task)test.Invoke(null, null)!;
        completed[test.Name] = true;
        Console.WriteLine(JsonSerializer.Serialize(new { test = test.Name, result = "passed" }));
      }
      catch (Exception exception)
      {
        failures++;
        completed[test.Name] = false;
        // Do not write exception messages: SDK diagnostics can contain bearer tokens.
        var failure = exception.GetBaseException();
        Console.WriteLine(JsonSerializer.Serialize(new
        {
          test = test.Name,
          result = "failed",
          error = failure.GetType().Name,
          assertion = failure is AcceptanceFailure ? failure.Message : null,
          phase = Phase
        }));
      }
      WriteResults(cases, completed);
    }
    bool complete = string.IsNullOrEmpty(Environment.GetEnvironmentVariable("ACCEPTANCE_RESULTS"))
        || cases.All(id => ScenarioTests[id].All(test => completed.GetValueOrDefault(MethodName(test))));
    return failures == 0 && complete ? 0 : 1;
  }

  private sealed class AcceptanceFailure(string expression) : Exception(expression);

  internal static void Check(bool condition, [System.Runtime.CompilerServices.CallerArgumentExpression(nameof(condition))] string expression = "")
  {
    if (!condition) throw new AcceptanceFailure(expression);
  }

  internal static async Task Seed()
  {
    Tenant = Guid.NewGuid().ToString();
    Domain = $"tenant-{Guid.NewGuid():N}.example";
    Document = new JsonObject
    {
      ["organization"] = new JsonObject { ["id"] = Tenant, ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = Domain }) },
      ["users"] = new JsonArray(new JsonObject
      {
        ["id"] = User,
        ["displayName"] = DisplayName,
        ["userPrincipalName"] = $"member@{Domain}",
        ["accountEnabled"] = true,
        ["userType"] = "Member",
        ["passwordProfile"] = new JsonObject { ["password"] = Password }
      }),
      ["applications"] = new JsonArray(new JsonObject
      {
        ["id"] = Client,
        ["appId"] = Client,
        ["web"] = new JsonObject { ["redirectUris"] = new JsonArray(Callback) },
        ["passwordCredentials"] = new JsonArray(new JsonObject
        {
          ["keyId"] = Guid.NewGuid().ToString(),
          ["secretText"] = Secret,
          ["startDateTime"] = "2020-01-01T00:00:00Z",
          ["endDateTime"] = "2099-01-01T00:00:00Z"
        })
      }, new JsonObject { ["id"] = Resource, ["appId"] = Resource, ["api"] = new JsonObject { ["requestedAccessTokenVersion"] = 2 } }),
      ["servicePrincipals"] = new JsonArray(new JsonObject { ["id"] = ClientSp, ["appId"] = Client },
            new JsonObject
            {
              ["id"] = ResourceSp,
              ["appId"] = Resource,
              ["servicePrincipalNames"] = new JsonArray($"api://{Resource}"),
              ["appRoles"] = new JsonArray(new JsonObject { ["id"] = Role, ["value"] = "Data.Read", ["isEnabled"] = true, ["allowedMemberTypes"] = new JsonArray("Application") })
            }),
      ["appRoleAssignments"] = new JsonArray(new JsonObject { ["id"] = "read-assignment", ["principalId"] = ClientSp, ["resourceId"] = ResourceSp, ["appRoleId"] = Role }),
      ["oauth2PermissionGrants"] = new JsonArray(new JsonObject { ["id"] = "delegated-consent", ["clientId"] = ClientSp, ["resourceId"] = ResourceSp, ["consentType"] = "AllPrincipals", ["scope"] = "access_as_user" })
    };
    await Import();
  }

  internal static async Task Import()
  {
    using var existing = await Http.GetAsync($"{Portal}/api/management/tenants/{Tenant}");
    Check(existing.IsSuccessStatusCode || existing.StatusCode == HttpStatusCode.NotFound);
    using var request = new HttpRequestMessage(HttpMethod.Post, $"{Portal}/api/management/tenants")
    {
      Content = JsonContent.Create(new { document = Document })
    };
    if (existing.IsSuccessStatusCode) request.Headers.IfMatch.Add(existing.Headers.ETag!);
    using var response = await Http.SendAsync(request);
    Check(response.IsSuccessStatusCode);
  }

  internal static Task<OpenIdConnectConfiguration> Configuration(string? tenant = null, string version = "2.0") =>
      OpenIdConnectConfigurationRetriever.GetAsync(version == "1.0"
              ? $"{Origin}/{tenant ?? Tenant}/.well-known/openid-configuration"
              : $"{Origin}/{tenant ?? Tenant}/v2.0/.well-known/openid-configuration",
          new HttpDocumentRetriever(Http) { RequireHttps = true }, CancellationToken.None);

  internal static async Task<JsonWebToken> Validate(string token, string audience, string? nonce = null, string version = "2.0")
  {
    var configuration = await Configuration(version: version);
    var parameters = Parameters(configuration, audience, version == "1.0" ? $"https://sts.windows.net/{Tenant}/" : null);
    var result = await new JsonWebTokenHandler().ValidateTokenAsync(token, parameters);
    Check(result.IsValid);
    var jwt = (JsonWebToken)result.SecurityToken;
    Check(jwt.Alg == "RS256" && configuration.SigningKeys.Any(k => k.KeyId == jwt.Kid));
    Check(jwt.GetClaim("tid").Value == Tenant);
    Check(jwt.GetClaim("ver").Value == version);
    if (nonce != null) Check(jwt.GetClaim("nonce").Value == nonce);
    return jwt;
  }

  internal static TokenValidationParameters Parameters(OpenIdConnectConfiguration configuration, string audience, string? issuer = null) => new()
  {
    ValidateIssuerSigningKey = true,
    RequireSignedTokens = true,
    IssuerSigningKeys = configuration.SigningKeys,
    ValidIssuer = issuer ?? $"{Authority}/v2.0",
    ValidAudience = audience,
    ValidateIssuer = true,
    ValidateAudience = true,
    ValidateLifetime = true,
    RequireExpirationTime = true,
    ClockSkew = TimeSpan.Zero
  };

  internal static IConfidentialClientApplication Confidential(string? secret = null) =>
      ConfidentialClientApplicationBuilder.Create(Client).WithAuthority(Authority)
          .WithClientSecret(secret ?? Secret).WithRedirectUri(Callback).Build();

  public static async Task test_tenant_discovery_and_signing_keys()
  {
    foreach (var selector in new[] { Tenant, Domain, Domain.ToUpperInvariant() })
    {
      var configuration = await Configuration(selector);
      Check(configuration.Issuer == $"{Authority}/v2.0");
      Check(configuration.SigningKeys.Count > 0);
      foreach (var endpoint in new[] { configuration.AuthorizationEndpoint, configuration.TokenEndpoint, configuration.EndSessionEndpoint, configuration.JwksUri })
        Check(endpoint.StartsWith(Origin + "/", StringComparison.Ordinal));
      Check(configuration.ResponseTypesSupported.Contains("code"));
      Check(configuration.ResponseModesSupported.Contains("form_post"));
      Check(!configuration.AdditionalData.ContainsKey("pushed_authorization_request_endpoint"));
      Check(configuration.CodeChallengeMethodsSupported.Contains("S256"));
    }
  }

  public static async Task test_app_only_resource_and_assignment_selection()
  {
    var credential = new ClientSecretCredential(Tenant, Client, Secret, new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
    var token = await credential.GetTokenAsync(new TokenRequestContext(new[] { DefaultScope }));
    var claims = await Validate(token.Token, Resource);
    Check(claims.GetClaim("roles").Value.Contains("Data.Read"));
  }

  public static async Task test_incorrect_client_secret_error()
  {
    using var response = await Http.PostAsync($"{Authority}/oauth2/v2.0/token",
        new FormUrlEncodedContent(new Dictionary<string, string>
        {
          ["grant_type"] = "client_credentials",
          ["client_id"] = Client,
          ["client_secret"] = Guid.NewGuid().ToString(),
          ["scope"] = DefaultScope
        }));
    Check(response.StatusCode == HttpStatusCode.Unauthorized);
    var error = JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
    Check(error["error"]!.GetValue<string>() == "invalid_client");
    Check(error["error_codes"]!.AsArray().Any(code => code!.GetValue<int>() == 7000215));
    foreach (var field in new[] { "error_description", "timestamp", "trace_id", "correlation_id" })
      Check(!string.IsNullOrEmpty(error[field]!.GetValue<string>()));
    Check(error["access_token"] == null);
    var credential = new ClientSecretCredential(Tenant, Client, Guid.NewGuid().ToString(), new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
    try { await credential.GetTokenAsync(new TokenRequestContext(new[] { DefaultScope })); }
    catch (AuthenticationFailedException) { return; }
    throw new InvalidOperationException("Invalid credential was accepted.");
  }

  public static async Task test_instance_discovery_pinned_port_routing()
  {
    string endpoint = $"{Authority}/oauth2/v2.0/authorize";
    string discovery = Microsoft.AspNetCore.WebUtilities.QueryHelpers.AddQueryString(
        $"{Origin}/common/discovery/instance", new Dictionary<string, string?>
        {
          ["api-version"] = "1.1",
          ["authorization_endpoint"] = endpoint
        });
    var response = await Http.GetFromJsonAsync<JsonObject>(discovery);
    Check(response!["tenant_discovery_endpoint"]!.GetValue<string>() == $"{Authority}/v2.0/.well-known/openid-configuration");
    var metadata = response["metadata"]![0]!;
    string host = new Uri(Origin).Host;
    Check(metadata["preferred_network"]!.GetValue<string>() == host && metadata["preferred_cache"]!.GetValue<string>() == host);
    Check(metadata["aliases"]!.AsArray().Any(alias => alias!.GetValue<string>() == host));
    var result = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    await Validate(result.AccessToken, Resource);
  }

  public static async Task test_offline_startup_and_shared_directory_import()
  {
    Check((await Configuration()).Issuer == $"{Authority}/v2.0");
    var first = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    await Validate(first.AccessToken, Resource);
    string previous = Tenant;
    string previousDomain = Domain;
    var firstDocument = Document.DeepClone();
    await Seed();
    Check(Tenant != previous);
    var second = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    await Validate(second.AccessToken, Resource);
    var parameters = Parameters(await Configuration(), Resource);
    Check(!(await new JsonWebTokenHandler().ValidateTokenAsync(first.AccessToken, parameters)).IsValid);
    var tenants = await Http.GetAsync($"{Portal}/api/management/tenants");
    Check(tenants.IsSuccessStatusCode);
    using var read = await Http.GetAsync($"{Portal}/api/management/tenants/{Tenant}");
    Check(read.IsSuccessStatusCode && read.Headers.ETag != null);
    using var delete = new HttpRequestMessage(HttpMethod.Delete, $"{Portal}/api/management/tenants/{Tenant}")
    {
      Content = JsonContent.Create(new { })
    };
    delete.Headers.IfMatch.Add(read.Headers.ETag!);
    using var deleted = await Http.SendAsync(delete);
    Phase = $"tenant deletion HTTP {(int)deleted.StatusCode}";
    Check(deleted.IsSuccessStatusCode);
    Check((await Http.GetAsync($"{Portal}/api/management/tenants/{Tenant}")).StatusCode == HttpStatusCode.NotFound);
    Check(!(await Http.GetAsync($"{Authority}/v2.0/.well-known/openid-configuration")).IsSuccessStatusCode);
    Tenant = previous;
    Domain = previousDomain;
    Document = firstDocument.AsObject();
    await test_resource_roles_and_optional_claims();
    await Seed();
    await test_documented_certificate_assertion();
    await Seed();
    await test_guest_resource_tenant_sign_in();
  }

  public static async Task test_client_credentials_invalid_scope()
  {
    try { await Confidential().AcquireTokenForClient(new[] { Scope }).ExecuteAsync(); }
    catch (MsalServiceException exception)
    {
      Check(exception.StatusCode == 400 && exception.ErrorCode == "invalid_scope");
      using var body = JsonDocument.Parse(exception.ResponseBody);
      Check(body.RootElement.GetProperty("error_codes").EnumerateArray().Any(v => v.GetInt32() == 70011));
      foreach (var field in new[] { "error_description", "timestamp", "trace_id", "correlation_id" })
        Check(body.RootElement.GetProperty(field).GetString()!.Length > 0);
      return;
    }
    throw new InvalidOperationException("Invalid scope was accepted.");
  }

  internal static async Task Fault(string path, int status, int count, int? retry = null)
  {
    var rule = new JsonObject
    {
      ["host"] = "authority",
      ["path"] = path,
      ["status"] = status,
      ["count"] = count,
      ["body"] = new JsonObject { ["error"] = "temporarily_unavailable", ["error_description"] = "Synthetic transient failure." }
    };
    if (retry != null) rule["retryAfter"] = retry;
    string uri = $"{Portal}/api/management/faults/acceptance-transient";
    using var existing = await Http.GetAsync(uri);
    Check(existing.IsSuccessStatusCode || existing.StatusCode == HttpStatusCode.NotFound);
    using var request = new HttpRequestMessage(HttpMethod.Put, uri) { Content = JsonContent.Create(rule) };
    if (existing.IsSuccessStatusCode) request.Headers.IfMatch.Add(existing.Headers.ETag!);
    using var response = await Http.SendAsync(request);
    Check(response.IsSuccessStatusCode);
  }

  public static async Task test_metadata_transient_retrieval()
  {
    foreach (var status in new[] { 503, 408 })
    {
      await Fault($"/{Tenant}/v2.0/.well-known/openid-configuration", status, 1);
      Check((await Configuration()).SigningKeys.Count > 0);
    }
    await Fault($"/{Tenant}/v2.0/.well-known/openid-configuration", 503, 2);
    bool failed = false;
    try { await Configuration(); } catch (IOException) { failed = true; }
    Check(failed);
    Check((await Configuration()).SigningKeys.Count > 0);
  }

  public static async Task test_bounded_authority_faults_and_msal_retries()
  {
    foreach (var probe in new[] { (503, (int?)null, true), (503, (int?)2, false), (429, (int?)null, false) })
    {
      await Fault($"/{Tenant}/oauth2/v2.0/token", probe.Item1, 1, probe.Item2);
      bool succeeded = false;
      try
      {
        var result = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
        await Validate(result.AccessToken, Resource);
        succeeded = true;
      }
      catch (MsalServiceException) { }
      Check(succeeded == probe.Item3);
      if (probe.Item2.HasValue) await Task.Delay(TimeSpan.FromSeconds(probe.Item2.Value + 1));
      var control = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
      await Validate(control.AccessToken, Resource);
    }
  }
}
