using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Identity;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Protocols;
using Microsoft.IdentityModel.Protocols.OpenIdConnect;
using Microsoft.IdentityModel.Tokens;
using Microsoft.IdentityModel.Validators;

static partial class Acceptance
{
  public static async Task test_version_one_metadata_and_issuer_validation()
  {
    var current = await Configuration();
    foreach (var selector in new[] { Tenant, Domain })
    {
      var legacy = await Configuration(selector, "1.0");
      Check(legacy.Issuer == $"https://sts.windows.net/{Tenant}/");
      Check(legacy.AuthorizationEndpoint == $"{Authority}/oauth2/authorize");
      Check(legacy.TokenEndpoint == $"{Authority}/oauth2/token");
      Check(legacy.JwksUri == $"{Authority}/discovery/keys");
      Check(legacy.SigningKeys.Count > 0);
      Check(legacy.SigningKeys.All(key => current.SigningKeys.Any(other => other.KeyId == key.KeyId)));
    }
    string graph = Guid.NewGuid().ToString();
    Document["servicePrincipals"]!.AsArray().Add(new JsonObject
    {
      ["id"] = graph,
      ["appId"] = graph,
      ["servicePrincipalNames"] = new JsonArray("https://graph.microsoft.com")
    });
    await Import();
    // Microsoft.IdentityModel.Validators selects the v1.0 or v2.0 metadata from the token's
    // issuer, as Microsoft.Identity.Web does for multi-version APIs.
    var validator = AadIssuerValidator.GetAadIssuerValidator($"{Authority}/v2.0", Http);
    var credential = new ClientSecretCredential(Tenant, Client, Secret, new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
    foreach (var (scope, audience, version) in new[]
    {
      ("https://graph.microsoft.com/.default", "https://graph.microsoft.com", "1.0"),
      (DefaultScope, Resource, "2.0")
    })
    {
      var access = await credential.GetTokenAsync(new TokenRequestContext(new[] { scope }));
      var result = await new JsonWebTokenHandler().ValidateTokenAsync(access.Token, new TokenValidationParameters
      {
        RequireSignedTokens = true,
        ValidateIssuerSigningKey = true,
        IssuerSigningKeys = current.SigningKeys,
        ValidateIssuer = true,
        IssuerValidator = validator.Validate,
        ValidAudience = audience,
        ValidateAudience = true,
        ValidateLifetime = true,
        RequireExpirationTime = true,
        ClockSkew = TimeSpan.Zero
      });
      Check(result.IsValid);
      var jwt = (JsonWebToken)result.SecurityToken;
      Check(jwt.GetClaim("ver").Value == version);
      Check(jwt.GetClaim("tid").Value == Tenant);
    }
  }

  public static async Task test_tenant_independent_metadata_validates_tenant_tokens()
  {
    // Microsoft.Identity.Web validates an organizations or common authority's tokens with the
    // tenant-independent metadata, AadIssuerValidator and EnableAadSigningKeyIssuerValidation.
    var tokens = new List<(string Tenant, string Token)>();
    for (int tenant = 0; tenant < 2; tenant++)
    {
      if (tenant > 0) await Seed();
      var credential = new ClientSecretCredential(Tenant, Client, Secret, new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
      tokens.Add((Tenant, (await credential.GetTokenAsync(new TokenRequestContext(new[] { DefaultScope }))).Token));
    }
    foreach (var alias in new[] { "organizations", "common" })
    {
      var manager = new ConfigurationManager<OpenIdConnectConfiguration>(
          $"{Origin}/{alias}/v2.0/.well-known/openid-configuration",
          new OpenIdConnectConfigurationRetriever(),
          new HttpDocumentRetriever(Http) { RequireHttps = true });
      var configuration = await manager.GetConfigurationAsync(CancellationToken.None);
      Check(configuration.Issuer == $"{Origin}/{{tenantid}}/v2.0");
      Check(configuration.AuthorizationEndpoint == $"{Origin}/{alias}/oauth2/v2.0/authorize");
      Check(configuration.TokenEndpoint == $"{Origin}/{alias}/oauth2/v2.0/token");
      var validator = AadIssuerValidator.GetAadIssuerValidator($"{Origin}/{alias}/v2.0", Http);
      var kids = new HashSet<string>();
      foreach (var (tenant, token) in tokens)
      {
        var parameters = new TokenValidationParameters
        {
          ConfigurationManager = manager,
          RequireSignedTokens = true,
          ValidateIssuerSigningKey = true,
          ValidateIssuer = true,
          IssuerValidator = validator.Validate,
          ValidAudience = Resource,
          ValidateAudience = true,
          ValidateLifetime = true,
          RequireExpirationTime = true,
          ClockSkew = TimeSpan.Zero
        };
        parameters.EnableAadSigningKeyIssuerValidation();
        var result = await new JsonWebTokenHandler().ValidateTokenAsync(token, parameters);
        Check(result.IsValid);
        var jwt = (JsonWebToken)result.SecurityToken;
        Check(jwt.GetClaim("tid").Value == tenant);
        Check(jwt.Issuer == $"{Origin}/{tenant}/v2.0");
        var key = configuration.JsonWebKeySet.Keys.Single(k => k.Kid == jwt.Kid);
        Check(key.AdditionalData.TryGetValue("issuer", out var issuer) && (string)issuer == jwt.Issuer);
        kids.Add(jwt.Kid);
      }
      Check(kids.Count == 2);
    }
  }
}
