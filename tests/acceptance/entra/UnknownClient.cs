using System.Net;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure.Core;
using Azure.Identity;
using Microsoft.Identity.Client;

static partial class Acceptance
{
  /// <summary>
  /// A client_id no application in the tenant carries is AADSTS700016,
  /// <c>unauthorized_client</c>, per the Microsoft Entra error code reference, and MSAL.NET and
  /// Azure.Identity surface that error rather than a credential error.
  /// </summary>
  public static async Task test_unknown_client_application_error()
  {
    string unknown = Guid.NewGuid().ToString();
    using var response = await Http.PostAsync($"{Authority}/oauth2/v2.0/token",
        new FormUrlEncodedContent(new Dictionary<string, string>
        {
          ["grant_type"] = "client_credentials",
          ["client_id"] = unknown,
          ["client_secret"] = Secret,
          ["scope"] = DefaultScope
        }));
    Check(response.StatusCode == HttpStatusCode.BadRequest);
    var error = JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
    Check(error["error"]!.GetValue<string>() == "unauthorized_client");
    Check(error["error_codes"]!.AsArray().Any(code => code!.GetValue<int>() == 700016));
    Check(error["error_description"]!.GetValue<string>().Contains("The application wasn't found in the directory/tenant."));
    foreach (var field in new[] { "timestamp", "trace_id", "correlation_id" })
      Check(!string.IsNullOrEmpty(error[field]!.GetValue<string>()));
    Check(error["access_token"] == null);

    var application = ConfidentialClientApplicationBuilder.Create(unknown).WithAuthority(Authority)
        .WithClientSecret(Secret).Build();
    MsalServiceException? refused = null;
    try { await application.AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync(); }
    catch (MsalServiceException exception) { refused = exception; }
    Check(refused != null && refused.GetType() == typeof(MsalServiceException));
    Check(refused!.StatusCode == 400 && refused.ErrorCode == "unauthorized_client");
    using (var body = JsonDocument.Parse(refused.ResponseBody))
      Check(body.RootElement.GetProperty("error_codes").EnumerateArray().Any(v => v.GetInt32() == 700016));

    var credential = new ClientSecretCredential(Tenant, unknown, Secret, new ClientSecretCredentialOptions { AuthorityHost = new Uri(Origin) });
    AuthenticationFailedException? failed = null;
    try { await credential.GetTokenAsync(new TokenRequestContext(new[] { DefaultScope })); }
    catch (AuthenticationFailedException exception) { failed = exception; }
    Check(failed?.InnerException is MsalServiceException { ErrorCode: "unauthorized_client", StatusCode: 400 });

    var registered = await Confidential().AcquireTokenForClient(new[] { DefaultScope }).ExecuteAsync();
    await Validate(registered.AccessToken, Resource);
  }
}
