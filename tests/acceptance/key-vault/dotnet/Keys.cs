using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.Security.KeyVault.Keys;
using Azure.Security.KeyVault.Keys.Cryptography;

// The key cases run the released Azure.Security.KeyVault.Keys 4.11.0 KeyClient and CryptographyClient.
static partial class Tests
{
  internal static readonly Dictionary<string, Func<Product, HttpClient, Authority, ClientSecretCredential, Task>> KeyTests = new()
  {
    [nameof(test_dotnet_keys_create_and_read)] = test_dotnet_keys_create_and_read,
    [nameof(test_dotnet_keys_versions)] = test_dotnet_keys_versions,
    [nameof(test_dotnet_keys_list_paged)] = test_dotnet_keys_list_paged,
    [nameof(test_dotnet_keys_update)] = test_dotnet_keys_update,
    [nameof(test_dotnet_crypto_sign_and_verify)] = test_dotnet_crypto_sign_and_verify,
    [nameof(test_dotnet_crypto_wrap_and_encrypt)] = test_dotnet_crypto_wrap_and_encrypt,
    [nameof(test_dotnet_import_key_and_sign)] = test_dotnet_import_key_and_sign,
    [nameof(test_dotnet_key_soft_delete_lifecycle)] = test_dotnet_key_soft_delete_lifecycle,
    [nameof(test_dotnet_key_not_found)] = test_dotnet_key_not_found,
    [nameof(test_dotnet_key_forbidden)] = test_dotnet_key_forbidden,
    [nameof(test_dotnet_key_disabled_and_not_permitted)] = test_dotnet_key_disabled_and_not_permitted,
    [nameof(test_dotnet_key_challenge_probe)] = test_dotnet_key_challenge_probe,
    [nameof(test_dotnet_key_bearer_after_challenge)] = test_dotnet_key_bearer_after_challenge
  };

  // Each permission the Keys specification names as "the keys/<name> permission".
  static readonly string[] KeyPermissions = ["keys/create", "keys/import", "keys/get", "keys/list", "keys/update",
      "keys/delete", "keys/recover", "keys/purge", "keys/sign", "keys/verify", "keys/wrapKey", "keys/unwrapKey",
      "keys/encrypt", "keys/decrypt"];

  // The second principal performs the cryptographic operations but can't read keys, so CryptographyClient
  // gets 403 from its GetKey and sends every operation to the service.
  static readonly string[] CryptoPermissions = ["keys/sign", "keys/verify", "keys/wrapKey", "keys/unwrapKey",
      "keys/encrypt", "keys/decrypt"];

  static readonly byte[] SignedMessage = Encoding.UTF8.GetBytes("azure-double signs this message");

  // While set, the trace handler treats each request to this host without a token as a probe, and records whether
  // it carries a body and the state `State` reads before it is sent and once its response arrives.
  internal static (string Host, Func<Task<string>> State)? ProbeObserver;
  internal static readonly List<(Uri Uri, bool HasBody, string Before, string After)> Probes = [];

  // The cryptographic operations CryptographyClient sends to {kid}/{operation}.
  static readonly string[] WrapAndEncryptOperations = ["wrapkey", "unwrapkey", "encrypt", "decrypt"];

  sealed class Untraced : DelegatingHandler;

  static JsonArray Names(string[] names) => new(names.Select(name => (JsonNode?)JsonValue.Create(name)).ToArray());

  static async Task GrantKeys(Product server, HttpClient http) =>
    await server.ChangeConfiguration(http, document =>
    {
      document["grants"]![Authority.Principal] = Names(KeyPermissions);
      document["grants"]![Authority.ObserverPrincipal] = Names(CryptoPermissions);
    });

  static KeyClient Keys(Product server, HttpClient http, TokenCredential credential)
  {
    var options = new KeyClientOptions { Transport = new HttpClientTransport(http) };
    options.Retry.MaxRetries = 3;
    return new KeyClient(new Uri(server.Vault), credential, options);
  }

  static ClientSecretCredential Observer(HttpClient http, Authority issuer) =>
    new(Authority.Tenant, Authority.ObserverApplication, Guid.NewGuid().ToString(), new ClientSecretCredentialOptions
    {
      AuthorityHost = new Uri(issuer.Origin),
      Transport = new HttpClientTransport(http)
    });

