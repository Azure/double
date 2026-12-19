using System.Reflection;
using System.Diagnostics;
using System.Globalization;
using System.Net;
using System.Text.Json.Nodes;
using Microsoft.Graph.Models;
using Microsoft.Graph.Models.ODataErrors;
using Microsoft.Kiota.Abstractions;
using UCheck = Microsoft.Graph.Users.Item.CheckMemberGroups.CheckMemberGroupsPostRequestBody;
using GCheck = Microsoft.Graph.Groups.Item.CheckMemberGroups.CheckMemberGroupsPostRequestBody;
using OCheck = Microsoft.Graph.DirectoryObjects.Item.CheckMemberGroups.CheckMemberGroupsPostRequestBody;
using UGet = Microsoft.Graph.Users.Item.GetMemberGroups.GetMemberGroupsPostRequestBody;
using GGet = Microsoft.Graph.Groups.Item.GetMemberGroups.GetMemberGroupsPostRequestBody;
using OGet = Microsoft.Graph.DirectoryObjects.Item.GetMemberGroups.GetMemberGroupsPostRequestBody;
using MCheck = Microsoft.Graph.Me.CheckMemberGroups.CheckMemberGroupsPostRequestBody;
using MGet = Microsoft.Graph.Me.GetMemberGroups.GetMemberGroupsPostRequestBody;
using static Fixture;

if (args.Length == 2 && args[0] == "--certificates")
{
  var certificates = Fixture.Certificates(args[1]);
  certificates.Root.Dispose(); certificates.Leaf.Dispose();
  return 0;
}
var results = new List<(string id, string outcome, string detail, string test)>();
var methods = typeof(Scenarios).GetMethods(BindingFlags.Public | BindingFlags.Static)
    .Where(m => m.Name.StartsWith("test_") && (args.Length == 0 || args.Contains(m.Name))).OrderBy(m => Values.Order(m.Name)).ToArray();
Check(methods.Length > 0, "No matching tests");
var failed = 0;
foreach (var method in methods)
{
  Values.Test = method.Name;
  Values.Scenario = method.Name switch
  {
    "test_v1_application_user_read" => "read-directory-resources",
    "test_v1_delegated_profile" => "read-own-profile-over-trusted-https",
    "test_v1_wrong_issuer_rejected" => "reject-invalid-authentication",
    _ => method.Name[5..].Replace('_', '-')
  };
  await using var fixture = new Fixture();
  try
  {
    await fixture.Start();
    await ((Task)method.Invoke(null, [fixture])!).WaitAsync(TimeSpan.FromSeconds(90));
    await Independent.Verify(fixture);
    results.Add((Values.Scenario, "passed", "Released-client test and independent HTTP verification passed", "tests/acceptance/graph/Program.cs::" + method.Name));
    Console.WriteLine("PASS " + method.Name);
  }
  catch (Exception error)
  {
    failed++;
    results.Add((Values.Scenario, "failed", error.GetBaseException().Message, "tests/acceptance/graph/Program.cs::" + method.Name));
    Console.WriteLine("FAIL " + method.Name + ": " + error.GetBaseException().Message);
    foreach (var diagnostic in fixture.Diagnostics) Console.WriteLine(diagnostic);
    Console.WriteLine("Authority requests: " + string.Join(",", fixture.AuthorityRequests));
  }
}
Console.WriteLine($"{methods.Length - failed} passed; {failed} failed");
if (Environment.GetEnvironmentVariable("GRAPH_RESULTS") is string resultPath)
  System.IO.File.WriteAllText(resultPath, System.Text.Json.JsonSerializer.Serialize(new { cases = results.GroupBy(r => r.id).Select(g => new { id = g.Key, outcome = g.All(r => r.outcome == "passed") ? "passed" : "failed", detail = string.Join("; ", g.Select(r => r.detail)), tests = g.Select(r => r.test).ToArray() }) }));
Values.Save();
return failed == 0 ? 0 : 1;

static class Scenarios
{
  public static async Task test_read_directory_resources(Fixture f)
  {
    var users = await f.Graph.Users.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
    var groups = await f.Graph.Groups.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
    SetEqual(users!.Value!.Select(x => x.Id), f.U, f.Guest);
    SetEqual(groups!.Value!.Select(x => x.Id), f.Groups[..3]);
    foreach (var user in users.Value!)
    {
      var read = await f.Graph.Users[user.Id].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
      Check(read!.Id == user.Id && read.DisplayName == user.DisplayName, "User projection differs");
      var obj = await f.Graph.DirectoryObjects[user.Id].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
      Check(obj is User u && u.Id == user.Id && u.DisplayName == user.DisplayName, "User type differs");
    }
    foreach (var group in groups.Value!)
    {
      var read = await f.Graph.Groups[group.Id].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
      Check(read!.Id == group.Id && read.DisplayName == group.DisplayName, "Group projection differs");
      var obj = await f.Graph.DirectoryObjects[group.Id].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
      Check(obj is Group g && g.Id == group.Id && g.DisplayName == group.DisplayName, "Group type differs");
    }
  }

