using System.Security.Cryptography;

namespace ContosoExpenses.Tests;

/// <summary>The sample's tenant, filled in for one test: a new password and client secret, and the address the app is served at.</summary>
public static class SampleTenant
{
    public const string Id = "7b758f5a-a47e-487e-96be-587265ab334c";
    public const string Adele = "adele.vance@contoso.example";
    public const string Alex = "alex.wilber@contoso.example";

    /// <summary>A new random secret, for a test password or a client secret.</summary>
    public static string Secret() => Convert.ToHexString(RandomNumberGenerator.GetBytes(16)).ToLowerInvariant();

    /// <summary>
    /// The sample's <c>tenant.json</c> with the test's password and client secret, and the app's
    /// registered address, <c>http://localhost:5000</c>, replaced by where this test serves the app.
    /// </summary>
    public static async Task<string> LoadAsync(string password, string clientSecret, string appAddress) =>
        (await File.ReadAllTextAsync("tenant.json"))
            .Replace("{{USER_PASSWORD}}", password)
            .Replace("{{CLIENT_SECRET}}", clientSecret)
            .Replace("http://localhost:5000", appAddress);
}
