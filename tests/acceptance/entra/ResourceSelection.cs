using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Identity;
using Microsoft.Identity.Client;
using Microsoft.IdentityModel.Tokens;

static partial class Acceptance
{
  public static async Task test_resource_roles_and_optional_claims()
  {
    string group = Guid.NewGuid().ToString();
    string parent = Guid.NewGuid().ToString();
    Document["groups"] = new JsonArray(
        new JsonObject { ["id"] = group, ["securityEnabled"] = true, ["members@odata.bind"] = new JsonArray($"https://graph.microsoft.com/v1.0/directoryObjects/{ClientSp}") },
        new JsonObject { ["id"] = parent, ["securityEnabled"] = true, ["members@odata.bind"] = new JsonArray($"https://graph.microsoft.com/v1.0/directoryObjects/{group}") });
    // Resources without an application object requesting version 2.0 tokens get version 1.0
    // tokens whose audience is the requested identifier, as Microsoft's first-party APIs do.
    var resources = new List<(string name, string app, string sp, string role, string value, string audience, string version)>
        {
            ("https://graph.microsoft.com", Guid.NewGuid().ToString(), Guid.NewGuid().ToString(), Guid.NewGuid().ToString(), "Directory.Read.All", "https://graph.microsoft.com", "1.0"),
            ("https://monitor.azure.com", Guid.NewGuid().ToString(), Guid.NewGuid().ToString(), Guid.NewGuid().ToString(), "Telemetry.Read", "https://monitor.azure.com", "1.0"),
            ($"api://{Resource}", Resource, ResourceSp, Role, "Data.Read", Resource, "2.0")
        };
    foreach (var resource in resources.Take(2))
    {
      Document["servicePrincipals"]!.AsArray().Add(new JsonObject
      {
        ["id"] = resource.sp,
        ["appId"] = resource.app,
        ["servicePrincipalNames"] = new JsonArray(resource.name),
        ["appRoles"] = new JsonArray(new JsonObject { ["id"] = resource.role, ["value"] = resource.value, ["isEnabled"] = true, ["allowedMemberTypes"] = new JsonArray("Application") })
      });
      Document["appRoleAssignments"]!.AsArray().Add(new JsonObject
      {
        ["id"] = Guid.NewGuid().ToString(),
        ["principalId"] = parent,
        ["resourceId"] = resource.sp,
        ["appRoleId"] = resource.role
      });
    }
    await Import();
    foreach (var resource in resources)
    {
      var credential = new ClientSecretCredential(Tenant, Client, Secret, new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
      var access = await credential.GetTokenAsync(new TokenRequestContext(new[] { resource.name + "/.default" }));
      var jwt = await Validate(access.Token, resource.audience, version: resource.version);
      Check(jwt.GetClaim("roles").Value.Contains(resource.value));
      Check(!jwt.TryGetClaim("idtyp", out _));
      if (resource.version == "1.0")
        Check(jwt.GetClaim("appid").Value == Client && !jwt.TryGetClaim("azp", out _));
      else
        Check(jwt.GetClaim("azp").Value == Client && !jwt.TryGetClaim("appid", out _));
    }
    Document["applications"]![1]!["optionalClaims"] = new JsonObject
    {
      ["accessToken"] = new JsonArray(new JsonObject { ["name"] = "idtyp", ["essential"] = false })
    };
    Document["servicePrincipals"]![1]!["appRoles"]![0]!["value"] = "Data.Write";
    await Import();
    var result = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    var changed = await Validate(result.AccessToken, Resource);
    Check(changed.GetClaim("roles").Value.Contains("Data.Write") && !changed.GetClaim("roles").Value.Contains("Data.Read"));
    Check(changed.GetClaim("idtyp").Value == "app");
    Document["appRoleAssignments"] = new JsonArray();
    await Import();
    result = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    Check(!(await Validate(result.AccessToken, Resource)).TryGetClaim("roles", out _));
  }

  public static async Task test_confidential_client_authentication_on_each_grant()
  {
    foreach (var grant in new[] { "client_credentials", "authorization_code", "refresh_token" })
    {
      foreach (var credential in new[] { "", Guid.NewGuid().ToString(), Secret })
      {
        var fields = new List<(string, string)> { ("grant_type", grant), ("client_id", Client), ("scope", grant == "client_credentials" ? DefaultScope : Scope) };
        if (credential.Length > 0) fields.Add(("client_secret", credential));
        if (grant != "client_credentials")
        {
          string code = await Code();
          if (grant == "authorization_code")
          {
            fields.AddRange(new[] { ("code", code), ("redirect_uri", Callback), ("code_verifier", Verifier) });
          }
          else
          {
            var initial = await Token(("grant_type", "authorization_code"), ("client_id", Client), ("client_secret", Secret),
                ("redirect_uri", Callback), ("code", code), ("code_verifier", Verifier));
            await Validate(initial["access_token"]!.GetValue<string>(), Resource);
            await Validate(initial["id_token"]!.GetValue<string>(), Client, Nonce);
            fields.Add(("refresh_token", initial["refresh_token"]!.GetValue<string>()));
          }
        }
        var response = await Token(fields.ToArray());
        if (credential == Secret)
        {
          await Validate(response["access_token"]!.GetValue<string>(), Resource);
          if (response["id_token"] != null) await Validate(response["id_token"]!.GetValue<string>(), Client, Nonce);
        }
        else
        {
          Check(response["error"]!.GetValue<string>() == "invalid_client" && response["access_token"] == null);
        }
      }
    }
    await CheckResult(await Redeem(await Code()));
  }

  public static async Task test_public_client_custom_api()
  {
    Document["applications"]![0]!["web"] = null;
    Document["applications"]![0]!.AsObject().Remove("web");
    Document["applications"]![0]!.AsObject().Remove("passwordCredentials");
    var callback = new Uri(Callback).GetLeftPart(UriPartial.Authority) + "/";
    Document["applications"]![0]!["publicClient"] = new JsonObject { ["redirectUris"] = new JsonArray(callback) };
    await Import();
    var application = PublicClientApplicationBuilder.Create(Client).WithAuthority(Authority).WithRedirectUri(callback).Build();
    using var playwright = await Microsoft.Playwright.Playwright.CreateAsync();
    await using var browser = await playwright.Chromium.LaunchAsync(new()
    {
      Headless = true,
      ExecutablePath = Environment.GetEnvironmentVariable("CHROMIUM_EXECUTABLE")
    });
    string? nonce = null;
    Task? browserTask = null;
    var options = new SystemWebViewOptions
    {
      OpenBrowserAsync = uri =>
      {
        browserTask = SignIn(uri);
        return Task.CompletedTask;
      }
    };
    async Task SignIn(Uri uri)
    {
      Phase = "public-client authorization page";
      var query = Microsoft.AspNetCore.WebUtilities.QueryHelpers.ParseQuery(uri.Query);
      if (query.TryGetValue("nonce", out var requestedNonce)) nonce = requestedNonce.ToString();
      var page = await browser.NewPageAsync();
      await page.GotoAsync(uri.ToString());
      await page.Locator("#username").FillAsync($"member@{Domain}");
      await page.Locator("#password").FillAsync(Password);
      Phase = "public-client sign-in submission";
      await page.Locator("#submit").ClickAsync();
      Phase = "public-client code redemption";
    }
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(120));
    var result = await application.AcquireTokenInteractive(new[] { Scope }).WithSystemWebViewOptions(options).ExecuteAsync(deadline.Token);
    Check(browserTask != null);
    await browserTask!;
    var access = await Validate(result.AccessToken, Resource);
    Check(access.GetClaim("oid").Value == User && access.GetClaim("scp").Value.Contains("access_as_user"));
    await Validate(result.IdToken, Client, nonce);
    using var certificate = System.Security.Cryptography.X509Certificates.X509Certificate2.CreateFromPemFile(
        Environment.GetEnvironmentVariable("AUTHORITY_CERT")!,
        Environment.GetEnvironmentVariable("AUTHORITY_KEY")!);
    var builder = WebApplication.CreateBuilder();
    builder.Logging.ClearProviders();
    builder.WebHost.ConfigureKestrel(server => server.ListenLocalhost(18583, listener => listener.UseHttps(certificate)));
    builder.Services.AddAuthentication("Bearer").AddJwtBearer(options =>
    {
      options.Authority = $"{Authority}/v2.0";
      options.MetadataAddress = $"{Authority}/v2.0/.well-known/openid-configuration";
      options.Audience = Resource;
      options.RequireHttpsMetadata = true;
      options.MapInboundClaims = false;
    });
    builder.Services.AddAuthorization();
    await using var api = builder.Build();
    api.UseAuthentication();
    api.UseAuthorization();
    api.MapGet("/data", (HttpContext context) => context.User.FindFirst("oid")!.Value).RequireAuthorization();
    await api.StartAsync();
    using var request = new HttpRequestMessage(HttpMethod.Get, "https://localhost:18583/data");
    request.Headers.Authorization = new System.Net.Http.Headers.AuthenticationHeaderValue("Bearer", result.AccessToken);
    using var response = await Http.SendAsync(request);
    Check(response.IsSuccessStatusCode && await response.Content.ReadAsStringAsync() == User);
  }
}