  public static async Task test_lookup_groups(Fixture f)
  {
    f.Group(1)["securityEnabled"] = false;
    await f.Import();
    foreach (var filter in new[] { $"displayName eq '{f.Shared}'",
            $"mailNickname eq '{f.Alias}' or mail eq '{f.Alias}@{f.Domain}'", $"displayName eq '{f.Reader.Replace("'", "''")}'" })
    {
      var result = await f.Graph.Groups.GetAsync(c =>
      {
        f.Auth(c.Headers); c.QueryParameters.Filter = filter;
        c.QueryParameters.Select = ["id", "displayName", "securityEnabled"]; c.QueryParameters.Top = 10;
      });
      var expected = filter.Contains(f.Shared) ? f.Groups[..2] : [f.Groups[2]];
      SetEqual(result!.Value!.Select(x => x.Id), expected);
      foreach (var item in result.Value!)
      {
        var source = f.Document["groups"]!.AsArray().Single(x => x!["id"]!.ToString() == item.Id)!;
        Check(item.DisplayName == source["displayName"]!.ToString()
            && item.SecurityEnabled == source["securityEnabled"]!.GetValue<bool>(), "Group fields differ");
      }
    }
  }

  public static async Task test_lookup_absent_group(Fixture f)
  {
    await f.Read();
    var result = await f.Graph.Groups.GetAsync(c =>
    {
      f.Auth(c.Headers);
      c.QueryParameters.Filter = $"displayName eq '{Values.Name("absent")}' or mailNickname eq '{Values.Name("absent-alias")}'";
      c.QueryParameters.Select = ["id", "securityEnabled"];
    });
    Check(result!.Value!.Count == 0, "Absent lookup returned resources");
  }

  public static async Task test_lookup_member_and_guest_users(Fixture f)
  {
    foreach (var (filter, id, type, principal) in new[]
    {
            ($"userPrincipalName eq '{f.Principal}' or onPremisesUserPrincipalName eq '{f.OnPremises}'",
                f.U, "Member", f.Principal),
            ($"userPrincipalName eq '{f.GuestPrincipal}'",
                f.Guest, "Guest", f.GuestPrincipal)
        })
    {
      var result = await f.Graph.Users.GetAsync(c =>
      {
        f.Auth(c.Headers); c.Headers.Add("ConsistencyLevel", "eventual");
        c.QueryParameters.Filter = filter; c.QueryParameters.Top = 10; c.QueryParameters.Count = true;
        c.QueryParameters.Select = ["id", "userPrincipalName", "onPremisesUserPrincipalName", "userType"];
      });
      SetEqual(result!.Value!.Select(x => x.Id), id);
      var user = result.Value!.Single();
      Check(result.OdataCount == 1 && user.UserType == type && user.UserPrincipalName == principal, "User fields differ");
      if (id == f.U) Check(user.OnPremisesUserPrincipalName == f.OnPremises, "On-premises name differs");
    }
    var guest = await f.Graph.Users[f.GuestPrincipal].GetAsync(c => f.Auth(c.Headers));
    Check(guest!.Id == f.Guest, "Encoded principal lookup differs");
  }

  static async Task Chain(Fixture f, bool third = false)
  {
    f.Members(0, f.U); f.Members(1, f.Groups[0]);
    if (third) f.Members(2, f.Groups[1]);
    await f.Import();
  }

  public static async Task test_read_direct_and_transitive_memberships(Fixture f)
  {
    await Chain(f, true);
    var ud = await f.Graph.Users[f.U].MemberOf.GetAsync(c => f.Auth(c.Headers));
    var ut = await f.Graph.Users[f.U].TransitiveMemberOf.GetAsync(c => f.Auth(c.Headers));
    var gd = await f.Graph.Groups[f.Groups[0]].MemberOf.GetAsync(c => f.Auth(c.Headers));
    var gt = await f.Graph.Groups[f.Groups[0]].TransitiveMemberOf.GetAsync(c => f.Auth(c.Headers));
    SetEqual(ud!.Value!.Select(x => x.Id), f.Groups[0]);
    SetEqual(ut!.Value!.Select(x => x.Id), f.Groups[..3]);
    SetEqual(gd!.Value!.Select(x => x.Id), f.Groups[1]);
    SetEqual(gt!.Value!.Select(x => x.Id), f.Groups[1..3]);
    Check(ud.Value!.Concat(ut.Value!).Concat(gd.Value!).Concat(gt.Value!).All(x => x is Group), "Membership types differ");
  }

  public static async Task test_check_transitive_group_subset(Fixture f)
  {
    await f.Seed(groups: 20); await Chain(f);
    foreach (var ids in new[] { f.Groups[..3], f.Groups })
    {
      var user = await f.Graph.Users[f.U].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(
          new UCheck { GroupIds = [.. ids] }, c => f.Auth(c.Headers));
      SetEqual(user!.Value!, f.Groups[..2]);
      Check(user.AdditionalData.ContainsKey("@odata.context"), "Missing context");
    }
    var obj = await f.Graph.DirectoryObjects[f.U].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(
        new OCheck { GroupIds = [.. f.Groups[..3]] }, c => f.Auth(c.Headers));
    var group = await f.Graph.Groups[f.Groups[0]].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(
        new GCheck { GroupIds = [f.Groups[1], f.Groups[2]] }, c => f.Auth(c.Headers));
    SetEqual(obj!.Value!, f.Groups[..2]); SetEqual(group!.Value!, f.Groups[1]);
    Check(obj.AdditionalData.ContainsKey("@odata.context") && group.AdditionalData.ContainsKey("@odata.context"), "Missing action context");
  }

  public static async Task test_check_no_matching_memberships(Fixture f)
  {
    await f.Read();
    var ids = f.Groups[1..3].ToList();
    var user = await f.Graph.Users[f.U].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(new UCheck { GroupIds = ids }, c => f.Auth(c.Headers));
    var obj = await f.Graph.DirectoryObjects[f.U].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(new OCheck { GroupIds = ids }, c => f.Auth(c.Headers));
    var group = await f.Graph.Groups[f.Groups[0]].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(new GCheck { GroupIds = ids }, c => f.Auth(c.Headers));
    Check(user!.Value!.Count == 0 && obj!.Value!.Count == 0 && group!.Value!.Count == 0, "Nonmember matched");
  }

  public static async Task test_get_transitive_group_ids(Fixture f)
  {
    await Chain(f); f.Members(2, f.U); await f.Import();
    foreach (var security in new[] { false, true })
    {
      var user = await f.Graph.Users[f.U].GetMemberGroups.PostAsGetMemberGroupsPostResponseAsync(new UGet { SecurityEnabledOnly = security }, c => f.Auth(c.Headers));
      var obj = await f.Graph.DirectoryObjects[f.U].GetMemberGroups.PostAsGetMemberGroupsPostResponseAsync(new OGet { SecurityEnabledOnly = security }, c => f.Auth(c.Headers));
      SetEqual(user!.Value!, security ? f.Groups[..2] : f.Groups[..3]);
      SetEqual(obj!.Value!, security ? f.Groups[..2] : f.Groups[..3]);
      Check(user.AdditionalData.ContainsKey("@odata.context") && obj.AdditionalData.ContainsKey("@odata.context"), "Missing action context");
    }
    var group = await f.Graph.Groups[f.Groups[0]].GetMemberGroups.PostAsGetMemberGroupsPostResponseAsync(new GGet { SecurityEnabledOnly = false }, c => f.Auth(c.Headers));
    SetEqual(group!.Value!, f.Groups[1]);
    Check(group.AdditionalData.ContainsKey("@odata.context"), "Missing group action context");
  }

  public static async Task test_read_own_group_memberships(Fixture f)
  {
    await Chain(f);
    foreach (var (oid, expected, direct) in new[] { (f.U, f.Groups[..2], f.Groups[..1]), (f.Guest, Array.Empty<string>(), Array.Empty<string>()) })
    {
      f.Bearer = f.Token(oid: oid);
      var get = await f.Graph.Me.GetMemberGroups.PostAsGetMemberGroupsPostResponseAsync(new MGet { SecurityEnabledOnly = false }, c => f.Auth(c.Headers));
      var check = await f.Graph.Me.CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(new MCheck { GroupIds = [.. f.Groups[..3]] }, c => f.Auth(c.Headers));
      var memberOf = await f.Graph.Me.MemberOf.GetAsync(c => f.Auth(c.Headers));
      SetEqual(get!.Value!, expected); SetEqual(check!.Value!, expected);
      SetEqual(memberOf!.Value!.Select(x => x.Id), direct);
      Check(get.AdditionalData.ContainsKey("@odata.context") && check.AdditionalData.ContainsKey("@odata.context"), "Missing /me action context");
    }
    f.Bearer = f.Token(appOnly: true);
    int? profile = null;
    try { await f.Graph.Me.GetAsync(c => f.Auth(c.Headers)); }
    catch (ApiException error) { profile = error.ResponseStatusCode; }
    Check(profile >= 400, "App-only /me was not rejected");
    foreach (var call in new Func<Task>[] {
        () => f.Graph.Me.GetMemberGroups.PostAsGetMemberGroupsPostResponseAsync(new MGet { SecurityEnabledOnly = false }, c => f.Auth(c.Headers)),
        () => f.Graph.Me.CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(new MCheck { GroupIds = [f.Groups[0]] }, c => f.Auth(c.Headers)),
        () => f.Graph.Me.MemberOf.GetAsync(c => f.Auth(c.Headers)) })
    {
      try { await call(); throw new InvalidOperationException("App-only /me membership succeeded"); }
      catch (ApiException error) { Check(error.ResponseStatusCode == profile, "App-only /me membership refusal differs from /me"); }
    }
  }

  public static async Task test_follow_collection_continuations(Fixture f)
  {
    await f.Seed(5, 5);
    for (var i = 0; i < 5; i++) f.Members(i, i is >= 1 and <= 3 ? [f.U, f.Groups[0]] : [f.U]);
    await f.Import();
    var users = await f.Graph.Users.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Top = 2; });
    Check(users!.Value!.Count <= 2 && users.OdataNextLink != null, "User page size differs");
    var userIds = users!.Value!.Select(x => x.Id).ToList();
    var pages = 1;
    while (users.OdataNextLink != null)
    {
      Check(new Uri(users.OdataNextLink).GetLeftPart(UriPartial.Authority)
          == new Uri(f.Origin).GetLeftPart(UriPartial.Authority), "User continuation origin differs");
      Check(++pages < 10, "Continuation loop");
      users = await f.Graph.Users.WithUrl(users.OdataNextLink).GetAsync(c => f.Auth(c.Headers));
      Check(users!.Value!.Count <= 2, "User continuation page size differs");
      userIds.AddRange(users!.Value!.Select(x => x.Id));
    }
    SetEqual(userIds, f.Document["users"]!.AsArray().Select(x => x!["id"]!.ToString()).ToArray());
    var groups = await f.Graph.Groups.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Top = 2; });
    Check(groups!.Value!.Count <= 2 && groups.OdataNextLink != null, "Group page size differs");
    var groupIds = groups!.Value!.Select(x => x.Id).ToList(); pages = 1;
    while (groups.OdataNextLink != null)
    {
      Check(new Uri(groups.OdataNextLink).GetLeftPart(UriPartial.Authority)
          == new Uri(f.Origin).GetLeftPart(UriPartial.Authority), "Group continuation origin differs");
      Check(++pages < 10, "Continuation loop");
      groups = await f.Graph.Groups.WithUrl(groups.OdataNextLink).GetAsync(c => f.Auth(c.Headers));
      Check(groups!.Value!.Count <= 2, "Group continuation page size differs");
      groupIds.AddRange(groups!.Value!.Select(x => x.Id));
    }
    SetEqual(groupIds, f.Groups[..5]);
    foreach (var target in new[] { f.U, f.Groups[0] })
    {
      var result = target == f.U
          ? await f.Graph.Users[target].TransitiveMemberOf.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Top = 2; })
          : await f.Graph.Groups[target].TransitiveMemberOf.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Top = 2; });
      Check(result!.Value!.Count <= 2 && result.OdataNextLink != null, "Membership page size differs");
      var ids = result!.Value!.Select(x => x.Id).ToList(); pages = 1;
      while (result.OdataNextLink != null)
      {
        Check(new Uri(result.OdataNextLink).GetLeftPart(UriPartial.Authority)
            == new Uri(f.Origin).GetLeftPart(UriPartial.Authority), "Membership continuation origin differs");
        Check(++pages < 10, "Continuation loop");
        result = await new Microsoft.Graph.Users.Item.TransitiveMemberOf.TransitiveMemberOfRequestBuilder(
            result.OdataNextLink, f.Graph.RequestAdapter).GetAsync(c => f.Auth(c.Headers));
        Check(result!.Value!.Count <= 2, "Membership continuation page size differs");
        ids.AddRange(result!.Value!.Select(x => x.Id));
      }
      SetEqual(ids, target == f.U ? f.Groups[..5] : f.Groups[1..4]);
    }
  }

  public static async Task test_read_own_profile_over_trusted_https(Fixture f)
  {
    f.ProbeHost = true;
    foreach (var audience in new[] { "https://graph.microsoft.com", "00000003-0000-0000-c000-000000000000" })
    {
      f.Bearer = f.Token(audience);
      using var response = await f.Application.GetAsync(f.Issuer + "/profile");
      Check(response.IsSuccessStatusCode, "The ASP.NET Core application could not read its profile");
      var user = JsonNode.Parse(await response.Content.ReadAsStringAsync())!;
      Check(user["id"]!.ToString() == f.U && user["displayName"]!.ToString() == f.Before
          && user["userPrincipalName"]!.ToString() == f.Principal, "Profile differs");
    }

    Check(f.AuthorityRequests.Contains($"/{f.Tenant}/v2.0/.well-known/openid-configuration")
        && f.AuthorityRequests.Contains($"/{f.Tenant}/discovery/v2.0/keys"), "Authority HTTP destinations differ");
  }

  public static async Task test_v1_delegated_profile(Fixture f)
  {
    foreach (var audience in new[] { "https://graph.microsoft.com", "https://graph.microsoft.com/",
        "00000003-0000-0000-c000-000000000000" })
    foreach (var clientClaim in new[] { true, false })
    {
      f.Bearer = f.Token(audience, version: "1.0", clientClaim: clientClaim);
      var user = await f.Graph.Me.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "displayName"]; });
      Check(user?.Id == f.U && user.DisplayName == f.Before, "v1 delegated profile differs");
    }
    Check(f.AuthorityRequests.Contains($"/{f.Tenant}/.well-known/openid-configuration")
        && f.AuthorityRequests.Contains($"/{f.Tenant}/discovery/v2.0/keys"), "v1 discovery or signing keys were not requested");
  }

  public static async Task test_v1_application_user_read(Fixture f)
  {
    foreach (var audience in new[] { "https://graph.microsoft.com", "https://graph.microsoft.com/",
        "00000003-0000-0000-c000-000000000000" })
    foreach (var clientClaim in new[] { true, false })
    {
      f.Bearer = f.Token(audience, version: "1.0", appOnly: true, clientClaim: clientClaim);
      var user = await f.Graph.Users[f.U].GetAsync(c => f.Auth(c.Headers));
      Check(user?.Id == f.U, "v1 application read differs");
    }
  }

  public static async Task test_v1_wrong_issuer_rejected(Fixture f)
  {
    f.Bearer = f.Token(version: "1.0", issuer: f.Issuer + "/" + f.Tenant + "/v2.0");
    try
    {
      await f.Graph.Users[f.U].GetAsync(c => f.Auth(c.Headers));
      throw new InvalidOperationException("v1 token with v2 issuer succeeded");
    }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 401 && error.Error?.Code != null
          && error.Error.Message != null && error.Error.InnerError?.RequestId != null
          && error.Error.InnerError.Date == DateTimeOffset.FromUnixTimeSeconds(Now), "v1 issuer rejection differs");
    }
  }

  public static async Task test_reject_invalid_authentication(Fixture f)
  {
    Check((await f.Read()).Id == f.U, "Valid control failed");
    foreach (var token in new[] { null, "malformed", f.Token(badSignature: true),
            f.Token(issuer: "https://wrong.example.test"), f.Token(audience: "wrong"),
            f.Token(exp: Now - 3600), f.Token(nbf: Now + 3600),
            f.Token(oid: Values.Guid("missing-" + Values.Next())), f.Token(tenant: Values.Guid("missing-" + Values.Next())) })
    {
      f.Bearer = token;
      try { await f.Read(); throw new InvalidOperationException("Invalid authentication succeeded"); }
      catch (ODataError error) { Check(error.ResponseStatusCode == 401 && error.Error?.Code != null && error.Error.Message != null, "Authentication error differs"); }
    }
  }

  public static async Task test_read_missing_user_error(Fixture f)
  {
    await f.Read();
    var requestId = Values.Guid("missing-" + Values.Next());
    var absent = Values.Guid("missing-" + Values.Next());
    try
    {
      await f.Graph.Users[absent].GetAsync(c => { f.Auth(c.Headers); c.Headers.Add("client-request-id", requestId); });
      throw new InvalidOperationException("Missing user succeeded");
    }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 404 && error.ResponseHeaders.Count > 0, "Error status or headers missing");
      Check(error.Error?.Code == "Request_ResourceNotFound", $"Missing user answered code {error.Error?.Code}");
      Check(error.Error!.Message == NotFound(absent), "Missing user message differs: " + error.Error.Message);
      var inner = error.Error!.InnerError!;
      Check(inner.ClientRequestId == requestId && inner.RequestId != null && inner.Date != null, "Inner error fields differ");
      Check(inner.Date == DateTimeOffset.FromUnixTimeSeconds(Now), "Error date differs from the controlled service time");
    }
  }

  static string NotFound(string id) =>
      $"Resource '{id}' does not exist or one of its queried reference-property objects are not present.";

  static async Task MissingTarget(string absent, Func<Task> call)
  {
    try { await call(); throw new InvalidOperationException("Missing membership target succeeded"); }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 404 && error.Error?.Code == "Request_ResourceNotFound",
          $"Missing target answered {error.ResponseStatusCode} {error.Error?.Code}");
      Check(error.Error!.Message == NotFound(absent), "Missing target message differs: " + error.Error.Message);
      Check(error.Error.InnerError?.RequestId != null, "Missing target inner error differs");
    }
  }

  public static async Task test_read_missing_membership_target(Fixture f)
  {
    await f.Read();
    var absent = Values.Guid("missing-target");
    await MissingTarget(absent, () => f.Graph.Users[absent].MemberOf.GetAsync(c => f.Auth(c.Headers)));
  }

  public static async Task test_read_default_user_properties(Fixture f)
  {
    var source = f.Document["users"]!.AsArray().Single(x => x!["id"]!.ToString() == f.U)!;
    source["accountEnabled"] = true; source["mailNickname"] = Values.Name("nickname");
    await f.Import();
    Check((await f.Graph.Users[f.U].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "accountEnabled", "userType", "mailNickname"]; }))!
        .MailNickname == source["mailNickname"]!.ToString(), "Non-default properties are not readable with $select");
    var listed = (await f.Graph.Users.GetAsync(c => f.Auth(c.Headers)))!.Value!.Single(x => x.Id == f.U);
    var read = await f.Graph.Users[f.U].GetAsync(c => f.Auth(c.Headers));
    var me = await f.Graph.Me.GetAsync(c => f.Auth(c.Headers));
    foreach (var user in new[] { listed, read!, me! })
    {
      Check(user.Id == f.U && user.DisplayName == source["displayName"]!.ToString()
          && user.UserPrincipalName == source["userPrincipalName"]!.ToString(), "Default properties differ");
      Check(user.AccountEnabled == null && user.UserType == null && user.MailNickname == null,
          "A non-default property was returned without $select");
    }
  }

  public static async Task test_reject_single_user_properties_on_user_list(Fixture f)
  {
    await f.Read();
    try
    {
      await f.Graph.Users.GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["aboutMe"]; });
      throw new InvalidOperationException("Listing users with aboutMe succeeded");
    }
    catch (ODataError error) { Check(error.ResponseStatusCode == 501, $"Listing users with aboutMe answered {error.ResponseStatusCode}"); }
    var single = await f.Graph.Users[f.U].GetAsync(c => { f.Auth(c.Headers); c.QueryParameters.Select = ["aboutMe"]; });
    Check(single!.Id == f.U, "Single-user aboutMe read differs");
  }

  public static async Task test_reject_app_only_own_profile(Fixture f)
  {
    f.Bearer = f.Token(appOnly: true);
    Check((await f.Read()).Id == f.U, "App-only directory read failed");
    try { await f.Graph.Me.GetAsync(c => f.Auth(c.Headers)); throw new InvalidOperationException("App-only me succeeded"); }
    catch (ApiException error) { Check(error.ResponseStatusCode >= 400, "Not rejected"); }
  }

  public static async Task test_app_only_own_profile_exact_error(Fixture f)
  {
    f.Bearer = f.Token(appOnly: true);
    try { await f.Graph.Me.GetAsync(c => f.Auth(c.Headers)); throw new InvalidOperationException("App-only me succeeded"); }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 400 && error.Error?.Code == "BadRequest"
          && error.Error.Message == "/me request is only valid with delegated authentication flow."
          && error.Error.InnerError?.RequestId != null,
          $"App-only /me answered {error.ResponseStatusCode} {error.Error?.Code}: {error.Error?.Message}");
    }
  }

  public static async Task test_injected_throttling_envelope(Fixture f)
  {
    await f.Read(); await f.Fault(1, 10);
    try { await f.Read(); throw new InvalidOperationException("Injected throttle succeeded"); }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 429 && error.Error?.Code == "TooManyRequests", "Throttle differs");
      Check(error.ResponseHeaders.Single(x => x.Key.Equals("Retry-After", StringComparison.OrdinalIgnoreCase)).Value.Single() == "10", "Retry-After differs");
      var inner = error.Error!.InnerError!;
      var wire = JsonNode.Parse(f.Attempts.Last().Body)!["error"]!["innerError"]!;
      var date = DateTimeOffset.Parse(wire["date"]!.GetValue<string>(), CultureInfo.InvariantCulture,
          DateTimeStyles.AssumeUniversal);
      Check(error.Error.Message == "Please retry again later." && inner.RequestId != null
          && wire["request-id"]!.GetValue<string>() == inner.RequestId
          && date == DateTimeOffset.FromUnixTimeSeconds(Now),
          "Throttling message or inner error differs");
    }
    Check((await f.Read()).Id == f.U, "Fault recovery failed");
  }

  public static async Task test_retry_throttling_and_recover(Fixture f)
  {
    await f.Fault(2, 1); f.Graph = f.Client(3); f.Attempts.Clear();
    Check((await f.Read()).Id == f.U, "Retried user differs");
    Check(f.Attempts.Select(x => x.Status).SequenceEqual([429, 429, 200]), "Attempt sequence differs");
    Check(f.Attempts[1].Retry == "1" && f.Attempts[2].Retry == "2", "Retry headers differ");
    for (var i = 1; i < f.Attempts.Count; i++)
      Check(Stopwatch.GetElapsedTime(f.Attempts[i - 1].Completed, f.Attempts[i].Started) >= TimeSpan.FromMilliseconds(900),
          "Retry-After delay was not honored");
  }

  public static async Task test_exhaust_throttling_retries(Fixture f)
  {
    await f.Fault(4, 1); f.Graph = f.Client(3); f.Attempts.Clear();
    try { await f.Read(); throw new InvalidOperationException("Retry exhaustion succeeded"); }
    catch (AggregateException error)
    {
      Check(error.InnerExceptions.Count == 4 && error.InnerExceptions.All(x => x is ApiException a && a.ResponseStatusCode == 429), "Aggregate errors differ");
    }
    Check(f.Attempts.Select(x => x.Status).SequenceEqual([429, 429, 429, 429]), "Retry count differs");
    Check(f.Attempts.Skip(1).Select(x => x.Retry).SequenceEqual(["1", "2", "3"]), "Exhaustion retry headers differ");
    Check((await f.Read()).Id == f.U, "Read after exhaustion failed");
  }

  public static async Task test_reflect_shared_tenant_edits(Fixture f)
  {
    f.Group(0)["displayName"] = f.Before + " Group"; await f.Import();
    Check((await f.Read()).DisplayName == f.Before, "Initial user differs");
    Check((await f.Graph.Groups[f.Groups[0]].GetAsync(c => f.Auth(c.Headers)))!.DisplayName == f.Before + " Group", "Initial group differs");
    f.Document["users"]![0]!["displayName"] = f.After;
    f.Group(0)["displayName"] = f.After + " Group"; f.Members(0, f.U); await f.Import();
    Check((await f.Read()).DisplayName == f.After, "User edit invisible");
    Check((await f.Graph.Groups[f.Groups[0]].GetAsync(c => f.Auth(c.Headers)))!.DisplayName == f.After + " Group", "Group edit invisible");
    for (var pass = 0; pass < 2; pass++)
    {
      var memberships = await f.Graph.Users[f.U].MemberOf.GetAsync(c => f.Auth(c.Headers));
      var subset = await f.Graph.Users[f.U].CheckMemberGroups.PostAsCheckMemberGroupsPostResponseAsync(
          new UCheck { GroupIds = [f.Groups[0]] }, c => f.Auth(c.Headers));
      SetEqual(memberships!.Value!.Select(x => x.Id), pass == 0 ? [f.Groups[0]] : []);
      SetEqual(subset!.Value!, pass == 0 ? [f.Groups[0]] : []);
      f.Members(0); await f.Import();
    }
  }

  static async Task<(string Id, string AppId, string OtherId)> SeedServicePrincipals(Fixture f)
  {
    var (id, appId) = (Values.Guid("sp-self"), Values.Guid("app-self"));
    var (otherId, otherAppId) = (Values.Guid("sp-other"), Values.Guid("app-other"));
    f.Document["servicePrincipals"] = new JsonArray(
        new JsonObject
        {
          ["id"] = id, ["appId"] = appId, ["displayName"] = Values.Name("sp-self-name"),
          ["servicePrincipalType"] = "Application", ["servicePrincipalNames"] = new JsonArray(appId)
        },
        new JsonObject
        {
          ["id"] = otherId, ["appId"] = otherAppId, ["displayName"] = Values.Name("sp-other-name"),
          ["servicePrincipalType"] = "Application", ["servicePrincipalNames"] = new JsonArray(otherAppId)
        });
    await f.Import();
    return (id, appId, otherId);
  }

  static void CheckServicePrincipal(ServicePrincipal? found, Fixture f, string id)
  {
    var source = f.Document["servicePrincipals"]!.AsArray().Single(x => x!["id"]!.ToString() == id)!;
    Check(found?.Id == id && found.AppId == source["appId"]!.ToString()
        && found.DisplayName == source["displayName"]!.ToString(), "Service principal differs");
  }

  public static async Task test_lookup_service_principal_by_name(Fixture f)
  {
    var (id, appId, _) = await SeedServicePrincipals(f);
    f.Bearer = f.Token(appOnly: true);
    var page = await f.Graph.ServicePrincipals.GetAsync(c =>
    {
      f.Auth(c.Headers); c.QueryParameters.Filter = $"servicePrincipalNames/any(c:c eq '{appId}')";
      c.QueryParameters.Select = ["id", "appId", "displayName"];
    });
    SetEqual(page!.Value!.Select(x => x.Id), id);
    CheckServicePrincipal(page.Value!.Single(), f, id);
  }

  public static async Task test_read_service_principal_by_id(Fixture f)
  {
    var (id, _, _) = await SeedServicePrincipals(f);
    f.Bearer = f.Token(appOnly: true);
    CheckServicePrincipal(await f.Graph.ServicePrincipals[id].GetAsync(c =>
    { f.Auth(c.Headers); c.QueryParameters.Select = ["id", "appId", "displayName"]; }), f, id);
  }

  public static async Task test_follow_service_principal_continuations(Fixture f)
  {
    const string name = "paging.tenant.example";
    string[] ids = Enumerable.Range(0, 101).Select(i => Values.Guid($"paging-sp-{i}")).ToArray();
    f.Document["servicePrincipals"] = new JsonArray(ids.Select((id, i) => new JsonObject
    {
      ["id"] = id, ["appId"] = Values.Guid($"paging-app-{i}"),
      ["displayName"] = $"Synthetic service principal {i}",
      ["servicePrincipalNames"] = new JsonArray(name)
    }).ToArray());
    f.Document["servicePrincipals"]!.AsArray().Add(new JsonObject
    {
      ["id"] = Values.Guid("nonmatching-sp"), ["appId"] = Values.Guid("nonmatching-app"),
      ["displayName"] = "Excluded by filter"
    });
    await f.Import();
    f.Bearer = f.Token(appOnly: true);
    foreach (int? top in new int?[] { null, 200 })
    {
      var first = await f.Graph.ServicePrincipals.GetAsync(c =>
      {
        f.Auth(c.Headers); c.Headers.Add("ConsistencyLevel", "eventual");
        c.QueryParameters.Filter = $"servicePrincipalNames/any(c:c eq '{name}')";
        c.QueryParameters.Select = ["id"];
        c.QueryParameters.Top = top;
        c.QueryParameters.Count = true;
      }) ?? throw new InvalidOperationException("Missing first page");
      Check(first.Value?.Count == 100, $"Expected 100 on first page for top={top}; got {first.Value?.Count}");
      Check(first.OdataCount == ids.Length, $"Wrong filtered count: {first.OdataCount}");
      var next = first.OdataNextLink ?? throw new InvalidOperationException("Missing continuation");
      var last = await f.Graph.ServicePrincipals.WithUrl(next).GetAsync(c =>
      { f.Auth(c.Headers); c.Headers.Add("ConsistencyLevel", "eventual"); })
          ?? throw new InvalidOperationException("Missing last page");
      Check(last.Value?.Count == 1 && last.OdataNextLink == null, "Expected a final one-item page");
      Check(first.Value!.Concat(last.Value!).All(sp => sp.Id != null && sp.DisplayName == null),
        "Expected ID projection on both pages");
      SetEqual(first.Value!.Concat(last.Value!).Select(sp => sp.Id), ids);
    }
  }

  public static async Task test_read_service_principal_by_app_id(Fixture f)
  {
    var (id, appId, _) = await SeedServicePrincipals(f);
    f.Bearer = f.Token(appOnly: true);
    CheckServicePrincipal(await f.Graph.ServicePrincipalsWithAppId(appId).GetAsync(c => f.Auth(c.Headers)), f, id);
  }

  public static async Task test_reject_roleless_other_service_principal(Fixture f)
  {
    var (id, appId, otherId) = await SeedServicePrincipals(f);
    f.Bearer = f.Token(appOnly: true, roles: [], oid: id);
    CheckServicePrincipal(await f.Graph.ServicePrincipalsWithAppId(appId).GetAsync(c => f.Auth(c.Headers)), f, id);
    try { await f.Graph.ServicePrincipals[otherId].GetAsync(c => f.Auth(c.Headers)); throw new InvalidOperationException("Roleless read of another service principal succeeded"); }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 403 && error.Error?.Code == "Authorization_RequestDenied"
          && error.Error.Message == "Insufficient privileges to complete the operation."
          && error.Error.InnerError?.RequestId != null,
          $"Roleless read answered {error.ResponseStatusCode} {error.Error?.Code}: {error.Error?.Message}");
    }
  }

  public static async Task test_read_missing_service_principal_app_id(Fixture f)
  {
    await SeedServicePrincipals(f);
    f.Bearer = f.Token(appOnly: true);
    var absent = Values.Guid("app-absent");
    try { await f.Graph.ServicePrincipalsWithAppId(absent).GetAsync(c => f.Auth(c.Headers)); throw new InvalidOperationException("Missing appId read succeeded"); }
    catch (ODataError error)
    {
      Check(error.ResponseStatusCode == 404 && error.Error?.Code == "Request_ResourceNotFound"
          && error.Error.InnerError?.RequestId != null,
          $"Missing appId read answered {error.ResponseStatusCode} {error.Error?.Code}: {error.Error?.Message}");
    }
  }

  public static async Task test_reproduce_request_ids_from_seed(Fixture f)
  {
    await f.Read();
    var observed = new List<string>();
    for (var i = 0; i < 3; i++)
    {
      var absent = Values.Guid("seeded-missing-" + i);
      try { await f.Graph.Users[absent].GetAsync(c => f.Auth(c.Headers)); throw new InvalidOperationException("Missing user succeeded"); }
      catch (ODataError error)
      {
        Check(error.ResponseStatusCode == 404 && error.Error?.Code == "Request_ResourceNotFound", $"Missing user answered {error.ResponseStatusCode} {error.Error?.Code}");
        var header = error.ResponseHeaders.Single(x => x.Key.Equals("request-id", StringComparison.OrdinalIgnoreCase)).Value.Single();
        Check(error.Error?.InnerError?.RequestId == header, $"Header request-id {header} differs from the body's {error.Error?.InnerError?.RequestId}");
        observed.Add(header);
      }
    }
    Check(observed.Distinct().Count() == observed.Count, "Consecutive errors share a request-id: " + string.Join(",", observed));
    var position = Enumerable.Range(0, 4096).FirstOrDefault(p => SeededRequestId(RequestSeed, (ulong)p) == observed[0], -1);
    Check(position >= 0, $"Request-id {observed[0]} isn't in the sequence for seed {RequestSeed}");
    for (var k = 1; k < observed.Count; k++)
      Check(observed[k] == SeededRequestId(RequestSeed, (ulong)(position + k)),
          $"Request-id {observed[k]} isn't the seed's next identifier after {observed[k - 1]}");
  }

  /// The request identifier Azure Double draws at `position` for `seed`: SplitMix64 from seed + position,
  /// two values as a version 4 GUID, written as 32 lowercase hexadecimal digits.
  static string SeededRequestId(ulong seed, ulong position)
  {
    unchecked
    {
      var state = seed + position;
      ulong Next()
      {
        state += 0x9e3779b97f4a7c15UL;
        var value = state;
        value = (value ^ (value >> 30)) * 0xbf58476d1ce4e5b9UL;
        value = (value ^ (value >> 27)) * 0x94d049bb133111ebUL;
        return value ^ (value >> 31);
      }
      var high = (Next() & ~0xf000UL) | 0x4000UL;
      var low = (Next() & ~0xc000000000000000UL) | 0x8000000000000000UL;
      return high.ToString("x16") + low.ToString("x16");
    }
  }
}