  static CryptographyClient Crypto(Uri kid, HttpClient http, TokenCredential credential) =>
    new(kid, credential, new CryptographyClientOptions { Transport = new HttpClientTransport(http) });

  static T With<T>(T options, params KeyOperation[] operations) where T : CreateKeyOptions
  {
    foreach (var operation in operations) options.KeyOperations.Add(operation);
    return options;
  }

  // JsonWebKey.HasPrivateKey is internal and, for an RSA or EC key, reads whether D is set, so the
  // tests read the public private parameters instead.
  static bool HoldsNoPrivateKey(JsonWebKey key) =>
    key.D is null && key.DP is null && key.DQ is null && key.QI is null && key.P is null && key.Q is null;

  static bool CarriesNoPrivateKey(Response response) =>
    JsonNode.Parse(response.Content.ToString())?["key"] is JsonObject key
    && new[] { "d", "p", "q", "dp", "dq", "qi" }.All(field => !key.ContainsKey(field));

  // Verifies `signature` of `digest` with the public key the vault returned, without the vault.
  static bool LocallyVerifies(KeyVaultKey key, byte[] digest, byte[] signature)
  {
    if (key.KeyType == KeyType.Rsa)
    {
      using var rsa = RSA.Create(new RSAParameters { Modulus = key.Key.N, Exponent = key.Key.E });
      return rsa.VerifyHash(digest, signature, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    }
    using var ec = ECDsa.Create(new ECParameters
    {
      Curve = ECCurve.NamedCurves.nistP256,
      Q = new ECPoint { X = key.Key.X, Y = key.Key.Y }
    });
    return ec.VerifyHash(digest, signature);
  }

  static async Task test_dotnet_keys_create_and_read(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var rsaOptions = With(new CreateRsaKeyOptions("rsa-key") { KeySize = 2048 }, KeyOperation.Sign,
        KeyOperation.Verify, KeyOperation.WrapKey, KeyOperation.UnwrapKey, KeyOperation.Encrypt, KeyOperation.Decrypt);
    var ecOptions = With(new CreateEcKeyOptions("ec-key") { CurveName = KeyCurveName.P256 }, KeyOperation.Sign,
        KeyOperation.Verify);
    var rsa = await client.CreateRsaKeyAsync(rsaOptions);
    var ec = await client.CreateEcKeyAsync(ecOptions);
    foreach (var (created, operations) in new[] { (rsa, rsaOptions.KeyOperations), (ec, ecOptions.KeyOperations) })
    {
      var read = await client.GetKeyAsync(created.Value.Name);
      var key = read.Value;
      Check(created.GetRawResponse().Status == 200 && read.GetRawResponse().Status == 200, "CreateKey and GetKey return 200.");
      Check(key.Id == created.Value.Id && created.Value.Properties.Version == created.Value.Id.Segments.Last()
          && created.Value.Id.GetLeftPart(UriPartial.Authority) == new Uri(server.Vault).GetLeftPart(UriPartial.Authority)
          && created.Value.Id.AbsolutePath == $"/keys/{created.Value.Name}/{created.Value.Properties.Version}",
          "The kid is {vault-uri}/keys/{name}/{version}, and GetKey returns the created kid.");
      Check(key.Key.KeyOps.ToHashSet().SetEquals(operations), "key_ops lists exactly the requested operations.");
      Check(key.Properties.Enabled == true && key.Properties.CreatedOn is { } createdOn
          && key.Properties.UpdatedOn is { } updatedOn && updatedOn >= createdOn, "attributes hold enabled, created and updated.");
      Check(HoldsNoPrivateKey(created.Value.Key) && HoldsNoPrivateKey(key.Key) && CarriesNoPrivateKey(created.GetRawResponse())
          && CarriesNoPrivateKey(read.GetRawResponse()), "No private key material appears.");
    }
    Check(rsa.Value.KeyType == KeyType.Rsa && rsa.Value.Key.N.Length == 256 && rsa.Value.Key.E.Length > 0, "The RSA key has a 2048-bit n and e.");
    Check(ec.Value.KeyType == KeyType.Ec && ec.Value.Key.CurveName == KeyCurveName.P256
        && ec.Value.Key.X.Length == 32 && ec.Value.Key.Y.Length == 32, "The elliptic curve key is on P-256 with x and y.");
    var reread = (await client.GetKeyAsync("rsa-key")).Value;
    Check(reread.Key.N.SequenceEqual(rsa.Value.Key.N), "GetKey returns the created n.");
    // The transport refuses to connect anywhere but loopback, so a request to another host, such as the instance
    // discovery that Azure.Identity sends to the public cloud, fails before it leaves the machine. What reached the
    // network is the connections the transport opened, and each answered request.
    lock (Connections)
      Check(Connections.Count > 0 && Connections.All(endpoint => IPAddress.IsLoopback(endpoint.Address))
          && Responses.All(response => IsServiceUrl(response.Uri)), "No request leaves the machine.");
  }

  static async Task test_dotnet_keys_versions(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var first = await client.CreateRsaKeyAsync(new CreateRsaKeyOptions("versioned-key"));
    var second = await client.CreateRsaKeyAsync(new CreateRsaKeyOptions("versioned-key"));
    Check(first.GetRawResponse().Status == 200 && second.GetRawResponse().Status == 200
        && first.Value.Properties.Version != second.Value.Properties.Version, "Two creates make two versions.");
    var latest = await client.GetKeyAsync("versioned-key");
    Check(latest.GetRawResponse().Status == 200 && latest.Value.Id == second.Value.Id
        && latest.Value.Key.N.SequenceEqual(second.Value.Key.N), "The latest version by name is the second.");
    var earlier = await client.GetKeyAsync("versioned-key", first.Value.Properties.Version);
    Check(earlier.GetRawResponse().Status == 200 && earlier.Value.Id == first.Value.Id
        && earlier.Value.Key.N.SequenceEqual(first.Value.Key.N) && !first.Value.Key.N.SequenceEqual(second.Value.Key.N),
        "The earlier version by its version is the first, with its own n.");
    var ids = new List<Uri>();
    await foreach (var page in client.GetPropertiesOfKeyVersionsAsync("versioned-key").AsPages())
    {
      Check(page.GetRawResponse().Status == 200 && !page.GetRawResponse().Content.ToString().Contains("\"n\""),
          "Version pages return 200 with no key material.");
      Check(page.Values.All(item => item.Enabled.HasValue && item.CreatedOn.HasValue && item.UpdatedOn.HasValue),
          "Each listed version carries its attributes.");
      ids.AddRange(page.Values.Select(item => item.Id));
    }
    Check(ids.Count == 2 && ids.ToHashSet().SetEquals([first.Value.Id, second.Value.Id]), "The versions are exactly the two kids.");
  }

  static async Task test_dotnet_keys_list_paged(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    for (var index = 0; index < 26; index++) await client.CreateEcKeyAsync(new CreateEcKeyOptions($"paged-{index:00}"));
    var pages = new List<Page<KeyProperties>>();
    await foreach (var page in client.GetPropertiesOfKeysAsync().AsPages()) pages.Add(page);
    Check(pages.Count >= 2 && pages.All(page => page.GetRawResponse().Status == 200 && page.Values.Count <= 25)
        && pages.Take(pages.Count - 1).All(page => !string.IsNullOrEmpty(page.ContinuationToken)),
        "At least two pages of at most 25, and each page but the last has a nextLink.");
    var ids = pages.SelectMany(page => page.Values.Select(item => item.Id)).ToList();
    Check(ids.Count == 26 && ids.Distinct().Count() == 26
        && ids.All(id => id.AbsolutePath.StartsWith("/keys/paged-", StringComparison.Ordinal) && id.Segments.Length == 3)
        && pages.All(page => page.Values.All(item => item.CreatedOn.HasValue)),
        "The pages list each of the 26 unversioned kids once, with attributes.");
  }

  static async Task test_dotnet_keys_update(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var created = (await client.CreateRsaKeyAsync(new CreateRsaKeyOptions("update-key"))).Value;
    var properties = new KeyProperties("update-key")
    {
      Enabled = false,
      ExpiresOn = DateTimeOffset.Parse("2030-01-01T00:00:00Z")
    };
    properties.Tags["purpose"] = "scenario";
    var updated = await client.UpdateKeyPropertiesAsync(properties);
    var body = JsonNode.Parse(updated.GetRawResponse().Content.ToString())!;
    Check(updated.GetRawResponse().Status == 200 && (bool?)body["attributes"]?["enabled"] == false
        && (long?)body["attributes"]?["exp"] == 1893456000 && (string?)body["tags"]?["purpose"] == "scenario"
        && body["tags"]!.AsObject().Count == 1, "UpdateKey returns the new enabled flag, expiry and tags.");
    var read = await client.GetKeyAsync("update-key");
    Check(read.GetRawResponse().Status == 200 && read.Value.Properties.Enabled == false
        && read.Value.Properties.ExpiresOn == properties.ExpiresOn && read.Value.Properties.Tags.Count == 1
        && read.Value.Properties.Tags["purpose"] == "scenario" && read.Value.Id == created.Id
        && read.Value.Properties.UpdatedOn >= created.Properties.UpdatedOn, "GetKey reads the changes back.");
    // A second update, beyond the case's criteria, changes the operations and the start date and keeps the rest.
    var second = new KeyProperties("update-key") { NotBefore = DateTimeOffset.Parse("2020-01-01T00:00:00Z") };
    await client.UpdateKeyPropertiesAsync(second, [KeyOperation.Verify]);
    read = await client.GetKeyAsync("update-key");
    Check(read.Value.Key.KeyOps.SequenceEqual([KeyOperation.Verify])
        && read.Value.Properties.NotBefore == second.NotBefore && read.Value.Properties.ExpiresOn == properties.ExpiresOn
        && read.Value.Properties.Enabled == false, "The second update changes the operations and the start date only.");
    Check(read.Value.Key.N.SequenceEqual(created.Key.N) && read.Value.Key.E.SequenceEqual(created.Key.E),
        "The key material stays the same.");
  }

  static async Task test_dotnet_crypto_sign_and_verify(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var rsa = (await client.CreateRsaKeyAsync(With(new CreateRsaKeyOptions("signing-rsa") { KeySize = 2048 },
        KeyOperation.Sign, KeyOperation.Verify))).Value;
    var ec = (await client.CreateEcKeyAsync(With(new CreateEcKeyOptions("signing-ec") { CurveName = KeyCurveName.P256 },
        KeyOperation.Sign, KeyOperation.Verify))).Value;
    var observer = Observer(http, issuer);
    var digest = SHA256.HashData(SignedMessage);
    var other = SHA256.HashData(Encoding.UTF8.GetBytes("another message"));
    foreach (var (key, algorithm) in new[] { (rsa, SignatureAlgorithm.RS256), (ec, SignatureAlgorithm.ES256) })
    {
      Responses.Clear();
      var crypto = Crypto(key.Id, http, observer);
      var signed = await crypto.SignAsync(algorithm, digest);
      Check(Responses.Any(response => response.Method == "GET" && response.Uri.AbsolutePath == key.Id.AbsolutePath
          && response.Status == 403), "GetKey returns 403 for the second principal.");
      Check(signed.KeyId == key.Id.ToString() && signed.Signature.Length > 0, "Sign returns the kid and a value.");
      var valid = await crypto.VerifyAsync(algorithm, digest, signed.Signature);
      var invalid = await crypto.VerifyAsync(algorithm, other, signed.Signature);
      Check(valid.IsValid && !invalid.IsValid, "Verify returns true for the digest and false for another.");
      Check(Responses.Count(response => response.Method == "POST" && response.Uri.AbsolutePath.EndsWith("/verify")
          && response.Status == 200) == 2, "Both verifications go to the service.");
      Check(LocallyVerifies(key, digest, signed.Signature), $"The {algorithm} signature verifies against the returned public key.");
    }
  }

  static async Task test_dotnet_crypto_wrap_and_encrypt(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var key = (await client.CreateRsaKeyAsync(With(new CreateRsaKeyOptions("wrapping-key") { KeySize = 2048 },
        KeyOperation.WrapKey, KeyOperation.UnwrapKey, KeyOperation.Encrypt, KeyOperation.Decrypt))).Value;
    Responses.Clear();
    var crypto = Crypto(key.Id, http, Observer(http, issuer));
    var symmetric = RandomNumberGenerator.GetBytes(32);
    var wrapped = await crypto.WrapKeyAsync(KeyWrapAlgorithm.RsaOaep, symmetric);
    Check(Responses.Any(response => response.Method == "GET" && response.Status == 403), "GetKey returns 403.");
    var unwrapped = await crypto.UnwrapKeyAsync(KeyWrapAlgorithm.RsaOaep, wrapped.EncryptedKey);
    Check(wrapped.KeyId == key.Id.ToString() && wrapped.EncryptedKey.Length == 256
        && wrapped.Algorithm == KeyWrapAlgorithm.RsaOaep && unwrapped.Key.SequenceEqual(symmetric),
        "Wrapping and unwrapping gives back the 32-byte key.");
    var plaintext = Encoding.UTF8.GetBytes("azure-double");
    var encrypted = await crypto.EncryptAsync(EncryptionAlgorithm.RsaOaep, plaintext);
    var decrypted = await crypto.DecryptAsync(EncryptionAlgorithm.RsaOaep, encrypted.Ciphertext);
    Check(encrypted.KeyId == key.Id.ToString() && encrypted.Ciphertext.Length == 256
        && encrypted.Algorithm == EncryptionAlgorithm.RsaOaep && decrypted.Plaintext.SequenceEqual(plaintext),
        "Encrypting and decrypting gives back the plaintext.");
    // Only the vault's {kid}/{operation} requests count, not the second principal's token request.
    var vaultOperations = WrapAndEncryptOperations
        .Select(operation => $"{key.Id.AbsolutePath}/{operation}".ToLowerInvariant()).ToHashSet();
    Check(Responses.Count(response => response.Method == "POST" && response.Status == 200
        && response.Uri.Authority == key.Id.Authority
        && vaultOperations.Contains(response.Uri.AbsolutePath.ToLowerInvariant())) == 4,
        "wrapKey, unwrapKey, encrypt and decrypt each go to the service and return 200.");
  }

  static async Task test_dotnet_import_key_and_sign(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    using var local = RSA.Create(2048);
    var material = new JsonWebKey(local, includePrivateParameters: true, [KeyOperation.Sign, KeyOperation.Verify]);
    var imported = await client.ImportKeyAsync("imported-key", material);
    var publicParameters = local.ExportParameters(false);
    Check(imported.GetRawResponse().Status == 200 && imported.Value.KeyType == KeyType.Rsa
        && imported.Value.Key.N.SequenceEqual(publicParameters.Modulus!)
        && imported.Value.Key.E.SequenceEqual(publicParameters.Exponent!)
        && HoldsNoPrivateKey(imported.Value.Key) && CarriesNoPrivateKey(imported.GetRawResponse())
        && imported.Value.Id.AbsolutePath == $"/keys/imported-key/{imported.Value.Properties.Version}",
        "ImportKey returns the imported public key and no private parameters.");
    var digest = SHA256.HashData(SignedMessage);
    var signed = await Crypto(imported.Value.Id, http, credential).SignAsync(SignatureAlgorithm.RS256, digest);
    var expected = local.SignHash(digest, HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
    Check(signed.Signature.SequenceEqual(expected) && LocallyVerifies(imported.Value, digest, signed.Signature),
        "The vault's RS256 signature is the imported private key's.");
  }

  static async Task test_dotnet_key_soft_delete_lifecycle(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var created = (await client.CreateRsaKeyAsync(new CreateRsaKeyOptions("lifecycle-key"))).Value;
    var recoveryId = new Uri(new Uri(server.Vault), "deletedkeys/lifecycle-key");
    var delete = await client.StartDeleteKeyAsync("lifecycle-key");
    Check(delete.GetRawResponse().Status == 200, "DeleteKey returns 200.");
    var first = (await delete.WaitForCompletionAsync(new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token)).Value;
    Check(first.RecoveryId == recoveryId && first.DeletedOn.HasValue && first.ScheduledPurgeDate > first.DeletedOn,
        "The deleted key has its recoveryId, deletedDate and scheduledPurgeDate.");
    var read = await client.GetDeletedKeyAsync("lifecycle-key");
    Check(read.GetRawResponse().Status == 200 && read.Value.Id == created.Id && read.Value.RecoveryId == recoveryId,
        "Reading the deleted key returns its kid and recoveryId.");
    var recover = await client.StartRecoverDeletedKeyAsync("lifecycle-key");
    Check(recover.GetRawResponse().Status == 200, "RecoverDeletedKey returns 200.");
    var recovered = (await recover.WaitForCompletionAsync(new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token)).Value;
    Check(recovered.Id == created.Id, "The recovered key has the original kid.");
    Check((await client.GetKeyAsync("lifecycle-key")).GetRawResponse().Status == 200, "GetKey returns 200 after recovery.");
    var again = await client.StartDeleteKeyAsync("lifecycle-key");
    var second = (await again.WaitForCompletionAsync(new CancellationTokenSource(TimeSpan.FromSeconds(60)).Token)).Value;
    Check(again.GetRawResponse().Status == 200 && second.DeletedOn >= first.DeletedOn, "Deleting again returns 200 with a deletedDate.");
    Check((await client.PurgeDeletedKeyAsync("lifecycle-key")).Status == 204, "Purge returns 204.");
    await ExpectStatus(() => client.GetDeletedKeyAsync("lifecycle-key"), 404);
    await ExpectStatus(() => client.GetKeyAsync("lifecycle-key"), 404);
  }

  static async Task test_dotnet_key_not_found(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    await ExpectStatus(() => Keys(server, http, credential).GetKeyAsync("missing-key"), 404, "KeyNotFound");
  }

  static async Task test_dotnet_key_forbidden(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var created = (await client.CreateRsaKeyAsync(new CreateRsaKeyOptions("forbidden-key"))).Value;
    ErrorResponses.Clear();
    await ExpectStatus(() => Keys(server, http, Observer(http, issuer)).GetKeyAsync("forbidden-key"), 403);
    Check(ErrorResponses.Any(response => response.Status == 403 && response.Envelope),
        "The 403 carries error.code and error.message.");
    var after = (await client.GetKeyAsync("forbidden-key")).Value;
    Check(after.Id == created.Id && after.Key.N.SequenceEqual(created.Key.N), "The key is unchanged.");
  }

  // The second principal can't read keys, so CryptographyClient doesn't refuse an operation itself and sends both to
  // the service.
  static async Task test_dotnet_key_disabled_and_not_permitted(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var observer = Observer(http, issuer);
    var digest = SHA256.HashData(SignedMessage);
    var disabled = (await client.CreateRsaKeyAsync(With(new CreateRsaKeyOptions("disabled-key") { Enabled = false },
        KeyOperation.Sign, KeyOperation.Verify))).Value;
    var verifyOnly = (await client.CreateRsaKeyAsync(With(new CreateRsaKeyOptions("verify-only-key"),
        KeyOperation.Verify))).Value;
    foreach (var (key, message, cause) in new[]
    {
      (disabled, "Operation sign is not allowed on a disabled key.", "KeyDisabled"),
      (verifyOnly, "Operation sign is not permitted on this key.", "KeyOperationForbidden")
    })
    {
      Responses.Clear();
      try
      {
        await Crypto(key.Id, http, observer).SignAsync(SignatureAlgorithm.RS256, digest);
        throw new InvalidOperationException($"{key.Name} signed.");
      }
      catch (RequestFailedException error)
      {
        var body = JsonNode.Parse(error.GetRawResponse()!.Content.ToString())!["error"]!;
        Check(error.Status == 403 && error.ErrorCode == "Forbidden" && (string?)body["message"] == message
            && (string?)body["innererror"]?["code"] == cause, $"Signing with {key.Name} is refused with {cause}.");
      }
      Check(Responses.Any(response => response.Method == "POST" && response.Status == 403
          && response.Uri.AbsolutePath == $"{key.Id.AbsolutePath}/sign"), "The service refuses the signature.");
    }
    Check((await client.GetKeyAsync("disabled-key")).Value.Properties.Enabled == false, "A disabled key can be read.");
  }

  // Forgets the vault challenges the released client cached, so its next request is the first to the vault, as
  // on a fresh host. ChallengeBasedAuthenticationPolicy keeps them in a static cache by host and port.
  // Each client library has its own copy of the policy, so `client` names the library that forgets.
  static void ForgetChallenges(Type? client = null) =>
    (client ?? typeof(KeyClient)).Assembly.GetTypes().Single(type => type.Name == "ChallengeBasedAuthenticationPolicy")
      .GetMethod("ClearCache", BindingFlags.Static | BindingFlags.NonPublic)!.Invoke(null, null);

  // The vault's keys, and the versions and deleted key of each name the key challenge flows use.
  static readonly string[] KeyState = ["keys", "keys/challenge-key/versions", "deletedkeys/challenge-key",
      "keys/imported-challenge-key/versions", "deletedkeys/imported-challenge-key"];

  // What the vault answers to a read of each of `paths`, each with its status and body, read with `token` through a
  // transport the trace handler doesn't observe.
  static async Task<string> VaultState(HttpClient quiet, Product server, string token, string[] paths)
  {
    var state = new StringBuilder();
    foreach (var path in paths)
    {
      using var request = new HttpRequestMessage(HttpMethod.Get, new Uri(new Uri(server.Vault), $"{path}?api-version=2026-04-01"));
      request.Headers.Authorization = new("Bearer", token);
      using var response = await quiet.SendAsync(request);
      state.AppendLine($"{path} {(int)response.StatusCode} {await response.Content.ReadAsStringAsync()}");
    }
    return state.ToString();
  }

  // Runs each key operation as the first request to the vault, and returns the vault's first two exchanges of each,
  // the probe and the resend, and what the trace handler observed of the probe.
  static async Task<List<(string Operation, (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge) Probe,
      (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge) Resend,
      (Uri Uri, bool HasBody, string Before, string After)? Observed)>> ChallengeFlows(
      Product server, HttpClient http, Authority issuer, ClientSecretCredential credential, Action<string, object?> result)
  {
    await GrantKeys(server, http);
    var client = Keys(server, http, credential);
    var token = (await credential.GetTokenAsync(new TokenRequestContext([$"{VaultAudience(server)}/.default"]))).Token;
    using var quiet = Trust(new Untraced(), server.Root, issuer.Root);
    ProbeObserver = (new Uri(server.Vault).Host, () => VaultState(quiet, server, token, KeyState));
    try { return await RunChallengeFlows(server, http, credential, client, result); }
    finally { ProbeObserver = null; }
  }

  static async Task<List<(string Operation, (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge) Probe,
      (Uri Uri, string Method, bool Authenticated, int Status, string? Challenge) Resend,
      (Uri Uri, bool HasBody, string Before, string After)? Observed)>> RunChallengeFlows(
      Product server, HttpClient http, ClientSecretCredential credential, KeyClient client, Action<string, object?> result)
  {
    using var local = RSA.Create(2048);
    var steps = new (string Operation, Func<Task<object?>> Run)[]
    {
      ("GetKeys", async () => { await foreach (var page in client.GetPropertiesOfKeysAsync().AsPages()) return page.Values.Count; return null; }),
      ("CreateKey", async () => (await client.CreateRsaKeyAsync(With(new CreateRsaKeyOptions("challenge-key"), KeyOperation.Sign, KeyOperation.Verify))).Value),
      ("ImportKey", async () => (await client.ImportKeyAsync("imported-challenge-key", new JsonWebKey(local, true))).Value),
      ("GetKey", async () => (await client.GetKeyAsync("challenge-key")).Value),
      ("GetKeyVersions", async () => { await foreach (var item in client.GetPropertiesOfKeyVersionsAsync("challenge-key")) { } return null; }),
      ("UpdateKey", async () => (await client.UpdateKeyPropertiesAsync(new KeyProperties("challenge-key"))).Value),
      ("DeleteKey", async () => await client.StartDeleteKeyAsync("challenge-key")),
      ("GetDeletedKey", async () => (await client.GetDeletedKeyAsync("challenge-key")).Value),
      ("RecoverDeletedKey", async () => await client.StartRecoverDeletedKeyAsync("challenge-key")),
      ("PurgeDeletedKey", async () =>
      {
        await client.StartDeleteKeyAsync("imported-challenge-key");
        ForgetChallenges();
        Responses.Clear();
        Probes.Clear();
        return await client.PurgeDeletedKeyAsync("imported-challenge-key");
      }),
      ("CryptographyClient", async () =>
      {
        var kid = (await Keys(server, http, credential).CreateRsaKeyAsync(new CreateRsaKeyOptions("crypto-challenge-key"))).Value.Id;
        ForgetChallenges();
        Responses.Clear();
        Probes.Clear();
        var crypto = Crypto(kid, http, credential);
        var signed = await crypto.SignAsync(SignatureAlgorithm.RS256, SHA256.HashData(SignedMessage));
        var verified = await crypto.VerifyAsync(SignatureAlgorithm.RS256, SHA256.HashData(SignedMessage), signed.Signature);
        var wrapped = await crypto.WrapKeyAsync(KeyWrapAlgorithm.RsaOaep, SignedMessage);
        var unwrapped = await crypto.UnwrapKeyAsync(KeyWrapAlgorithm.RsaOaep, wrapped.EncryptedKey);
        var encrypted = await crypto.EncryptAsync(EncryptionAlgorithm.RsaOaep, SignedMessage);
        var decrypted = await crypto.DecryptAsync(EncryptionAlgorithm.RsaOaep, encrypted.Ciphertext);
        return verified.IsValid && unwrapped.Key.SequenceEqual(SignedMessage) && decrypted.Plaintext.SequenceEqual(SignedMessage);
      })
    };
    var host = new Uri(server.Vault).Authority;
    var flows = new List<(string, (Uri, string, bool, int, string?), (Uri, string, bool, int, string?),
        (Uri, bool, string, string)?)>();
    foreach (var (operation, run) in steps)
    {
      ForgetChallenges();
      Responses.Clear();
      Probes.Clear();
      result(operation, await run());
      var exchanges = Responses.Where(response => response.Uri.Authority == host).ToList();
      Check(exchanges.Count >= 2, $"{operation} reaches the vault twice.");
      flows.Add((operation, exchanges[0], exchanges[1], Probes.Count > 0 ? Probes[0] : ((Uri, bool, string, string)?)null));
    }
    return flows;
  }

  static async Task test_dotnet_key_challenge_probe(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    var flows = await ChallengeFlows(server, http, issuer, credential, (_, _) => { });
    foreach (var (operation, probe, resend, observed) in flows)
    {
      Check(observed is { } seen && seen.Uri == probe.Uri && !seen.HasBody,
          $"The first {operation} request arrives without a body.");
      Check(observed is { } state && state.Before == state.After, $"The {operation} probe leaves the vault's state unchanged.");
      Check(!probe.Authenticated && probe.Status == 401 && probe.Challenge is { } challenge
          && challenge.StartsWith("Bearer", StringComparison.OrdinalIgnoreCase)
          && challenge.Contains("authorization=") && challenge.Contains(Authority.Tenant) && challenge.Contains("resource="),
          $"The first {operation} request has no token and gets 401 with the Bearer challenge.");
      Check(resend.Authenticated && resend.Uri == probe.Uri, $"The client accepts the {operation} challenge and resends.");
    }
  }

  static async Task test_dotnet_key_bearer_after_challenge(Product server, HttpClient http, Authority issuer,
      ClientSecretCredential credential)
  {
    var results = new Dictionary<string, object?>();
    var flows = await ChallengeFlows(server, http, issuer, credential, (operation, value) => results[operation] = value);
    foreach (var (operation, _, resend, _) in flows)
      Check(resend.Authenticated && resend.Status is not 401 and not 403, $"The vault accepts the {operation} bearer token.");
    Check(flows.Where(flow => flow.Operation is "CreateKey" or "ImportKey" or "GetKeys" or "CryptographyClient")
        .All(flow => flow.Resend.Status == 200), "CreateKey, ImportKey, GetKeys and the CryptographyClient's GetKey return 200.");
    Check(results["GetKeys"] is 0, "GetKeys returns an empty value on an empty vault.");
    Check(results["CreateKey"] is KeyVaultKey created && created.KeyType == KeyType.Rsa
        && created.Key.KeyOps.ToHashSet().SetEquals([KeyOperation.Sign, KeyOperation.Verify]),
        "The CreateKey resend creates the requested key.");
    Check(results["ImportKey"] is KeyVaultKey, "The ImportKey resend imports the key.");
    Check(results["CryptographyClient"] is true, "The crypto operations succeed after the challenge.");
  }
}
