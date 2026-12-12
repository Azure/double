using System.Reflection;
using System.Text.Json;

static partial class Acceptance
{
  internal static readonly Dictionary<string, string[]> ScenarioTests = new()
  {
    ["tenant-discovery-and-signing-keys"] = ["Program.cs::test_tenant_discovery_and_signing_keys"],
    ["member-web-sign-in"] = ["Web.cs::test_member_web_sign_in"],
    ["guest-resource-tenant-sign-in"] = ["Grants.cs::test_guest_resource_tenant_sign_in"],
    ["public-client-custom-api"] = ["ResourceSelection.cs::test_public_client_custom_api"],
    ["authorization-code-binding-and-single-use"] = ["Grants.cs::test_authorization_code_binding_and_single_use"],
    ["app-only-resource-and-assignment-selection"] = ["Program.cs::test_app_only_resource_and_assignment_selection", "ResourceSelection.cs::test_resource_roles_and_optional_claims"],
    ["confidential-client-authentication-on-each-grant"] = ["ResourceSelection.cs::test_confidential_client_authentication_on_each_grant"],
    ["documented-certificate-assertion"] = ["Certificates.cs::test_documented_certificate_assertion"],
    ["incorrect-client-secret-error"] = ["Program.cs::test_incorrect_client_secret_error"],
    ["certificate-credential-rejection"] = ["Certificates.cs::test_certificate_credential_rejection"],
    ["client-credentials-invalid-scope"] = ["Program.cs::test_client_credentials_invalid_scope"],
    ["refresh-and-client-cache"] = ["Grants.cs::test_refresh_and_client_cache", "Grants.cs::test_refresh_token_binding"],
    ["refresh-token-binding"] = ["Grants.cs::test_refresh_token_binding"],
    ["token-validation-rejects-invalid-input"] = ["Grants.cs::test_token_validation_rejects_invalid_input"],
    ["web-sign-out-callback"] = ["Web.cs::test_web_sign_out_callback"],
    ["instance-discovery-pinned-port-routing"] = ["Program.cs::test_instance_discovery_pinned_port_routing"],
    ["bounded-authority-faults-and-msal-retries"] = ["Program.cs::test_bounded_authority_faults_and_msal_retries"],
    ["metadata-transient-retrieval"] = ["Program.cs::test_metadata_transient_retrieval"],
    ["offline-startup-and-shared-directory-import"] = ["Program.cs::test_offline_startup_and_shared_directory_import"]
  };

  internal static async Task ServeResults()
  {
    string? port = Environment.GetEnvironmentVariable("ACCEPTANCE_RESULTS_PORT");
    if (port == null) return;
    string path = Environment.GetEnvironmentVariable("ACCEPTANCE_RESULTS")
        ?? throw new InvalidOperationException("ACCEPTANCE_RESULTS is required to serve results.");
    string generated = Environment.GetEnvironmentVariable("GENERATED_RESULTS")
        ?? throw new InvalidOperationException("GENERATED_RESULTS is required to serve generated values.");
    var builder = WebApplication.CreateBuilder(Array.Empty<string>());
    builder.Logging.ClearProviders();
    builder.WebHost.UseUrls($"http://127.0.0.1:{int.Parse(port)}");
    await using var application = builder.Build();
    application.MapGet("/results.json", () => Microsoft.AspNetCore.Http.Results.File(path, "application/json"));
    application.MapGet("/generated.jsonl", () => Microsoft.AspNetCore.Http.Results.File(generated, "application/x-ndjson"));
    await application.RunAsync();
  }

  private static string MethodName(string test) => test.Split("::", StringSplitOptions.None)[1];

  private static (MethodInfo[] Methods, string[] Cases) SelectTests(string[] args)
  {
    var available = typeof(Acceptance).GetMethods(BindingFlags.Static | BindingFlags.Public)
        .Where(m => m.Name.StartsWith("test_", StringComparison.Ordinal)).ToDictionary(m => m.Name);
    string[] cases = (Environment.GetEnvironmentVariable("ACCEPTANCE_SCENARIOS") ?? "")
        .Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries);
    if (cases.Length > 0 && args.Length > 0)
      throw new ArgumentException("Choose scenario IDs or test names, not both.");
    if (cases.Any(id => !ScenarioTests.ContainsKey(id)))
      throw new ArgumentException("A scenario ID is unknown or has open validation. Select a locked scenario.");
    string[] names = cases.Length > 0
        ? cases.SelectMany(id => ScenarioTests[id]).Select(MethodName).Distinct().ToArray()
        : args.Length > 0 ? args.Distinct().ToArray() : available.Keys.ToArray();
    if (names.Length == 0 || names.Any(name => !available.ContainsKey(name)))
      throw new ArgumentException("A test is unavailable. Select exact test names from the compiled client variant.");
    if (cases.Length == 0)
      cases = ScenarioTests.Where(pair => pair.Value.Any(test => names.Contains(MethodName(test))))
          .Select(pair => pair.Key).ToArray();
    return (names.Select(name => available[name]).ToArray(), cases);
  }

  private static void WriteResults(string[] cases, Dictionary<string, bool> completed)
  {
    string? path = Environment.GetEnvironmentVariable("ACCEPTANCE_RESULTS");
    if (string.IsNullOrEmpty(path)) return;
    var results = cases.Select(id =>
    {
      var tests = ScenarioTests[id];
      bool complete = tests.All(test => completed.ContainsKey(MethodName(test)));
      bool passed = complete && tests.All(test => completed[MethodName(test)]);
      return new
      {
        id,
        outcome = passed ? "passed" : complete ? "failed" : "error",
        detail = passed ? "Every named released-client test passed."
            : complete ? "A named released-client test failed." : "A named released-client test did not complete.",
        tests = tests.Where(test => completed.ContainsKey(MethodName(test)))
            .Select(test => "tests/acceptance/entra/" + test).ToArray()
      };
    }).ToArray();
    File.WriteAllText(path, JsonSerializer.Serialize(new { cases = results }));
  }
}
