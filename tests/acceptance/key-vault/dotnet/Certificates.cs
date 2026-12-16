using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json.Nodes;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Secrets;
using Microsoft.Identity.Client;

// Certificate client credentials at Azure Double's own authority, through the released
// ClientCertificateCredential, rather than the harness issuer the other cases use.
static partial class Tests
{
  const string CertificateTenant = "88888888-8888-4888-8888-888888888888";
  const string CertificateClient = "99999999-9999-4999-8999-999999999999";
  const string CertificatePrincipal = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

  static async Task test_dotnet_certificate_client_credentials(Product server, HttpClient http)
  {
    using var certificate = ThrowawayCertificate();
    await RegisterCertificateClient(server, http, certificate);
    var client = CertificateClientFor(server, http, certificate);
    var written = await client.SetSecretAsync("certificate-secret", "synthetic-certificate");
    Check(written.GetRawResponse().Status == 200, "The certificate client sets a secret.");
    var read = await client.GetSecretAsync("certificate-secret");
    Check(read.Value.Value == "synthetic-certificate", "The certificate client reads the secret back.");
    var authority = new Uri(server.AuthorityOrigin);
    var signIn = Responses.Where(response => response.Uri.Port == authority.Port).ToList();
    Check(signIn.Count > 0 && signIn.All(response =>
        response.Uri.AbsolutePath == $"/{CertificateTenant}/oauth2/v2.0/token" && response.Status == 200),
        "Every sign-in request is a successful token request at the local authority.");
    var vault = new Uri(server.Vault).Port;
    Check(Responses.All(response => response.Uri.Port == authority.Port || response.Uri.Port == vault),
        "The released clients call only the local authority and vault.");
    Check(Responses.Any(response => response.Uri.Port == vault && response.Authenticated && response.Status == 200),
        "The vault accepts the token the local authority issued.");
  }

  static async Task test_dotnet_unregistered_certificate(Product server, HttpClient http)
  {
    using var registered = ThrowawayCertificate();
    using var unregistered = ThrowawayCertificate();
    await RegisterCertificateClient(server, http, registered);
    var client = CertificateClientFor(server, http, unregistered);
    try
    {
      await client.GetSecretAsync("certificate-secret");
      throw new InvalidOperationException("An unregistered certificate authenticated.");
    }
    catch (AuthenticationFailedException error) when (error.InnerException is MsalServiceException refusal)
    {
      Check(refusal.ErrorCode == "invalid_client" && refusal.StatusCode == 401,
          "MSAL reports invalid_client with HTTP 401.");
      var body = JsonNode.Parse(refusal.ResponseBody)!;
      Check(body["error_codes"] is JsonArray codes && codes.Count == 1 && codes[0]!.GetValue<int>() == 700027,
          "The refusal carries code 700027.");
      Check(body["access_token"] is null, "The refusal carries no token.");
    }
    var vault = new Uri(server.Vault).Port;
    Check(!Responses.Any(response => response.Uri.Port == vault && response.Authenticated),
        "No authenticated request reaches the vault.");
  }

  /// A self-signed RSA certificate with its private key, made for one test run and never stored.
  static X509Certificate2 ThrowawayCertificate()
  {
    using var key = RSA.Create(2048);
    var request = new CertificateRequest("CN=Synthetic Certificate Client", key,
        HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    using var created = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5),
        DateTimeOffset.UtcNow.AddHours(1));
    return X509CertificateLoader.LoadPkcs12(created.Export(X509ContentType.Pfx), null,
        X509KeyStorageFlags.Exportable);
  }

  /// Imports a fictional tenant whose application registers only the public part of
  /// `certificate`, with a service principal named for the vault's listener audience. Then it
  /// points the vault at the product's own authority and grants the client set and get.
  static async Task RegisterCertificateClient(Product server, HttpClient http, X509Certificate2 certificate)
  {
    var audience = $"https://azure-double.localhost:{new Uri(server.Vault).Port}";
    var document = new JsonObject
    {
      ["organization"] = new JsonObject
      {
        ["id"] = CertificateTenant,
        ["displayName"] = "Synthetic Certificate Tenant",
        ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "certificate.example", ["isDefault"] = true })
      },
      ["applications"] = new JsonArray(new JsonObject
      {
        ["id"] = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb",
        ["appId"] = CertificateClient,
        ["displayName"] = "Synthetic Certificate Client",
        ["keyCredentials"] = new JsonArray(new JsonObject
        {
          ["keyId"] = "cccccccc-cccc-4ccc-8ccc-cccccccccccc",
          ["type"] = "AsymmetricX509Cert",
          ["usage"] = "Verify",
          ["key"] = Convert.ToBase64String(certificate.RawData)
        })
      }),
      ["servicePrincipals"] = new JsonArray(
        new JsonObject
        {
          ["id"] = CertificatePrincipal,
          ["appId"] = CertificateClient,
          ["displayName"] = "Synthetic Certificate Client"
        },
        new JsonObject
        {
          ["id"] = "dddddddd-dddd-4ddd-8ddd-dddddddddddd",
          ["appId"] = "cfa8b339-82a2-471a-a3c9-0fc0be7a4093",
          ["displayName"] = "Synthetic Key Vault",
          ["servicePrincipalNames"] = new JsonArray(audience)
        })
    };
    using var imported = await http.PostAsync($"{server.Portal}api/management/tenants",
        Product.Json(new JsonObject { ["document"] = document }));
    Check(imported.IsSuccessStatusCode, "The certificate tenant imports.");
    await server.ChangeConfiguration(http, configuration =>
    {
      configuration["tenant"] = CertificateTenant;
      configuration["authority"] = server.AuthorityOrigin;
      configuration["authorityCertificate"] = server.Root;
      configuration["grants"] = new JsonObject { [CertificatePrincipal] = new JsonArray("set", "get") };
    });
    Requests.Clear();
    Responses.Clear();
  }

  /// A Secrets client whose released certificate credential signs in at the product's authority.
  static SecretClient CertificateClientFor(Product server, HttpClient http, X509Certificate2 certificate)
  {
    var credential = new ClientCertificateCredential(CertificateTenant, CertificateClient, certificate,
        new ClientCertificateCredentialOptions
        {
          AuthorityHost = new Uri(server.AuthorityOrigin),
          DisableInstanceDiscovery = true,
          Transport = new HttpClientTransport(http)
        });
    var options = new SecretClientOptions { Transport = new HttpClientTransport(http) };
    return new SecretClient(new Uri(server.Vault), credential, options);
  }
}
