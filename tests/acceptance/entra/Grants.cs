using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;
using Microsoft.AspNetCore.WebUtilities;
using Microsoft.Identity.Client;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Protocols.OpenIdConnect;
using Microsoft.IdentityModel.Tokens;
using Microsoft.Playwright;

static partial class Acceptance
{
  internal static string Verifier = Base64UrlEncoder.Encode(RandomNumberGenerator.GetBytes(48));
  internal static string Nonce = Guid.NewGuid().ToString();
  internal static string State = "reserved + % & / \u00e9";

  internal static async Task<string> Code(string? callback = null, string? client = null)
  {
    var query = new Dictionary<string, string?>
    {
      ["client_id"] = client ?? Client,
      ["redirect_uri"] = callback ?? Callback,
      ["response_type"] = "code",
      ["scope"] = $"{Scope} openid profile offline_access",
      ["state"] = State,
      ["nonce"] = Nonce,
      ["code_challenge"] = Base64UrlEncoder.Encode(SHA256.HashData(Encoding.ASCII.GetBytes(Verifier))),
      ["code_challenge_method"] = "S256",
      ["login_hint"] = $"member@{Domain}"
    };
    var uri = QueryHelpers.AddQueryString($"{Authority}/oauth2/v2.0/authorize", query);
    var builder = WebApplication.CreateBuilder();
    builder.Logging.ClearProviders();
    builder.WebHost.UseUrls(new Uri(callback ?? Callback).GetLeftPart(UriPartial.Authority));
    await using var application = builder.Build();
    string? redirect = null;
    application.MapGet(new Uri(callback ?? Callback).AbsolutePath, (HttpContext context) =>
    {
      redirect = $"{context.Request.Scheme}://{context.Request.Host}{context.Request.Path}{context.Request.QueryString}";
      return "Callback received.";
    });
    await application.StartAsync();
    using var playwright = await Playwright.CreateAsync();
    await using var browser = await playwright.Chromium.LaunchAsync(new()
    {
      Headless = true,
      ExecutablePath = Environment.GetEnvironmentVariable("CHROMIUM_EXECUTABLE")
    });
    var page = await browser.NewPageAsync();
    var responses = new List<string>();
    page.Response += (_, response) =>
    {
      responses.Add($"{response.Status}:{new Uri(response.Url).AbsolutePath}");
      if (response.Headers.TryGetValue("location", out var location))
        responses.Add(new Uri(location).GetLeftPart(UriPartial.Path));
    };
    page.RequestFailed += (_, request) => responses.Add(request.Failure ?? "request failed");
    Phase = "authorization page";
    var navigation = await page.GotoAsync(uri);
    Check(navigation!.Ok);
    Check(redirect == null);
    Check(await page.Locator("#username").CountAsync() == 1);
    Phase = "sign-in controls";
    await page.Locator("#username").FillAsync($"member@{Domain}");
    await page.Locator("#password").FillAsync(Password);
    Phase = "sign-in submission";
    await page.Locator("#submit").ClickAsync();
    Phase = "authorization callback " + new Uri(page.Url).GetLeftPart(UriPartial.Path)
        + " " + string.Join(" ", responses);
    var text = await page.TextContentAsync("body");
    if (text?.TrimStart().StartsWith('{') == true)
      Phase += " " + JsonNode.Parse(text)!["error"]?.GetValue<string>();
    Check(redirect != null);
    await page.WaitForURLAsync((callback ?? Callback) + "**");
    Check(redirect != null);
    var response = QueryHelpers.ParseQuery(new Uri(redirect!).Query);
    Check(response["state"] == State);
    return response["code"].ToString();
  }

  internal static Task<AuthenticationResult> Redeem(string code, string? secret = null, string? verifier = null) =>
      Confidential(secret).AcquireTokenByAuthorizationCode(new[] { Scope }, code)
          .WithPkceCodeVerifier(verifier ?? Verifier).ExecuteAsync();

  internal static async Task CheckResult(AuthenticationResult result)
  {
    var access = await Validate(result.AccessToken, Resource);
    Check(access.GetClaim("oid").Value == User && access.GetClaim("scp").Value.Contains("access_as_user"));
    if (!string.IsNullOrEmpty(result.IdToken))
    {
      var identity = await Validate(result.IdToken, Client, Nonce);
      Check(identity.GetClaim("oid").Value == User);
    }
  }

