using System.Diagnostics;
using System.Text.Json.Nodes;

static partial class Acceptance
{
  public static async Task test_acceptance_result_reporting()
  {
    string path = Path.Combine(Path.GetTempPath(), Path.GetRandomFileName());
    try
    {
      async Task<(int Exit, JsonArray Cases)> RunChild(string[] methods, string? scenarios = null, bool disconnected = false)
      {
        await File.WriteAllTextAsync(path, "stale result");
        var start = new ProcessStartInfo("dotnet")
        {
          RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false
        };
        start.ArgumentList.Add(typeof(Acceptance).Assembly.Location);
        foreach (string method in methods) start.ArgumentList.Add(method);
        start.Environment["ACCEPTANCE_RESULTS"] = path;
        start.Environment["ACCEPTANCE_SCENARIOS"] = scenarios ?? "";
        if (disconnected) start.Environment["PORTAL_ORIGIN"] = "http://localhost:1";
        using var child = Process.Start(start)!;
        var stdout = child.StandardOutput.ReadToEndAsync();
        var stderr = child.StandardError.ReadToEndAsync();
        using var timeout = new CancellationTokenSource(TimeSpan.FromMinutes(2));
        try { await child.WaitForExitAsync(timeout.Token); }
        finally { if (!child.HasExited) { child.Kill(entireProcessTree: true); await child.WaitForExitAsync(); } }
        await Task.WhenAll(stdout, stderr);
        return (child.ExitCode, JsonNode.Parse(await File.ReadAllTextAsync(path))!["cases"]!.AsArray());
      }

      foreach (var request in new[]
      {
        (new[] { "test_tenant_discovery_and_signing_keys", "test_missing" }, (string?)null),
        (Array.Empty<string>(), "common-and-organizations-issuer-validation"),
        (new[] { "test_tenant_discovery_and_signing_keys" }, "tenant-discovery-and-signing-keys")
      })
      {
        var invalid = await RunChild(request.Item1, request.Item2, disconnected: true);
        Check(invalid.Exit == 2 && invalid.Cases.Count == 0);
      }

      var passed = await RunChild([], "tenant-discovery-and-signing-keys");
      Check(passed.Exit == 0 && passed.Cases.Count == 1);
      Check(passed.Cases[0]!["outcome"]!.GetValue<string>() == "passed");
      Check(passed.Cases[0]!["tests"]![0]!.GetValue<string>()
          == "tests/acceptance/entra/Program.cs::test_tenant_discovery_and_signing_keys");

      var partial = await RunChild(["test_app_only_resource_and_assignment_selection"]);
      Check(partial.Exit == 1 && partial.Cases.Count == 1);
      Check(partial.Cases[0]!["outcome"]!.GetValue<string>() == "error");
      Check(partial.Cases[0]!["tests"]!.AsArray().Count == 1);

      var failed = await RunChild([], "tenant-discovery-and-signing-keys", disconnected: true);
      Check(failed.Exit == 1 && failed.Cases.Count == 1);
      Check(failed.Cases[0]!["outcome"]!.GetValue<string>() == "failed");
    }
    finally { File.Delete(path); }
  }
}
