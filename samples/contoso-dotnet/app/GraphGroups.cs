using System.Text.Json;
using Microsoft.Identity.Web;

namespace ContosoExpenses;

/// <summary>
/// Lists the signed-in user's groups from Microsoft Graph, the sample's one backend call. It asks
/// Microsoft.Identity.Web for the user's delegated access token, which sign-in already requested
/// and cached, and sends it to <c>GET /me/memberOf</c> on the Graph listener that
/// <c>Graph:BaseUrl</c> names.
/// </summary>
public sealed class GraphGroups(HttpClient http, ITokenAcquisition tokens, IConfiguration configuration)
{
    public static string[] Scopes(IConfiguration configuration) =>
        (configuration["Graph:Scopes"] ?? "User.Read").Split(' ', StringSplitOptions.RemoveEmptyEntries);

    /// <summary>The display names of the groups the user belongs to, in alphabetical order.</summary>
    public async Task<IReadOnlyList<string>> ListAsync(CancellationToken cancellationToken)
    {
        var token = await tokens.GetAccessTokenForUserAsync(Scopes(configuration));
        using var request = new HttpRequestMessage(HttpMethod.Get, "me/memberOf?$select=displayName");
        request.Headers.Authorization = new("Bearer", token);
        using var response = await http.SendAsync(request, cancellationToken);
        response.EnsureSuccessStatusCode();
        var page = await response.Content.ReadFromJsonAsync<JsonElement>(cancellationToken);
        return page.GetProperty("value").EnumerateArray()
            .Select(group => group.GetProperty("displayName").GetString()!)
            .Order(StringComparer.Ordinal)
            .ToList();
    }
}
