using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Identity;
using Microsoft.IdentityModel.JsonWebTokens;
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
}
