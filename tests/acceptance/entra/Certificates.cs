using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json.Nodes;
using Microsoft.IdentityModel.JsonWebTokens;
using Microsoft.IdentityModel.Tokens;

static partial class Acceptance
{
  internal static async Task<JsonObject> Token(params (string, string)[] fields)
  {
    using var response = await Http.PostAsync($"{Authority}/oauth2/v2.0/token",
        new FormUrlEncodedContent(fields.Select(f => new KeyValuePair<string, string>(f.Item1, f.Item2))));
    return (JsonObject)JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
  }

  internal static async Task<(RSA, X509Certificate2)> Certificate()
  {
    var rsa = RSA.Create(2048);
    var request = new CertificateRequest("CN=synthetic-client", rsa, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    var certificate = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddDays(-1), DateTimeOffset.UtcNow.AddDays(1));
    Document["applications"]![0]!["keyCredentials"] = new JsonArray(new JsonObject
    {
      ["keyId"] = Guid.NewGuid().ToString(),
      ["type"] = "AsymmetricX509Cert",
      ["usage"] = "Verify",
      ["key"] = Convert.ToBase64String(certificate.RawData)
    });
    await Import();
    return (rsa, certificate);
  }

  internal static string Assertion(RSA rsa, X509Certificate2 certificate, string? client = null, string? audience = null, int offset = 0)
  {
    long now = DateTimeOffset.UtcNow.ToUnixTimeSeconds() + offset;
    var descriptor = new SecurityTokenDescriptor
    {
      Issuer = client ?? Client,
      Audience = audience ?? $"{Authority}/oauth2/v2.0/token",
      Claims = new Dictionary<string, object> { ["sub"] = client ?? Client, ["jti"] = Guid.NewGuid().ToString() },
      NotBefore = DateTimeOffset.FromUnixTimeSeconds(now - 5).UtcDateTime,
      IssuedAt = DateTimeOffset.FromUnixTimeSeconds(now).UtcDateTime,
      Expires = DateTimeOffset.FromUnixTimeSeconds(now + 300).UtcDateTime,
      SigningCredentials = new SigningCredentials(new RsaSecurityKey(rsa), SecurityAlgorithms.RsaSsaPssSha256),
      AdditionalHeaderClaims = new Dictionary<string, object>
      {
        ["x5t#S256"] = Base64UrlEncoder.Encode(SHA256.HashData(certificate.RawData))
      }
    };
    return new JsonWebTokenHandler().CreateToken(descriptor);
  }

  internal static Task<JsonObject> AssertionToken(string assertion) => Token(
      ("grant_type", "client_credentials"), ("client_id", Client), ("scope", DefaultScope),
      ("client_assertion_type", "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"),
      ("client_assertion", assertion));

  public static async Task test_documented_certificate_assertion()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate)
    {
      var response = await AssertionToken(Assertion(rsa, certificate));
      Check(response["token_type"]!.GetValue<string>() == "Bearer" && response["refresh_token"] == null);
      var token = await Validate(response["access_token"]!.GetValue<string>(), Resource);
      Check(token.GetClaim("roles").Value.Contains("Data.Read"));
    }
  }

  public static async Task test_certificate_credential_rejection()
  {
    var (rsa, certificate) = await Certificate();
    using (rsa) using (certificate) using (var other = RSA.Create(2048))
    {
      string valid = Assertion(rsa, certificate);
      var parts = valid.Split('.');
      byte[] signature = Base64UrlEncoder.DecodeBytes(parts[2]);
      signature[0] ^= 1;
      string corrupted = $"{parts[0]}.{parts[1]}.{Base64UrlEncoder.Encode(signature)}";
      foreach (var assertion in new[] {
                Assertion(other, certificate), corrupted, Assertion(rsa, certificate, Guid.NewGuid().ToString()),
                Assertion(rsa, certificate, audience: $"{Origin}/wrong"), Assertion(rsa, certificate, offset: -600),
                Assertion(rsa, certificate, offset: 600) })
      {
        var response = await AssertionToken(assertion);
        Check(response["access_token"] == null && response["refresh_token"] == null && response["id_token"] == null);
        foreach (var field in new[] { "error", "error_description", "error_codes", "timestamp", "trace_id", "correlation_id" })
          Check(response[field] != null);
      }
      await Validate((await AssertionToken(valid))["access_token"]!.GetValue<string>(), Resource);
    }
  }
}