  /// <summary>
  /// The profile scope adds name and preferred_username to the ID token. MSAL.NET takes the
  /// account's username from preferred_username.
  /// </summary>
  public static async Task test_account_username_from_profile_claims()
  {
    var result = await Redeem(await Code());
    await CheckResult(result);
    Check(result.Account.Username == $"member@{Domain}");
    var identity = await Validate(result.IdToken, Client, Nonce);
    Check(identity.TryGetClaim("name", out var name) && name.Value == DisplayName);
  }

  public static async Task test_guest_resource_tenant_sign_in()
  {
    Document["users"]![0]!["userType"] = "Guest";
    Document["users"]![0]!["@azureDouble.homeTenantId"] = Guid.NewGuid().ToString();
    await Import();
    var result = await Redeem(await Code());
    await CheckResult(result);
    var identity = await Validate(result.IdToken, Client, Nonce);
    Check(identity.GetClaim("idp").Value != identity.Issuer);
    Check(result.Account != null);
  }

  public static async Task test_authorization_code_binding_and_single_use()
  {
    string other = Guid.NewGuid().ToString();
    var application = (JsonObject)Document["applications"]![0]!.DeepClone();
    application["id"] = other; application["appId"] = other;
    Document["applications"]!.AsArray().Add(application);
    await Import();
    foreach (var probe in new[] { "verifier", "redirect", "client", "arbitrary" })
    {
      var code = await Code();
      var response = await Token(("grant_type", "authorization_code"),
          ("client_id", probe == "client" ? other : Client), ("client_secret", Secret),
          ("redirect_uri", probe == "redirect" ? Callback + "/wrong" : Callback),
          ("code", probe == "arbitrary" ? Guid.NewGuid().ToString() : code),
          ("code_verifier", probe == "verifier" ? Guid.NewGuid().ToString() : Verifier));
      Check(response["access_token"] == null && response["error"] != null);
    }
    string valid = await Code();
    await CheckResult(await Redeem(valid));
    bool rejected = false;
    try { await Redeem(valid); } catch (MsalServiceException) { rejected = true; }
    Check(rejected);
    var uri = QueryHelpers.AddQueryString($"{Authority}/oauth2/v2.0/authorize", new Dictionary<string, string?>
    {
      ["client_id"] = Client,
      ["redirect_uri"] = Callback + "/unregistered",
      ["response_type"] = "code"
    });
    using var unregistered = await Http.GetAsync(uri);
    Check(!unregistered.IsSuccessStatusCode && unregistered.Headers.Location == null);
    var expiring = await Code();
    await Task.Delay(TimeSpan.FromSeconds(601));
    rejected = false;
    try { await Redeem(expiring); } catch (MsalServiceException) { rejected = true; }
    Check(rejected);
  }

  public static async Task test_refresh_and_client_cache()
  {
    var application = Confidential();
    int writes = 0;
    byte[]? cache = null;
    application.UserTokenCache.SetAfterAccess(notification =>
    {
      if (notification.HasStateChanged) { writes++; cache = notification.TokenCache.SerializeMsalV3(); }
    });
    var initial = await application.AcquireTokenByAuthorizationCode(new[] { Scope }, await Code()).WithPkceCodeVerifier(Verifier).ExecuteAsync();
    await CheckResult(initial);
    Check(writes > 0 && cache is { Length: > 0 });
    await Fault($"/{Tenant}/oauth2/v2.0/token", 503, 1, 2);
    var cached = await application.AcquireTokenSilent(new[] { Scope }, initial.Account).ExecuteAsync();
    Check(cached.AccessToken == initial.AccessToken);
    bool faultRemains = false;
    try { await application.AcquireTokenSilent(new[] { Scope }, initial.Account).WithForceRefresh(true).ExecuteAsync(); }
    catch (MsalServiceException) { faultRemains = true; }
    Check(faultRemains);
    await Task.Delay(TimeSpan.FromSeconds(3));
    var refreshed = await application.AcquireTokenSilent(new[] { Scope }, initial.Account).WithForceRefresh(true).ExecuteAsync();
    await Validate(refreshed.AccessToken, Resource);
    var restored = Confidential();
    restored.UserTokenCache.SetBeforeAccess(notification => notification.TokenCache.DeserializeMsalV3(cache));
    var account = await restored.GetAccountAsync(initial.Account.HomeAccountId.Identifier);
    Check(account != null);
    await Validate((await restored.AcquireTokenSilent(new[] { Scope }, account).ExecuteAsync()).AccessToken, Resource);
  }

