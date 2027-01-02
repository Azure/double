using System.Net.Http.Headers;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Certificates;
using Azure.Security.KeyVault.Keys.Cryptography;

// The certificate cases run the released Azure.Security.KeyVault.Certificates 4.10.0 CertificateClient. Each test
// answers the vault's challenge with an earlier request, except the two that check the challenge itself. Those set
// their state up with requests of their own, so the client's first request is the one that the vault challenges.
static partial class Tests
{
  static readonly string[] CertificatePermissions = ["certificates/get", "certificates/list", "certificates/create",
      "certificates/import", "certificates/update", "certificates/delete", "certificates/recover", "certificates/purge",
      "keys/get", "keys/sign", "get", "set"];

  static CertificateClient CertificateClientFor(Product server, HttpClient http, Authority issuer,
      bool observer = false)
  {
    var credential = new ClientSecretCredential(Authority.Tenant,
        observer ? Authority.ObserverApplication : Authority.Application, Guid.NewGuid().ToString(),
        new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          Transport = new HttpClientTransport(http)
        });
    var options = new CertificateClientOptions { Transport = new HttpClientTransport(http) };
    options.Retry.MaxRetries = 3;
    options.AddPolicy(new KeepsLastResponse(), HttpPipelinePosition.PerCall);
    return new CertificateClient(new Uri(server.Vault), credential, options);
  }

  // The answer to the certificate client's latest request. A new CertificateOperation has no raw response until it is
  // polled, cancelled or deleted.
  static Response? LastResponse;

  sealed class KeepsLastResponse : HttpPipelineSynchronousPolicy
  {
    public override void OnReceivedResponse(HttpMessage message) => LastResponse = message.Response;
  }

  static CertificatePolicy SelfSigned(string name, CertificateContentType? contentType = null,
      string issuer = "Self") =>
      new(issuer, $"CN={name}")
      {
        KeyType = CertificateKeyType.Rsa,
        KeySize = 2048,
        ContentType = contentType ?? CertificateContentType.Pkcs12,
        ValidityInMonths = 12,
        Exportable = true,
        ReuseKey = false
      };

  static CancellationToken Minute => new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token;

  // Answers the vault's challenge, so later requests in the process carry a token at once.
  static async Task AnswerChallenge(CertificateClient client)
  {
    await foreach (var _ in client.GetPropertiesOfCertificatesAsync()) { }
  }

  static async Task<KeyVaultCertificateWithPolicy> CreateCertificate(CertificateClient client, string name,
      CertificatePolicy? policy = null)
  {
    var operation = await client.StartCreateCertificateAsync(name, policy ?? SelfSigned(name));
    return (await operation.WaitForCompletionAsync(Minute)).Value;
  }

  // Sends one request with a token the test's issuer signs, without the certificate client.
  static async Task<(int Status, JsonNode? Body)> Raw(HttpClient http, Authority issuer, Product server,
      HttpMethod method, string path, JsonNode? body = null)
  {
    using var request = new HttpRequestMessage(method, $"{server.Vault}{path}?api-version=2026-04-01");
    request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", issuer.Mint());
    if (body is not null) request.Content = Product.Json(body);
    using var response = await http.SendAsync(request);
    var text = await response.Content.ReadAsStringAsync();
    return ((int)response.StatusCode, text.Length == 0 ? null : JsonNode.Parse(text));
  }

  static async Task RawCreate(HttpClient http, Authority issuer, Product server, string name,
      int validityMonths = 12, string issuedBy = "Self")
  {
    var policy = new JsonObject
    {
      ["key_props"] = new JsonObject { ["kty"] = "RSA", ["key_size"] = 2048 },
      ["secret_props"] = new JsonObject { ["contentType"] = "application/x-pkcs12" },
      ["x509_props"] = new JsonObject { ["subject"] = $"CN={name}", ["validity_months"] = validityMonths },
      ["issuer"] = new JsonObject { ["name"] = issuedBy }
    };
    var (status, _) = await Raw(http, issuer, server, HttpMethod.Post, $"certificates/{name}/create",
        new JsonObject { ["policy"] = policy });
    Check(status == 202, "The setup create returns 202.");
  }

  static async Task RawCompleted(HttpClient http, Authority issuer, Product server, string name,
      int validityMonths = 12)
  {
    await RawCreate(http, issuer, server, name, validityMonths);
    var (status, body) = await Raw(http, issuer, server, HttpMethod.Get, $"certificates/{name}/pending");
    Check(status == 200 && body?["status"]?.GetValue<string>() == "completed", "The setup create completes.");
  }

  static async Task RawDeleted(HttpClient http, Authority issuer, Product server, string name)
  {
    await RawCompleted(http, issuer, server, name);
    var (status, _) = await Raw(http, issuer, server, HttpMethod.Delete, $"certificates/{name}");
    Check(status == 200, "The setup delete returns 200.");
  }

  static JsonNode Body(Response response) => JsonNode.Parse(response.Content.ToString())!;

  internal static readonly Dictionary<string, Func<Product, HttpClient, Authority, ClientSecretCredential, Task>> CertificateTests = new()
  {
    ["test_kvc_create_self_signed"] = Certificate((client, server, http, issuer, name) => test_kvc_create_self_signed(client, name)),
    ["test_kvc_x509_public_part"] = Certificate((client, server, http, issuer, name) => test_kvc_x509_public_part(client, name)),
    ["test_kvc_download_pkcs12"] = Certificate((client, server, http, issuer, name) => test_kvc_download_pkcs12(client, http, issuer, server, name)),
    ["test_kvc_download_pem_versioned"] = Certificate((client, server, http, issuer, name) => test_kvc_download_pem_versioned(client, http, issuer, server, name)),
    ["test_kvc_existing_keeps_working"] = Certificate((client, server, http, issuer, name) => test_kvc_existing_keeps_working(client, http, issuer, server, name)),
    ["test_kvc_second_version"] = Certificate((client, server, http, issuer, name) => test_kvc_second_version(client, name)),
    ["test_kvc_list_pages"] = Certificate((client, server, http, issuer, name) => test_kvc_list_pages(client, name)),
    ["test_kvc_policy_read_update"] = Certificate((client, server, http, issuer, name) => test_kvc_policy_read_update(client, name)),
    ["test_kvc_update_properties"] = Certificate((client, server, http, issuer, name) => test_kvc_update_properties(client, name)),
    ["test_kvc_import_pfx"] = Certificate((client, server, http, issuer, name) => test_kvc_import_pfx(client, name)),
    ["test_kvc_import_pem"] = Certificate((client, server, http, issuer, name) => test_kvc_import_pem(client, name)),
    ["test_kvc_pending_read"] = Certificate((client, server, http, issuer, name) => test_kvc_pending_read(client, server, name)),
    ["test_kvc_pending_cancel"] = Certificate((client, server, http, issuer, name) => test_kvc_pending_cancel(client, name)),
    ["test_kvc_pending_delete"] = Certificate((client, server, http, issuer, name) => test_kvc_pending_delete(client, http, issuer, server, name)),
    ["test_kvc_soft_delete_cycle"] = Certificate((client, server, http, issuer, name) => test_kvc_soft_delete_cycle(client, server, name)),
    ["test_kvc_not_found"] = Certificate((client, server, http, issuer, name) => test_kvc_not_found(client)),
    ["test_kvc_forbidden_status"] = Certificate((client, server, http, issuer, name) => test_kvc_forbidden_status(client, server, http, issuer, name)),
    ["test_kvc_merge"] = Certificate((client, server, http, issuer, name) => test_kvc_merge(client, name)),
    ["test_kvc_mixed_case_name"] = Certificate((client, server, http, issuer, name) => test_kvc_mixed_case_name(client, http, issuer, server, name)),
    ["test_kvc_key_signs"] = Certificate((client, server, http, issuer, name) => test_kvc_key_signs(client, http, issuer, name)),
    ["test_kvc_deleted_name_conflict"] = Certificate((client, server, http, issuer, name) => test_kvc_deleted_name_conflict(client, server, http, issuer, name)),
    ["test_kvc_challenge_probe"] = test_kvc_challenge_probe,
    ["test_kvc_bearer_after_challenge"] = test_kvc_bearer_after_challenge
  };

  // Grants the principal the certificate operations and what the tests do with a certificate's key and secret. The
  // observer gets no certificate permission.
  static async Task GrantCertificates(Product server, HttpClient http) =>
    await server.ChangeConfiguration(http, document =>
      document["grants"]![Authority.Principal] = Names(CertificatePermissions));

  // Runs `test` with a fresh certificate name, after an earlier request has answered the vault's challenge.
  static Func<Product, HttpClient, Authority, ClientSecretCredential, Task> Certificate(
      Func<CertificateClient, Product, HttpClient, Authority, string, Task> test) =>
    async (server, http, issuer, _) =>
    {
      await GrantCertificates(server, http);
      var client = CertificateClientFor(server, http, issuer);
      await AnswerChallenge(client);
      Responses.Clear();
      await test(client, server, http, issuer, $"cert-{Guid.NewGuid():N}"[..20]);
    };

  static async Task test_kvc_create_self_signed(CertificateClient client, string name)
  {
    var operation = await client.StartCreateCertificateAsync(name, SelfSigned(name));
    var started = Body(LastResponse!);
    Check(LastResponse!.Status == 202 && started["status"]!.GetValue<string>() == "inProgress"
        && started["issuer"]!["name"]!.GetValue<string>() == "Self"
        && started["cancellation_requested"]!.GetValue<bool>() == false
        && started["csr"] is not null && started["request_id"] is not null
        && started["id"]!.GetValue<string>() == $"{client.VaultUri}certificates/{name}/pending",
        "Create returns 202 with the pending operation.");
    await operation.WaitForCompletionAsync(Minute);
    Check(operation.Properties.Status == "completed", "Polling ends at completed.");
    var read = await client.GetCertificateAsync(name);
    var certificate = read.Value;
    var body = Body(read.GetRawResponse());
    var version = certificate.Properties.Version;
    Check(read.GetRawResponse().Status == 200 && certificate.Id.ToString() == $"{client.VaultUri}certificates/{name}/{version}"
        && certificate.KeyId.ToString().EndsWith($"/{version}") && certificate.SecretId.ToString().EndsWith($"/{version}")
        && body["x5t"]!.GetValue<string>().IndexOfAny(['+', '/', '=']) < 0 && certificate.Properties.X509Thumbprint.Length == 20
        && body["policy"]!["secret_props"]!["contentType"]!.GetValue<string>() == "application/x-pkcs12"
        && certificate.Policy.Subject == $"CN={name}" && certificate.Policy.KeyType == CertificateKeyType.Rsa
        && certificate.Policy.KeySize == 2048 && certificate.Policy.IssuerName == "Self"
        && certificate.Properties.Enabled == true && certificate.Properties.NotBefore < certificate.Properties.ExpiresOn
        && certificate.Properties.CreatedOn <= certificate.Properties.UpdatedOn
        && !string.IsNullOrEmpty(certificate.Properties.RecoveryLevel),
        "The certificate reads back with its ID, version, thumbprint, policy and attributes.");
  }

  static async Task test_kvc_x509_public_part(CertificateClient client, string name)
  {
    await CreateCertificate(client, name);
    var certificate = (await client.GetCertificateAsync(name)).Value;
    using var parsed = X509CertificateLoader.LoadCertificate(certificate.Cer);
    using var key = parsed.GetRSAPublicKey();
    Check(parsed.Subject == $"CN={name}" && parsed.Issuer == parsed.Subject
        && parsed.PublicKey.Oid.Value == "1.2.840.113549.1.1.1" && key?.KeySize == 2048,
        "cer parses as an X.509 certificate with the policy's subject and RSA 2048 key.");
  }

  static void CheckPrivateKeyMatches(X509Certificate2 downloaded, byte[] cer)
  {
    using var bundle = X509CertificateLoader.LoadCertificate(cer);
    using var privateKey = downloaded.GetRSAPrivateKey();
    using var publicKey = bundle.GetRSAPublicKey();
    var data = Encoding.UTF8.GetBytes("synthetic-signed-data");
    var signature = privateKey!.SignData(data, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    Check(downloaded.HasPrivateKey && downloaded.RawData.SequenceEqual(cer)
        && publicKey!.VerifyData(data, signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1),
        "The download holds the certificate and the private key that matches it.");
  }

  static async Task test_kvc_download_pkcs12(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name) => await Download(client, http, issuer, server, name, pem: false);

  static async Task test_kvc_download_pem_versioned(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name) => await Download(client, http, issuer, server, name, pem: true);

  static async Task Download(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name, bool pem)
  {
    var contentType = pem ? CertificateContentType.Pem : CertificateContentType.Pkcs12;
    var created = await CreateCertificate(client, name, SelfSigned(name, contentType));
    Requests.Clear();
    var request = new DownloadCertificateOptions(name);
    if (pem) request.Version = created.Properties.Version;
    using var downloaded = (await client.DownloadCertificateAsync(request)).Value;
    var version = created.Properties.Version;
    Check(Requests.Any(uri => uri.AbsolutePath == $"/secrets/{name}/{version}"),
        "The download reads the secret at the bundle's sid.");
    CheckPrivateKeyMatches(downloaded, created.Cer);
    var (status, secret) = await Raw(http, issuer, server, HttpMethod.Get, $"secrets/{name}/{version}");
    var value = secret?["value"]?.GetValue<string>() ?? "";
    Check(status == 200 && secret?["contentType"]?.GetValue<string>() == contentType.ToString()
        && (pem ? value.Contains("PRIVATE KEY") && value.Contains("CERTIFICATE") : Convert.FromBase64String(value).Length > 0),
        "The secret has the policy's content type.");
  }

  static async Task test_kvc_existing_keeps_working(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name)
  {
    var created = await CreateCertificate(client, name);
    using var downloaded = (await client.DownloadCertificateAsync(new DownloadCertificateOptions(name))).Value;
    CheckPrivateKeyMatches(downloaded, created.Cer);
    var version = created.Properties.Version;
    var secrets = FreshClient(server, http, issuer);
    var secret = await secrets.GetSecretAsync(name, version);
    Check(secret.GetRawResponse().Status == 200
        && secret.Value.Id.ToString() == $"{server.Vault}secrets/{name}/{version}"
        && secret.Value.Properties.ContentType == "application/x-pkcs12" && !string.IsNullOrEmpty(secret.Value.Value),
        "The existing secrets endpoint answers the certificate's secret.");
  }

  static async Task test_kvc_second_version(CertificateClient client, string name)
  {
    var first = await CreateCertificate(client, name);
    var operation = await client.StartCreateCertificateAsync(name, SelfSigned(name));
    Check(LastResponse!.Status == 202, "The second create returns 202.");
    var second = (await operation.WaitForCompletionAsync(Minute)).Value;
    var latest = (await client.GetCertificateAsync(name)).Value;
    var earlier = (await client.GetCertificateVersionAsync(name, first.Properties.Version)).Value;
    Check(latest.Properties.Version == second.Properties.Version && latest.Policy is not null
        && earlier.Id.ToString().EndsWith($"/{first.Properties.Version}") && earlier.Cer.SequenceEqual(first.Cer)
        && !earlier.Cer.SequenceEqual(latest.Cer)
        && !earlier.Properties.X509Thumbprint.SequenceEqual(latest.Properties.X509Thumbprint),
        "Reads by name and by version return the right versions.");
    var versions = new List<string>();
    await foreach (var page in client.GetPropertiesOfCertificateVersionsAsync(name).AsPages())
    {
      Check(page.GetRawResponse().Status == 200, "The version list returns 200.");
      versions.AddRange(page.Values.Select(item => item.Version));
    }
    Check(versions.Count == 2 && versions.ToHashSet().SetEquals([first.Properties.Version, second.Properties.Version]),
        "The version list holds exactly both versions.");
  }

  static async Task test_kvc_list_pages(CertificateClient client, string name)
  {
    var names = Enumerable.Range(0, 26).Select(index => $"{name}-{index}").ToList();
    var operations = new List<CertificateOperation>();
    foreach (var each in names) operations.Add(await client.StartCreateCertificateAsync(each, SelfSigned(each)));
    foreach (var operation in operations) await operation.WaitForCompletionAsync(Minute);
    var seen = new List<string>();
    var pages = 0;
    string? lastToken = "unset";
    await foreach (var page in client.GetPropertiesOfCertificatesAsync().AsPages())
    {
      pages++;
      Check(page.GetRawResponse().Status == 200 && page.Values.Count <= 25, "Each page returns 200 with at most 25 items.");
      Check(page.Values.All(item => item.X509Thumbprint is { Length: > 0 } && item.CreatedOn.HasValue),
          "Each item carries its thumbprint and attributes.");
      seen.AddRange(page.Values.Select(item => item.Name));
      lastToken = page.ContinuationToken;
    }
    Check(pages >= 2 && lastToken is null && seen.Count == 26 && seen.ToHashSet().SetEquals(names),
        "The pages list every certificate exactly once and end without a nextLink.");
  }

  static async Task test_kvc_policy_read_update(CertificateClient client, string name)
  {
    await CreateCertificate(client, name);
    var read = await client.GetCertificatePolicyAsync(name);
    var policy = read.Value;
    Check(read.GetRawResponse().Status == 200
        && Body(read.GetRawResponse())["id"]!.GetValue<string>() == $"{client.VaultUri}certificates/{name}/policy"
        && policy.Subject == $"CN={name}" && policy.ValidityInMonths == 12 && policy.IssuerName == "Self"
        && policy.CreatedOn.HasValue && policy.UpdatedOn.HasValue, "The policy reads back.");
    policy.ValidityInMonths = 24;
    var updated = await client.UpdateCertificatePolicyAsync(name, policy);
    var again = (await client.GetCertificatePolicyAsync(name)).Value;
    Check(updated.GetRawResponse().Status == 200 && updated.Value.ValidityInMonths == 24
        && again.ValidityInMonths == 24 && again.Subject == $"CN={name}", "The policy update persists.");
  }

  static async Task test_kvc_update_properties(CertificateClient client, string name)
  {
    await CreateCertificate(client, name);
    var certificate = (await client.GetCertificateAsync(name)).Value;
    var before = certificate.Properties.UpdatedOn;
    certificate.Properties.Enabled = false;
    certificate.Properties.Tags["env"] = "test";
    var updated = await client.UpdateCertificatePropertiesAsync(certificate.Properties);
    Check(updated.GetRawResponse().Status == 200 && updated.Value.Properties.Enabled == false
        && updated.Value.Properties.Tags.Count == 1 && updated.Value.Properties.Tags["env"] == "test"
        && updated.Value.Properties.UpdatedOn >= before, "The update sets enabled and tags.");
  }

  static async Task test_kvc_import_pfx(CertificateClient client, string name) => await Import(client, name, pem: false);

  static async Task test_kvc_import_pem(CertificateClient client, string name) => await Import(client, name, pem: true);

  static async Task test_kvc_not_found(CertificateClient client) =>
    await ExpectStatus(() => client.GetCertificateAsync("missing-certificate"), 404, "CertificateNotFound");

  static async Task Import(CertificateClient client, string name, bool pem)
  {
    using var rsa = RSA.Create(2048);
    var request = new CertificateRequest($"CN={name}", rsa, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    using var local = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5), DateTimeOffset.UtcNow.AddYears(1));
    var contentType = pem ? CertificateContentType.Pem : CertificateContentType.Pkcs12;
    var password = pem ? null : $"synthetic-{Guid.NewGuid():N}";
    var bytes = pem
        ? Encoding.ASCII.GetBytes(rsa.ExportPkcs8PrivateKeyPem() + "\n" + local.ExportCertificatePem() + "\n")
        : local.ExportPkcs12(Pkcs12ExportPbeParameters.Pbes2Aes256Sha256, password);
    var options = new ImportCertificateOptions(name, bytes)
    {
      Password = password,
      Policy = new CertificatePolicy(WellKnownIssuerNames.Unknown, $"CN={name}") { ContentType = contentType }
    };
    var imported = await client.ImportCertificateAsync(options);
    var read = (await client.GetCertificateAsync(name)).Value;
    Check(imported.GetRawResponse().Status == 200 && imported.Value.Cer.SequenceEqual(local.RawData)
        && imported.Value.Policy.ContentType == contentType
        && read.Id == imported.Value.Id && read.Cer.SequenceEqual(local.RawData)
        && read.Properties.X509Thumbprint.SequenceEqual(imported.Value.Properties.X509Thumbprint),
        "The imported certificate reads back with its bytes.");
  }

  static async Task test_kvc_pending_read(CertificateClient client, Product server, string name)
  {
    await client.StartCreateCertificateAsync(name, SelfSigned(name));
    await client.GetCertificateOperationAsync(name);
    var body = Body(LastResponse!);
    Check(LastResponse!.Status == 200
        && body["id"]!.GetValue<string>() == $"{server.Vault}certificates/{name}/pending"
        && body["issuer"]!["name"]!.GetValue<string>() == "Self"
        && body["cancellation_requested"]!.GetValue<bool>() == false
        && body["status"]!.GetValue<string>() is "inProgress" or "completed"
        && body["csr"] is not null && body["request_id"] is not null, "The pending operation reads back.");
  }

  static async Task test_kvc_pending_cancel(CertificateClient client, string name)
  {
    var operation = await client.StartCreateCertificateAsync(name, SelfSigned(name));
    await operation.CancelAsync();
    var cancelled = Body(operation.GetRawResponse());
    Check(operation.GetRawResponse().Status == 200 && cancelled["cancellation_requested"]!.GetValue<bool>()
        && cancelled["status"]!.GetValue<string>() == "inProgress", "Cancel returns the operation with cancellation_requested.");
    try { await operation.UpdateStatusAsync(); } catch (OperationCanceledException) { }
    Check(operation.Properties.Status == "cancelled" && operation.HasCompleted, "A later read returns cancelled and polling stops.");
  }

  static async Task test_kvc_pending_delete(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name)
  {
    var operation = await client.StartCreateCertificateAsync(name, SelfSigned(name));
    await operation.DeleteAsync();
    Check(operation.GetRawResponse().Status == 200, "Delete returns 200 with the operation.");
    try { await operation.UpdateStatusAsync(); } catch (InvalidOperationException) { } catch (RequestFailedException) { }
    Check(operation.HasCompleted, "The client treats the operation as deleted.");
    var (status, body) = await Raw(http, issuer, server, HttpMethod.Get, $"certificates/{name}/pending");
    Check(status == 404 && body?["error"]?["code"]?.GetValue<string>() == "PendingCertificateNotFound",
        "A later read returns 404 PendingCertificateNotFound.");
  }

  static async Task test_kvc_soft_delete_cycle(CertificateClient client, Product server, string name)
  {
    var created = await CreateCertificate(client, name);
    var deletion = await client.StartDeleteCertificateAsync(name);
    var deleted = deletion.Value;
    Check(deletion.GetRawResponse().Status == 200 && deleted.RecoveryId.ToString() == $"{server.Vault}deletedcertificates/{name}"
        && deleted.DeletedOn.HasValue && deleted.ScheduledPurgeDate == deleted.DeletedOn!.Value.AddDays(90)
        && deleted.Cer.SequenceEqual(created.Cer) && !string.IsNullOrEmpty(deleted.Properties.RecoveryLevel),
        "Delete returns the deleted certificate.");
    await deletion.WaitForCompletionAsync(Minute);
    var read = await client.GetDeletedCertificateAsync(name);
    Check(read.GetRawResponse().Status == 200 && read.Value.RecoveryId == deleted.RecoveryId, "The deleted certificate reads back.");
    await ExpectStatus(() => client.GetCertificateAsync(name), 404);
    var recovery = await client.StartRecoverDeletedCertificateAsync(name);
    Check(recovery.GetRawResponse().Status == 200, "Recover returns 200.");
    await recovery.WaitForCompletionAsync(Minute);
    var recovered = (await client.GetCertificateAsync(name)).Value;
    Check(recovered.Id == created.Id && recovered.Cer.SequenceEqual(created.Cer), "Recovery restores the certificate.");
    await (await client.StartDeleteCertificateAsync(name)).WaitForCompletionAsync(Minute);
    Check((await client.GetDeletedCertificateAsync(name)).GetRawResponse().Status == 200, "The second delete is readable.");
    Check((await client.PurgeDeletedCertificateAsync(name)).Status == 204, "Purge returns 204.");
    await ExpectStatus(() => client.GetDeletedCertificateAsync(name), 404);
    await ExpectStatus(() => client.GetCertificateAsync(name), 404);
  }

  static async Task test_kvc_forbidden_status(CertificateClient client, Product server, HttpClient http,
      Authority issuer, string name)
  {
    var created = await CreateCertificate(client, name);
    var observer = CertificateClientFor(server, http, issuer, observer: true);
    ErrorResponses.Clear();
    await ExpectStatus(() => observer.GetCertificateAsync(name), 403);
    Check(ErrorResponses.Any(response => response.Status == 403 && response.Envelope),
        "The 403 carries a KeyVaultError body.");
    var read = (await client.GetCertificateAsync(name)).Value;
    Check(read.Properties.Version == created.Properties.Version && read.Cer.SequenceEqual(created.Cer),
        "The certificate is unchanged.");
  }

  // Signs the request of a pending operation with a local authority and merges the chain back.
  static async Task test_kvc_merge(CertificateClient client, string name)
  {
    var operation = await client.StartCreateCertificateAsync(name, SelfSigned(name, issuer: WellKnownIssuerNames.Unknown));
    Check(operation.Properties.Status == "inProgress", "The operation waits for the merge.");
    using var authorityKey = RSA.Create(2048);
    var authority = new CertificateRequest("CN=Acceptance authority", authorityKey, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    authority.CertificateExtensions.Add(new X509BasicConstraintsExtension(true, false, 0, true));
    using var root = authority.CreateSelfSigned(DateTimeOffset.UtcNow.AddHours(-1), DateTimeOffset.UtcNow.AddYears(2));
    var request = CertificateRequest.LoadSigningRequest(operation.Properties.Csr, HashAlgorithmName.SHA256,
        CertificateRequestLoadOptions.Default, RSASignaturePadding.Pkcs1);
    Check(request.SubjectName.Name == $"CN={name}", "The signing request has the policy's subject.");
    using var signed = request.Create(root, DateTimeOffset.UtcNow.AddMinutes(-5), DateTimeOffset.UtcNow.AddYears(1),
        RandomNumberGenerator.GetBytes(8));
    var merged = await client.MergeCertificateAsync(new MergeCertificateOptions(name, [signed.RawData, root.RawData]));
    Check(merged.GetRawResponse().Status == 201 && merged.Value.Cer.SequenceEqual(signed.RawData),
        "The merge returns 201 with the signed certificate.");
    await operation.UpdateStatusAsync();
    Check(operation.HasCompleted && operation.Properties.Status == "completed", "The operation is completed.");
    var read = (await client.GetCertificateAsync(name)).Value;
    Check(read.Id == merged.Value.Id && read.Cer.SequenceEqual(signed.RawData), "The merged certificate reads back.");
    using var downloaded = (await client.DownloadCertificateAsync(new DownloadCertificateOptions(name))).Value;
    CheckPrivateKeyMatches(downloaded, signed.RawData);
  }

  static async Task test_kvc_mixed_case_name(CertificateClient client, HttpClient http, Authority issuer,
      Product server, string name)
  {
    var mixed = $"Mixed-{name}";
    var created = await CreateCertificate(client, mixed);
    var version = created.Properties.Version;
    foreach (var spelling in new[] { mixed, mixed.ToLowerInvariant(), mixed.ToUpperInvariant() })
    {
      Check((await client.GetCertificateAsync(spelling)).Value.Cer.SequenceEqual(created.Cer),
          "The latest version reads with any casing of the name.");
      Check((await client.GetCertificateVersionAsync(spelling, version.ToUpperInvariant())).Value.Cer.SequenceEqual(created.Cer),
          "The version reads with any casing of the name and the version.");
      var versions = new List<string>();
      await foreach (var item in client.GetPropertiesOfCertificateVersionsAsync(spelling)) versions.Add(item.Version);
      Check(versions.SequenceEqual([version]), "The versions list with any casing of the name.");
    }
    var second = await CreateCertificate(client, mixed.ToUpperInvariant(), SelfSigned(mixed));
    Check(second.Properties.Version != version, "A create with another casing makes a new version.");
    var names = new List<string>();
    await foreach (var item in client.GetPropertiesOfCertificatesAsync()) names.Add(item.Name);
    Check(names.Count == 1, "The vault holds one certificate.");
    await (await client.StartDeleteCertificateAsync(mixed.ToLowerInvariant())).WaitForCompletionAsync(Minute);
    Check((await client.GetDeletedCertificateAsync(mixed.ToUpperInvariant())).GetRawResponse().Status == 200,
        "The deleted certificate reads with any casing of the name.");
    await ExpectStatus(() => client.GetCertificateAsync(mixed), 404);
  }

  static async Task test_kvc_key_signs(CertificateClient client, HttpClient http, Authority issuer, string name)
  {
    var created = await CreateCertificate(client, name);
    var credential = new ClientSecretCredential(Authority.Tenant, Authority.Application, Guid.NewGuid().ToString(),
        new ClientSecretCredentialOptions
        {
          AuthorityHost = new Uri(issuer.Origin),
          Transport = new HttpClientTransport(http)
        });
    var signed = await Crypto(created.KeyId, http, credential).SignDataAsync(SignatureAlgorithm.RS256, SignedMessage);
    using var certificate = X509CertificateLoader.LoadCertificate(created.Cer);
    using var key = certificate.GetRSAPublicKey()!;
    Check(signed.KeyId == created.KeyId.ToString() && key.VerifyData(SignedMessage, signed.Signature,
        HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1), "The certificate verifies what its key signs.");
  }

  static async Task test_kvc_deleted_name_conflict(CertificateClient client, Product server, HttpClient http,
      Authority issuer, string name)
  {
    await CreateCertificate(client, name);
    await (await client.StartDeleteCertificateAsync(name)).WaitForCompletionAsync(Minute);
    await ExpectStatus(() => client.StartCreateCertificateAsync(name, SelfSigned(name)), 409);
    await ExpectStatus(() => FreshClient(server, http, issuer).SetSecretAsync(name, "synthetic"), 409);
    Check((await client.PurgeDeletedCertificateAsync(name)).Status == 204, "Purge returns 204.");
    Check((await FreshClient(server, http, issuer).SetSecretAsync(name, "synthetic")).GetRawResponse().Status == 200,
        "The purge releases the name.");
  }

  // One certificate operation as the client's first request to the vault: what it needs in the vault before, the
  // request it sends, and the operation, which returns the status of its answer.
  sealed record CertificateFlow(string Operation, string Method, string Path, Func<Task> Prepare, Func<Task<int>> Run);

  static CertificateFlow[] CertificateFlows(CertificateClient client, Product server, HttpClient http, Authority issuer)
  {
    const string name = "challenge-certificate";
    Task Nothing() => Task.CompletedTask;
    // Nobody merges a certificate here, so the operation stays in progress while the test reads the vault's state.
    Task Pending() => RawCreate(http, issuer, server, name, issuedBy: "Unknown");
    Task Completed() => RawCompleted(http, issuer, server, name);
    Task Deleted() => RawDeleted(http, issuer, server, name);
    async Task<int> List(AsyncPageable<CertificateProperties> items)
    {
      await foreach (var page in items.AsPages()) return page.GetRawResponse().Status;
      return 0;
    }
    return
    [
      new("CreateCertificate", "POST", $"/certificates/{name}/create", Nothing,
          async () =>
          {
            await client.StartCreateCertificateAsync(name, SelfSigned(name));
            return LastResponse!.Status;
          }),
      new("GetCertificateOperation", "GET", $"/certificates/{name}/pending", Pending,
          async () =>
          {
            await client.GetCertificateOperationAsync(name);
            return LastResponse!.Status;
          }),
      new("UpdateCertificateOperation", "PATCH", $"/certificates/{name}/pending", Pending, async () =>
      {
        var operation = new CertificateOperation(client, name);
        await operation.CancelAsync();
        return operation.GetRawResponse().Status;
      }),
      new("DeleteCertificateOperation", "DELETE", $"/certificates/{name}/pending", Pending, async () =>
      {
        var operation = new CertificateOperation(client, name);
        await operation.DeleteAsync();
        return operation.GetRawResponse().Status;
      }),
      new("GetCertificate", "GET", $"/certificates/{name}", Completed,
          async () => (await client.GetCertificateAsync(name)).GetRawResponse().Status),
      new("UpdateCertificate", "PATCH", $"/certificates/{name}", Completed,
          async () => (await client.UpdateCertificatePropertiesAsync(new CertificateProperties(name) { Enabled = false })).GetRawResponse().Status),
      new("GetCertificateVersions", "GET", $"/certificates/{name}/versions", Completed,
          () => List(client.GetPropertiesOfCertificateVersionsAsync(name))),
      new("GetCertificates", "GET", "/certificates", Completed, () => List(client.GetPropertiesOfCertificatesAsync())),
      new("GetCertificatePolicy", "GET", $"/certificates/{name}/policy", Completed,
          async () => (await client.GetCertificatePolicyAsync(name)).GetRawResponse().Status),
      new("UpdateCertificatePolicy", "PATCH", $"/certificates/{name}/policy", Completed,
          async () => (await client.UpdateCertificatePolicyAsync(name, SelfSigned(name))).GetRawResponse().Status),
      new("ImportCertificate", "POST", $"/certificates/{name}/import", Nothing, async () =>
      {
        using var key = RSA.Create(2048);
        using var local = new CertificateRequest($"CN={name}", key, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1)
            .CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5), DateTimeOffset.UtcNow.AddYears(1));
        var pfx = local.ExportPkcs12(Pkcs12ExportPbeParameters.Pbes2Aes256Sha256, null);
        return (await client.ImportCertificateAsync(new ImportCertificateOptions(name, pfx))).GetRawResponse().Status;
      }),
      new("DeleteCertificate", "DELETE", $"/certificates/{name}", Completed,
          async () => (await client.StartDeleteCertificateAsync(name)).GetRawResponse().Status),
      new("GetDeletedCertificate", "GET", $"/deletedcertificates/{name}", Deleted,
          async () => (await client.GetDeletedCertificateAsync(name)).GetRawResponse().Status),
      new("RecoverDeletedCertificate", "POST", $"/deletedcertificates/{name}/recover", Deleted,
          async () => (await client.StartRecoverDeletedCertificateAsync(name)).GetRawResponse().Status),
      new("PurgeDeletedCertificate", "DELETE", $"/deletedcertificates/{name}", Deleted,
          async () => (await client.PurgeDeletedCertificateAsync(name)).Status)
    ];
  }

  // Runs each operation on a vault that holds only what the operation needs, and checks its first two exchanges.
  static async Task EachCertificateFlow(Product server, HttpClient http, Authority issuer, ClientSecretCredential credential,
      Action<CertificateFlow, (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge),
          (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge), int> check)
  {
    await GrantCertificates(server, http);
    var token = (await credential.GetTokenAsync(new TokenRequestContext([$"{VaultAudience(server)}/.default"]))).Token;
    using var quiet = Trust(new Untraced(), server.Root, issuer.Root);
    string[] state = ["certificates", "certificates/challenge-certificate/versions", "deletedcertificates/challenge-certificate"];
    var client = CertificateClientFor(server, http, issuer);
    foreach (var flow in CertificateFlows(client, server, http, issuer))
    {
      await ClearCertificate(http, issuer, server, "challenge-certificate");
      await flow.Prepare();
      ForgetChallenges(typeof(CertificateClient));
      Responses.Clear();
      Probes.Clear();
      ProbeObserver = (new Uri(server.Vault).Host, () => VaultState(quiet, server, token, state));
      int status;
      try { status = await flow.Run(); }
      finally { ProbeObserver = null; }
      var exchanges = Responses.Where(response => response.Uri.Host == new Uri(server.Vault).Host).ToList();
      Check(exchanges.Count >= 2, $"{flow.Operation} reaches the vault twice.");
      check(flow, exchanges[0], exchanges[1], status);
    }
  }

  static async Task ClearCertificate(HttpClient http, Authority issuer, Product server, string name)
  {
    await Raw(http, issuer, server, HttpMethod.Delete, $"certificates/{name}/pending");
    await Raw(http, issuer, server, HttpMethod.Delete, $"certificates/{name}");
    await Raw(http, issuer, server, HttpMethod.Delete, $"deletedcertificates/{name}");
  }

  static Task test_kvc_challenge_probe(Product server, HttpClient http, Authority issuer, ClientSecretCredential credential) =>
    EachCertificateFlow(server, http, issuer, credential, (flow, probe, resend, _) =>
    {
      Check(Probes.Count == 1 && Probes[0].Uri == probe.Uri && !Probes[0].HasBody,
          $"The first {flow.Operation} request arrives without a body.");
      Check(Probes[0].Before == Probes[0].After, $"The {flow.Operation} probe leaves the vault's state unchanged.");
      Check(!probe.Authenticated && probe.Status == 401 && probe.Challenge is { } challenge
          && challenge.StartsWith("Bearer ", StringComparison.OrdinalIgnoreCase)
          && challenge.Contains("authorization=") && challenge.Contains(Authority.Tenant) && challenge.Contains("resource="),
          $"The first {flow.Operation} request has no token and gets 401 with the Bearer challenge.");
      Check(probe.Method == flow.Method && probe.Uri.AbsolutePath.TrimEnd('/') == flow.Path
          && resend.Authenticated && resend.Uri == probe.Uri, $"The client accepts the {flow.Operation} challenge and resends.");
    });

  static Task test_kvc_bearer_after_challenge(Product server, HttpClient http, Authority issuer, ClientSecretCredential credential) =>
    EachCertificateFlow(server, http, issuer, credential, (flow, _, resend, status) =>
    {
      var expected = flow.Operation switch { "CreateCertificate" => 202, "PurgeDeletedCertificate" => 204, _ => 200 };
      Check(resend.Authenticated && resend.Method == flow.Method && resend.Status == expected && status == expected,
          $"The resent {flow.Operation} returns {expected}.");
    });
}