  public static async Task test_refresh_token_binding()
  {
    var code = await Code();
    var initial = await Token(("grant_type", "authorization_code"), ("client_id", Client), ("client_secret", Secret),
        ("redirect_uri", Callback), ("code", code), ("code_verifier", Verifier));
    await Validate(initial["access_token"]!.GetValue<string>(), Resource);
    await Validate(initial["id_token"]!.GetValue<string>(), Client, Nonce);
    string refresh = initial["refresh_token"]!.GetValue<string>();
    string other = Guid.NewGuid().ToString();
    var app = (JsonObject)Document["applications"]![0]!.DeepClone();
    app["id"] = other; app["appId"] = other;
    Document["applications"]!.AsArray().Add(app);
    await Import();
    foreach (var probe in new[] { (Client, Guid.NewGuid().ToString()), (other, refresh) })
    {
      var response = await Token(("grant_type", "refresh_token"), ("client_id", probe.Item1), ("client_secret", Secret), ("refresh_token", probe.Item2));
      Check(response["error"] != null && response["access_token"] == null);
    }
    for (int i = 0; i < 2; i++)
    {
      var response = await Token(("grant_type", "refresh_token"), ("client_id", Client), ("client_secret", Secret), ("refresh_token", refresh));
      await Validate(response["access_token"]!.GetValue<string>(), Resource);
    }
  }

  public static async Task test_token_validation_rejects_invalid_input()
  {
    var result = await Redeem(await Code());
    await CheckResult(result);
    var configuration = await Configuration();
    var handler = new JsonWebTokenHandler();
    var legacy = new System.IdentityModel.Tokens.Jwt.JwtSecurityTokenHandler();
    legacy.ValidateToken(result.AccessToken, Parameters(configuration, Resource), out _);
    for (int probe = 0; probe < 5; probe++)
    {
      var parameters = Parameters(configuration, Resource);
      string token = result.AccessToken;
      if (probe == 0)
      {
        var parts = token.Split('.');
        var signature = Base64UrlEncoder.DecodeBytes(parts[2]);
        signature[0] ^= 1;
        token = $"{parts[0]}.{parts[1]}.{Base64UrlEncoder.Encode(signature)}";
      }
      if (probe == 1) parameters.ValidIssuer = Origin + "/wrong";
      if (probe == 2) parameters.ValidAudience = Guid.NewGuid().ToString();
      if (probe is 3 or 4)
      {
        var jwt = new JsonWebToken(token);
        var time = probe == 3 ? jwt.ValidTo.AddSeconds(1) : jwt.ValidFrom.AddSeconds(-1);
        parameters.LifetimeValidator = (notBefore, expires, _, _) =>
            notBefore.HasValue && expires.HasValue && notBefore.Value <= time && expires.Value > time;
      }
      Check(!(await handler.ValidateTokenAsync(token, parameters)).IsValid);
      bool failed = false;
      try { legacy.ValidateToken(token, parameters, out _); } catch (SecurityTokenException) { failed = true; }
      Check(failed);
    }
    var validator = new OpenIdConnectProtocolValidator { RequireNonce = true };
    bool nonceFailed = false;
    try
    {
      validator.ValidateTokenResponse(new OpenIdConnectProtocolValidationContext
      {
        Nonce = Guid.NewGuid().ToString(),
        ProtocolMessage = new OpenIdConnectMessage { IdToken = result.IdToken, AccessToken = result.AccessToken },
        ValidatedIdToken = new System.IdentityModel.Tokens.Jwt.JwtSecurityToken(result.IdToken)
      });
    }
    catch (OpenIdConnectProtocolException) { nonceFailed = true; }
    Check(nonceFailed);
  }

}
