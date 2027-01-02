using System.Net;
using System.Net.Http.Json;
using System.Net.Sockets;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.Dns;
using Azure.ResourceManager.Dns.Models;
using Azure.ResourceManager.Resources;
using Azure.ResourceManager.Resources.Models;
using Microsoft.Azure.Management.Dns;
using Microsoft.Rest;
using Microsoft.Rest.TransientFaultHandling;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Action>
{
    ["dns-zone-create-read"] = test_dns_zone_create_read,
    ["dns-zone-apex-records"] = test_dns_zone_apex_records,
    ["dns-zone-list"] = test_dns_zone_list,
    ["dns-zone-replace-tags"] = test_dns_zone_replace_tags,
    ["dns-zone-update-tags"] = test_dns_zone_update_tags,
    ["dns-zone-delete"] = test_dns_zone_delete,
    ["dns-record-sets-create-read"] = test_dns_record_sets_create_read,
    ["dns-record-sets-caa-ptr-srv"] = test_dns_record_sets_caa_ptr_srv,
    ["dns-record-sets-delegation"] = test_dns_record_sets_delegation,
    ["dns-zone-ns-update"] = test_dns_zone_ns_update,
    ["dns-zone-soa-update"] = test_dns_zone_soa_update,
    ["dns-record-sets-list"] = test_dns_record_sets_list,
    ["dns-record-sets-list-all"] = test_dns_record_sets_list_all,
    ["dns-lists-paged"] = test_dns_lists_paged,
    ["dns-record-set-if-match-update"] = test_dns_record_set_if_match_update,
    ["dns-record-set-if-none-match-create"] = test_dns_record_set_if_none_match_create,
    ["dns-record-set-if-match-stale"] = test_dns_record_set_if_match_stale,
    ["dns-record-set-if-none-match-conflict"] = test_dns_record_set_if_none_match_conflict,
    ["dns-record-set-delete"] = test_dns_record_set_delete,
    ["dns-record-set-alias"] = test_dns_record_set_alias,
    ["dns-record-set-alias-clear"] = test_dns_record_set_alias_clear,
    ["dns-record-set-alias-target-delete"] = test_dns_record_set_alias_target_delete,
    ["dns-record-set-alias-references"] = test_dns_record_set_alias_references,
    ["dns-record-set-cname-empty"] = test_dns_record_set_cname_empty,
};
if (args is ["--results", var results])
{
    var cases = tests.Select(test =>
    {
        Exchanges.Seen.Clear();
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released client matched the expected result.");
        }
        catch (RequestFailedException error)
        {
            var detail = error.Status == 0
                ? "The SDK received no HTTP response."
                : $"Unexpected SDK status {error.Status}, code {error.ErrorCode}.";
            return Result(test.Key, "failed", detail);
        }
        catch (ScenarioFailure error)
        {
            return Result(test.Key, "failed", error.Message);
        }
        catch (Exception error)
        {
            return Result(test.Key, "failed", error.GetType().Name);
        }
    }).ToArray();
    File.WriteAllText(results, JsonSerializer.Serialize(new { cases }));
    return 0;
}
// An unhandled exception leaves the process running in the driver image, so a failing test reports
// its exception and exits with status 1.
try
{
    tests.Single(test => TestName(test.Key) == args.Single()).Value();
}
catch (Exception error)
{
    Console.Error.WriteLine(error);
    return 1;
}
return 0;

static string TestName(string id) => "test_" + id.Replace('-', '_');

static object Result(string id, string outcome, string detail) => new
{
    id,
    outcome,
    detail,
    tests = new[] { $"tests/acceptance/dns/Program.cs::{TestName(id)}" },
};

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
}

// Checks that the action fails with the status and error code the released client reads.
static void Reject(Action action, int status, string code)
{
    try { action(); }
    catch (RequestFailedException error) when (error.Status == status && error.ErrorCode == code)
    {
        return;
    }
    throw new ScenarioFailure($"The SDK did not reject the request with {status} {code}.");
}

// A zone name no other test uses.
static string ZoneName(string test) => $"{test}-{Guid.NewGuid().ToString("N")[..12]}.example";

static DnsZoneCollection Zones() =>
    Setup.Arm.GetResourceGroupResource(
        ResourceGroupResource.CreateResourceIdentifier(Setup.Subscription, Setup.Group)).GetDnsZones();

static (DnsZoneResource Zone, Response Raw) CreateZone(string name)
{
    var created = Zones().CreateOrUpdate(WaitUntil.Completed, name, new DnsZoneData(new AzureLocation("global")));
    return (created.Value, created.GetRawResponse());
}

static void CheckZone(DnsZoneData data, string name)
{
    Check(data.Name == name, $"The zone's name is {name}.");
    Check(data.Location.Name == "global", "The zone's location is global.");
    Check(data.ZoneType == DnsZoneType.Public, "The zone is public.");
    Check(data.MaxNumberOfRecords == 10000, "The zone takes 10000 record sets.");
    Check(data.NameServers.Count > 0 && data.NameServers.All(server => server.EndsWith('.')),
        "The zone has name servers, each ending in a dot.");
    Check(data.Id == DnsZoneResource.CreateResourceIdentifier(Setup.Subscription, Setup.Group, name),
        "The zone's ID is in the subscription and resource group.");
}

static void test_dns_zone_create_read()
{
    var name = ZoneName("create-read");
    var (zone, raw) = CreateZone(name);
    Check(raw.Status == 201, $"The PUT answers 201, not {raw.Status}.");
    Check(zone.Data.ETag is { } etag && etag.ToString().Length > 0, "The created zone has an ETag.");
    CheckZone(zone.Data, name);
    Check(zone.Data.NumberOfRecords == 2, "A new zone holds 2 record sets.");
    var read = zone.Get();
    Check(read.GetRawResponse().Status == 200, "The GET answers 200.");
    CheckZone(read.Value.Data, name);
    Check(read.Value.Data.NumberOfRecords == 2, "The read zone holds 2 record sets.");
    Check(read.Value.Data.NameServers.SequenceEqual(zone.Data.NameServers),
        "The GET returns the name servers the PUT returned.");
}

static void test_dns_zone_apex_records()
{
    var name = ZoneName("apex");
    var (zone, _) = CreateZone(name);
    var servers = zone.Data.NameServers;
    var ns = zone.GetDnsNSRecord("@");
    Check(ns.GetRawResponse().Status == 200 && ns.Value.Data.ETag is { } nsTag && nsTag.ToString().Length > 0,
        "The NS GET answers 200 with an ETag.");
    var nsData = ns.Value.Data;
    Check(nsData.Id == RecordSetId(name, "NS", "@"), "The NS record set's ID is in the zone.");
    Check(nsData.Name == "@" && nsData.TtlInSeconds == 172800, "The apex NS record set is @ with TTL 172800.");
    Check(nsData.DnsNSRecords.Select(record => record.DnsNSDomainName).ToHashSet().SetEquals(servers),
        "The NS records name the zone's name servers.");
    var soa = zone.GetDnsSoaRecord("@");
    Check(soa.GetRawResponse().Status == 200 && soa.Value.Data.ETag is { } soaTag && soaTag.ToString().Length > 0,
        "The SOA GET answers 200 with an ETag.");
    var soaData = soa.Value.Data;
    var record = soaData.DnsSoaRecord;
    Check(soaData.Id == RecordSetId(name, "SOA", "@"), "The SOA record set's ID is in the zone.");
    Check(soaData.Name == "@" && soaData.TtlInSeconds == 3600, "The apex SOA record set is @ with TTL 3600.");
    Check(record.Host == servers[0], "The SOA host is the zone's first name server.");
    Check(record.Email == "azuredns-hostmaster.microsoft.com" && record.SerialNumber == 1 &&
        record.RefreshTimeInSeconds == 3600 && record.RetryTimeInSeconds == 300 &&
        record.ExpireTimeInSeconds == 2419200 && record.MinimumTtlInSeconds == 300,
        "The SOA record's email, serial number and timers.");
}

static void test_dns_zone_list()
{
    var name = ZoneName("list");
    var (zone, _) = CreateZone(name);
    var id = zone.Data.Id;
    var inGroup = Zones().GetAll().SingleOrDefault(item => item.Data.Id == id);
    Check(inGroup != null, "The resource group's zones include the zone.");
    var inSubscription = Setup.Arm
        .GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Setup.Subscription))
        .GetDnsZones().SingleOrDefault(item => item.Data.Id == id);
    Check(inSubscription != null, "The subscription's zones include the zone.");
    foreach (var listed in new[] { inGroup!.Data, inSubscription!.Data })
    {
        Check(listed.Name == name && listed.Location.Name == "global", "A listed zone's name and location.");
        Check(listed.NameServers.SequenceEqual(zone.Data.NameServers), "A listed zone's name servers.");
        Check(listed.NumberOfRecords == 2, "A listed zone's record set count.");
    }
}

static void test_dns_zone_replace_tags()
{
    var name = ZoneName("tags");
    var first = new DnsZoneData(new AzureLocation("global"));
    first.Tags.Add("tag1", "value1");
    first.Tags.Add("old", "gone");
    var created = Zones().CreateOrUpdate(WaitUntil.Completed, name, first);
    Check(created.GetRawResponse().Status == 201, "The first PUT answers 201.");
    CheckTags(created.Value.Data, ("tag1", "value1"), ("old", "gone"));
    var read = Zones().Get(name).Value;
    CheckTags(read.Data, ("tag1", "value1"), ("old", "gone"));
    Check(read.Data.ETag == created.Value.Data.ETag, "The GET returns the ETag the first PUT returned.");
    var txt = new DnsTxtRecordData { TtlInSeconds = 3600 };
    var one = new DnsTxtRecordInfo();
    one.Values.Add("kept");
    txt.DnsTxtRecords.Add(one);
    read.GetDnsTxtRecords().CreateOrUpdate(WaitUntil.Completed, "txt", txt);

    var second = new DnsZoneData(new AzureLocation("global"));
    second.Tags.Add("tag2", "value2");
    second.Tags.Add("tag1", "value1");
    var replaced = Zones().CreateOrUpdate(WaitUntil.Completed, name, second);
    Check(replaced.GetRawResponse().Status == 200, "The second PUT answers 200.");
    var after = Zones().Get(name).Value;
    foreach (var data in new[] { replaced.Value.Data, after.Data })
    {
        CheckZone(data, name);
        CheckTags(data, ("tag1", "value1"), ("tag2", "value2"));
        Check(data.ETag is { } tag && tag != created.Value.Data.ETag, "The replaced zone has a new ETag.");
        Check(data.NumberOfRecords == 3, "The replaced zone keeps its 3 record sets.");
        Check(data.NameServers.SequenceEqual(created.Value.Data.NameServers), "The replaced zone keeps its name servers.");
    }
    Check(after.GetDnsTxtRecord("txt").Value.Data.DnsTxtRecords.Single().Values.SequenceEqual(["kept"]),
        "The replaced zone keeps its TXT record set.");
}

static void test_dns_zone_update_tags()
{
    var name = ZoneName("update-tags");
    var data = new DnsZoneData(new AzureLocation("global"));
    data.Tags.Add("old", "gone");
    var created = Zones().CreateOrUpdate(WaitUntil.Completed, name, data).Value;
    var patch = new DnsZonePatch();
    patch.Tags.Add("tag1", "value1");
    patch.Tags.Add("tag2", "value2");
    var updated = created.Update(patch, created.Data.ETag);
    Check(updated.GetRawResponse().Status == 200, "The PATCH answers 200.");
    Check(Exchanges.Seen.Any(exchange => exchange.Method == "PATCH"), "The client sends a PATCH.");
    foreach (var after in new[] { updated.Value.Data, Zones().Get(name).Value.Data })
    {
        CheckZone(after, name);
        CheckTags(after, ("tag1", "value1"), ("tag2", "value2"));
        Check(after.ETag is { } tag && tag != created.Data.ETag, "The updated zone has a new ETag.");
        Check(after.NumberOfRecords == 2, "The updated zone keeps its record sets.");
    }
}

static void CheckTags(DnsZoneData data, params (string Key, string Value)[] expected) =>
    Check(data.Tags.Count == expected.Length &&
        expected.All(tag => data.Tags.TryGetValue(tag.Key, out var value) && value == tag.Value),
        "The zone has the tags of the last write and no others.");

static void test_dns_zone_delete()
{
    var name = ZoneName("delete");
    var (zone, _) = CreateZone(name);
    Exchanges.Seen.Clear();
    zone.Delete(WaitUntil.Completed);
    var deleted = Exchanges.Seen.FirstOrDefault(exchange => exchange.Method == "DELETE");
    Check(deleted != null && deleted.Status == 202, "The DELETE answers 202.");
    Check(deleted!.Headers.ContainsKey("Azure-AsyncOperation") && deleted.Headers.ContainsKey("Location") &&
        deleted.Headers.ContainsKey("Retry-After"),
        "The DELETE answer has Azure-AsyncOperation, Location and Retry-After headers.");
    var status = deleted.Headers["Azure-AsyncOperation"];
    var polls = Exchanges.Seen.Where(exchange => exchange.Method == "GET" && exchange.Uri == status).ToArray();
    Check(polls.Length > 0 && polls.All(poll => poll.Status == 200), "Each poll answers 200.");
    Check(polls.All(poll => poll.Body is "InProgress" or "Succeeded") && polls[^1].Body == "Succeeded",
        "The polls end in Succeeded.");
    Reject(() => Zones().Get(name), 404, "NotFound");
}

static void test_dns_record_sets_create_read()
{
    var name = ZoneName("records");
    var (zone, _) = CreateZone(name);
    CreateRecordSets(zone, name, check: true);
}

// The record sets CreateRecordSets creates, by type and name, each with its records as text.
static Dictionary<string, string[]> SentRecords(string zoneName) => new()
{
    ["A www"] = ["192.0.2.1", "192.0.2.2"],
    ["AAAA www"] = ["2001:db8::1", "2001:db8::2"],
    ["CNAME alias"] = [$"www.{zoneName}"],
    ["MX @"] = [$"10 mail1.{zoneName}", $"20 mail2.{zoneName}"],
    ["TXT txt"] = ["first", "second"],
};

static RecordSet ReadA(DnsARecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsARecords.Select(record => record.IPv4Address.ToString()).ToArray());
static RecordSet ReadAaaa(DnsAaaaRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsAaaaRecords.Select(record => record.IPv6Address.ToString()).ToArray());
static RecordSet ReadCname(DnsCnameRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.Cname is { } cname ? [cname] : []);
static RecordSet ReadMx(DnsMXRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsMXRecords.Select(record => $"{record.Preference} {record.Exchange}").ToArray());
static RecordSet ReadTxt(DnsTxtRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsTxtRecords.Select(record => string.Join(",", record.Values)).ToArray());

// A listed record set of any type, with the records of its type as text.
static RecordSet ReadListed(DnsRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.ResourceType.GetLastType() switch
    {
        "A" => data.DnsARecords.Select(record => record.IPv4Address.ToString()).ToArray(),
        "AAAA" => data.DnsAaaaRecords.Select(record => record.IPv6Address.ToString()).ToArray(),
        "CNAME" => data.Cname is { } cname ? [cname] : [],
        "MX" => data.DnsMXRecords.Select(record => $"{record.Preference} {record.Exchange}").ToArray(),
        "TXT" => data.DnsTxtRecords.Select(record => string.Join(",", record.Values)).ToArray(),
        _ => [],
    });

// The ID of a record set of `type` named `name`, in the zone `zoneName` of the test's resource group.
static ResourceIdentifier RecordSetId(string zoneName, string type, string name) => new(
    $"{DnsZoneResource.CreateResourceIdentifier(Setup.Subscription, Setup.Group, zoneName)}/{type}/{name}");

// Checks a record set's ID, name, fqdn, TTL 3600 and records against what CreateRecordSets sent for
// `key`, its type and name; record arrays compare as sets.
static void CheckSent(RecordSet set, string key, string zoneName, string what)
{
    var (type, name) = (key.Split(' ')[0], key.Split(' ')[1]);
    var id = RecordSetId(zoneName, type, name);
    Check(set.Id == id, $"{what} {key} has the ID {id}, not {set.Id}.");
    Check(set.Name == name, $"{what} {key} has the name {name}, not {set.Name}.");
    var fqdn = name == "@" ? $"{zoneName}." : $"{name}.{zoneName}.";
    Check(set.Fqdn == fqdn, $"{what} {key} has the fqdn {fqdn}, not {set.Fqdn}.");
    Check(set.Ttl == 3600, $"{what} {key} has the TTL 3600, not {set.Ttl}.");
    Check(set.Records.ToHashSet().SetEquals(SentRecords(zoneName)[key]),
        $"{what} {key} has the records as sent, not {string.Join(", ", set.Records)}.");
}

// Creates A www, AAAA www, CNAME alias, MX @ and TXT txt with TTL 3600. With `check`, checks each
// answer and the read that follows it.
static void CreateRecordSets(DnsZoneResource zone, string zoneName, bool check)
{
    var a = new DnsARecordData { TtlInSeconds = 3600 };
    a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.1") });
    a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.2") });
    var aSet = zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, "www", a);

    var aaaa = new DnsAaaaRecordData { TtlInSeconds = 3600 };
    aaaa.DnsAaaaRecords.Add(new DnsAaaaRecordInfo { IPv6Address = IPAddress.Parse("2001:db8::1") });
    aaaa.DnsAaaaRecords.Add(new DnsAaaaRecordInfo { IPv6Address = IPAddress.Parse("2001:db8::2") });
    var aaaaSet = zone.GetDnsAaaaRecords().CreateOrUpdate(WaitUntil.Completed, "www", aaaa);

    var cname = new DnsCnameRecordData { TtlInSeconds = 3600, Cname = $"www.{zoneName}" };
    var cnameSet = zone.GetDnsCnameRecords().CreateOrUpdate(WaitUntil.Completed, "alias", cname);

    var mx = new DnsMXRecordData { TtlInSeconds = 3600 };
    mx.DnsMXRecords.Add(new DnsMXRecordInfo { Preference = 10, Exchange = $"mail1.{zoneName}" });
    mx.DnsMXRecords.Add(new DnsMXRecordInfo { Preference = 20, Exchange = $"mail2.{zoneName}" });
    var mxSet = zone.GetDnsMXRecords().CreateOrUpdate(WaitUntil.Completed, "@", mx);

    var txt = new DnsTxtRecordData { TtlInSeconds = 3600 };
    var first = new DnsTxtRecordInfo();
    first.Values.Add("first");
    var second = new DnsTxtRecordInfo();
    second.Values.Add("second");
    txt.DnsTxtRecords.Add(first);
    txt.DnsTxtRecords.Add(second);
    var txtSet = zone.GetDnsTxtRecords().CreateOrUpdate(WaitUntil.Completed, "txt", txt);

    if (!check) return;
    CheckCreated("A www", aSet.GetRawResponse(), ReadA(aSet.Value.Data), zoneName, () =>
    {
        var read = zone.GetDnsARecord("www");
        return (read.GetRawResponse(), ReadA(read.Value.Data));
    });
    CheckCreated("AAAA www", aaaaSet.GetRawResponse(), ReadAaaa(aaaaSet.Value.Data), zoneName, () =>
    {
        var read = zone.GetDnsAaaaRecord("www");
        return (read.GetRawResponse(), ReadAaaa(read.Value.Data));
    });
    CheckCreated("CNAME alias", cnameSet.GetRawResponse(), ReadCname(cnameSet.Value.Data), zoneName, () =>
    {
        var read = zone.GetDnsCnameRecord("alias");
        return (read.GetRawResponse(), ReadCname(read.Value.Data));
    });
    CheckCreated("MX @", mxSet.GetRawResponse(), ReadMx(mxSet.Value.Data), zoneName, () =>
    {
        var read = zone.GetDnsMXRecord("@");
        return (read.GetRawResponse(), ReadMx(read.Value.Data));
    });
    CheckCreated("TXT txt", txtSet.GetRawResponse(), ReadTxt(txtSet.Value.Data), zoneName, () =>
    {
        var read = zone.GetDnsTxtRecord("txt");
        return (read.GetRawResponse(), ReadTxt(read.Value.Data));
    });
}

// Checks that a record set's PUT answered 201 with an ETag and the record set as sent, and that
// the GET `get` sends answers 200 with the same name, fqdn, TTL, records and ETag.
static void CheckCreated(string key, Response put, RecordSet created, string zoneName, Func<(Response, RecordSet)> get)
{
    Check(put.Status == 201, $"The PUT of {key} answers 201, not {put.Status}.");
    Check(created.ETag is { } tag && tag.ToString().Length > 0, $"The PUT of {key} returns an ETag.");
    CheckSent(created, key, zoneName, "The PUT of");
    var (raw, read) = get();
    Check(raw.Status == 200, $"The GET of {key} answers 200, not {raw.Status}.");
    CheckSent(read, key, zoneName, "The GET of");
    Check(read.ETag == created.ETag, $"The GET of {key} returns the ETag its PUT returned.");
}

// Checks that a record set's write answered `status` with the ID, name, fqdn, TTL and records sent,
// and that the GET `get` sends returns the same record set with the same ETag.
static void CheckWritten(int status, string type, int ttl, string[] records, string zoneName, Response write,
    RecordSet written, Func<(Response, RecordSet)> get)
{
    Check(write.Status == status, $"The write of {type} answers {status}, not {write.Status}.");
    Check(written.ETag is { } tag && tag.ToString().Length > 0, $"The write of {type} returns an ETag.");
    var (raw, read) = get();
    Check(raw.Status == 200, $"The GET of {type} answers 200, not {raw.Status}.");
    Check(read.ETag == written.ETag, $"The GET of {type} returns the same ETag as the write.");
    foreach (var set in new[] { written, read })
    {
        Check(set.Id == RecordSetId(zoneName, type, set.Name), $"The {type} record set has its ID, not {set.Id}.");
        Check(set.Fqdn == (set.Name == "@" ? $"{zoneName}." : $"{set.Name}.{zoneName}."),
            $"The {type} record set has its fqdn, not {set.Fqdn}.");
        Check(set.Ttl == ttl, $"The {type} record set has the TTL {ttl}, not {set.Ttl}.");
        Check(set.Records.Order().SequenceEqual(records.Order()),
            $"The {type} record set has the records as sent, not {string.Join(", ", set.Records)}.");
    }
}

static RecordSet ReadCaa(DnsCaaRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsCaaRecords.Select(record => $"{record.Flags} {record.Tag} {record.Value}").ToArray());
static RecordSet ReadNS(DnsNSRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsNSRecords.Select(record => record.DnsNSDomainName).ToArray());
static RecordSet ReadPtr(DnsPtrRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsPtrRecords.Select(record => record.DnsPtrDomainName).ToArray());
static RecordSet ReadSoa(DnsSoaRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    [SoaText(data.DnsSoaRecord)]);
static RecordSet ReadSrv(DnsSrvRecordData data) => new(data.Id, data.Name, data.Fqdn, data.TtlInSeconds, data.ETag,
    data.DnsSrvRecords.Select(record => $"{record.Priority} {record.Weight} {record.Port} {record.Target}").ToArray());

static string SoaText(DnsSoaRecordInfo record) =>
    $"{record.Host} {record.Email} {record.SerialNumber} {record.RefreshTimeInSeconds} " +
    $"{record.RetryTimeInSeconds} {record.ExpireTimeInSeconds} {record.MinimumTtlInSeconds}";

static void test_dns_record_sets_caa_ptr_srv()
{
    var name = ZoneName("caa-ptr-srv");
    var (zone, _) = CreateZone(name);

    var caa = new DnsCaaRecordData { TtlInSeconds = 3600 };
    caa.DnsCaaRecords.Add(new DnsCaaRecordInfo { Flags = 0, Tag = "issue", Value = $"ca1.{name}" });
    caa.DnsCaaRecords.Add(new DnsCaaRecordInfo { Flags = 1, Tag = "issuewild", Value = $"ca2.{name}" });
    var caaSet = zone.GetDnsCaaRecords().CreateOrUpdate(WaitUntil.Completed, "@", caa);
    CheckWritten(201, "CAA", 3600, [$"0 issue ca1.{name}", $"1 issuewild ca2.{name}"], name,
        caaSet.GetRawResponse(), ReadCaa(caaSet.Value.Data), () =>
        {
            var read = zone.GetDnsCaaRecord("@");
            return (read.GetRawResponse(), ReadCaa(read.Value.Data));
        });

    var ptr = new DnsPtrRecordData { TtlInSeconds = 3600 };
    ptr.DnsPtrRecords.Add(new DnsPtrRecordInfo { DnsPtrDomainName = $"host1.{name}" });
    ptr.DnsPtrRecords.Add(new DnsPtrRecordInfo { DnsPtrDomainName = $"host2.{name}" });
    var ptrSet = zone.GetDnsPtrRecords().CreateOrUpdate(WaitUntil.Completed, "1", ptr);
    CheckWritten(201, "PTR", 3600, [$"host1.{name}", $"host2.{name}"], name,
        ptrSet.GetRawResponse(), ReadPtr(ptrSet.Value.Data), () =>
        {
            var read = zone.GetDnsPtrRecord("1");
            return (read.GetRawResponse(), ReadPtr(read.Value.Data));
        });

    var srv = new DnsSrvRecordData { TtlInSeconds = 3600 };
    srv.DnsSrvRecords.Add(new DnsSrvRecordInfo { Priority = 0, Weight = 5, Port = 5060, Target = $"sip1.{name}" });
    srv.DnsSrvRecords.Add(new DnsSrvRecordInfo { Priority = 10, Weight = 0, Port = 5061, Target = $"sip2.{name}" });
    var srvSet = zone.GetDnsSrvRecords().CreateOrUpdate(WaitUntil.Completed, "_sip._tcp", srv);
    CheckWritten(201, "SRV", 3600, [$"0 5 5060 sip1.{name}", $"10 0 5061 sip2.{name}"], name,
        srvSet.GetRawResponse(), ReadSrv(srvSet.Value.Data), () =>
        {
            var read = zone.GetDnsSrvRecord("_sip._tcp");
            return (read.GetRawResponse(), ReadSrv(read.Value.Data));
        });

    Check(zone.GetDnsCaaRecords().GetAll().Single().Data.Name == "@", "The CAA list holds its record set.");
    Check(zone.GetDnsPtrRecords().GetAll().Single().Data.Name == "1", "The PTR list holds its record set.");
    Check(zone.GetDnsSrvRecords().GetAll().Single().Data.Name == "_sip._tcp", "The SRV list holds its record set.");

    var caaPatch = new DnsCaaRecordData { TtlInSeconds = 7200 };
    caaPatch.DnsCaaRecords.Add(new DnsCaaRecordInfo { Flags = 0, Tag = "issue", Value = $"ca3.{name}" });
    var caaUpdated = caaSet.Value.Update(caaPatch, ifMatch: caaSet.Value.Data.ETag);
    CheckWritten(200, "CAA", 7200, [$"0 issue ca3.{name}"], name,
        caaUpdated.GetRawResponse(), ReadCaa(caaUpdated.Value.Data), () =>
        {
            var read = zone.GetDnsCaaRecord("@");
            return (read.GetRawResponse(), ReadCaa(read.Value.Data));
        });

    var ptrPatch = new DnsPtrRecordData { TtlInSeconds = 7200 };
    ptrPatch.DnsPtrRecords.Add(new DnsPtrRecordInfo { DnsPtrDomainName = $"host3.{name}" });
    var ptrUpdated = ptrSet.Value.Update(ptrPatch, ifMatch: ptrSet.Value.Data.ETag);
    CheckWritten(200, "PTR", 7200, [$"host3.{name}"], name,
        ptrUpdated.GetRawResponse(), ReadPtr(ptrUpdated.Value.Data), () =>
        {
            var read = zone.GetDnsPtrRecord("1");
            return (read.GetRawResponse(), ReadPtr(read.Value.Data));
        });

    var srvPatch = new DnsSrvRecordData { TtlInSeconds = 7200 };
    srvPatch.DnsSrvRecords.Add(new DnsSrvRecordInfo { Priority = 20, Weight = 10, Port = 5062, Target = $"sip3.{name}" });
    var srvUpdated = srvSet.Value.Update(srvPatch, ifMatch: srvSet.Value.Data.ETag);
    CheckWritten(200, "SRV", 7200, [$"20 10 5062 sip3.{name}"], name,
        srvUpdated.GetRawResponse(), ReadSrv(srvUpdated.Value.Data), () =>
        {
            var read = zone.GetDnsSrvRecord("_sip._tcp");
            return (read.GetRawResponse(), ReadSrv(read.Value.Data));
        });

    Check(caaUpdated.Value.Delete(WaitUntil.Completed).GetRawResponse().Status == 200, "The CAA DELETE answers 200.");
    Reject(() => zone.GetDnsCaaRecord("@"), 404, "NotFound");
    Check(ptrUpdated.Value.Delete(WaitUntil.Completed).GetRawResponse().Status == 200, "The PTR DELETE answers 200.");
    Reject(() => zone.GetDnsPtrRecord("1"), 404, "NotFound");
    Check(srvUpdated.Value.Delete(WaitUntil.Completed).GetRawResponse().Status == 200, "The SRV DELETE answers 200.");
    Reject(() => zone.GetDnsSrvRecord("_sip._tcp"), 404, "NotFound");
}

static void test_dns_record_sets_delegation()
{
    var name = ZoneName("delegation");
    var (zone, _) = CreateZone(name);
    var ns = new DnsNSRecordData { TtlInSeconds = 3600 };
    string[] servers = ["ns1.fabrikam.example.", "ns2.fabrikam.example."];
    foreach (var server in servers) ns.DnsNSRecords.Add(new DnsNSRecordInfo { DnsNSDomainName = server });
    var set = zone.GetDnsNSRecords().CreateOrUpdate(WaitUntil.Completed, "child", ns);
    CheckWritten(201, "NS", 3600, servers, name, set.GetRawResponse(), ReadNS(set.Value.Data), () =>
    {
        var read = zone.GetDnsNSRecord("child");
        return (read.GetRawResponse(), ReadNS(read.Value.Data));
    });
    Check(zone.Get().Value.Data.NumberOfRecords == 3, "The zone counts the NS record set of child.");
    Check(zone.GetDnsNSRecords().GetAll().Select(item => item.Data.Name).Order().SequenceEqual(["@", "child"]),
        "The NS list holds @ and child.");
    const string replacement = "ns3.fabrikam.example.";
    var patch = new DnsNSRecordData { TtlInSeconds = 7200 };
    patch.DnsNSRecords.Add(new DnsNSRecordInfo { DnsNSDomainName = replacement });
    var updated = set.Value.Update(patch, ifMatch: set.Value.Data.ETag);
    CheckWritten(200, "NS", 7200, [replacement], name, updated.GetRawResponse(), ReadNS(updated.Value.Data), () =>
    {
        var read = zone.GetDnsNSRecord("child");
        return (read.GetRawResponse(), ReadNS(read.Value.Data));
    });
    Check(updated.Value.Delete(WaitUntil.Completed).GetRawResponse().Status == 200, "The DELETE answers 200.");
    Reject(() => zone.GetDnsNSRecord("child"), 404, "NotFound");
}

static void test_dns_zone_ns_update()
{
    var name = ZoneName("ns-update");
    var (zone, _) = CreateZone(name);
    var apex = zone.GetDnsNSRecord("@").Value.Data;
    var before = apex.ETag;
    string[] servers = [.. zone.Data.NameServers, "ns1.fabrikam.example."];
    apex.TtlInSeconds = 3600;
    apex.Metadata["env"] = "test";
    apex.DnsNSRecords.Add(new DnsNSRecordInfo { DnsNSDomainName = servers[^1] });
    var set = zone.GetDnsNSRecords().CreateOrUpdate(WaitUntil.Completed, "@", apex, ifMatch: before);
    CheckWritten(200, "NS", 3600, servers, name, set.GetRawResponse(), ReadNS(set.Value.Data), () =>
    {
        var read = zone.GetDnsNSRecord("@");
        return (read.GetRawResponse(), ReadNS(read.Value.Data));
    });
    Check(set.Value.Data.ETag != before, "The update gives a new ETag.");
    Check(set.Value.Data.Metadata["env"] == "test", "The NS record set has the metadata sent.");
}

static void test_dns_zone_soa_update()
{
    var name = ZoneName("soa-update");
    var (zone, _) = CreateZone(name);
    var apex = zone.GetDnsSoaRecord("@").Value.Data;
    var before = apex.ETag;
    var record = apex.DnsSoaRecord;
    apex.TtlInSeconds = 110901;
    record.Email = "admin.contoso.example";
    record.SerialNumber = 2;
    record.RefreshTimeInSeconds = 13;
    record.RetryTimeInSeconds = 666;
    record.ExpireTimeInSeconds = 42;
    record.MinimumTtlInSeconds = 321;
    var expected = $"{zone.Data.NameServers[0]} admin.contoso.example 2 13 666 42 321";
    var set = zone.GetDnsSoaRecords().CreateOrUpdate(WaitUntil.Completed, "@", apex, ifMatch: before);
    CheckWritten(200, "SOA", 110901, [expected], name, set.GetRawResponse(), ReadSoa(set.Value.Data), () =>
    {
        var read = zone.GetDnsSoaRecord("@");
        return (read.GetRawResponse(), ReadSoa(read.Value.Data));
    });
    Check(set.Value.Data.ETag != before, "The update gives a new ETag.");
}

static void test_dns_record_sets_list()
{
    var name = ZoneName("record-list");
    var (zone, _) = CreateZone(name);
    CreateRecordSets(zone, name, check: false);
    var all = zone.GetAllRecordData().ToArray();
    var pairs = all.Select(set => $"{set.ResourceType.GetLastType()} {set.Name}").ToHashSet();
    Check(all.Length == 7 && pairs.SetEquals(["NS @", "SOA @", "A www", "AAAA www", "CNAME alias", "MX @", "TXT txt"]),
        $"The zone lists exactly its seven record sets, not {string.Join(", ", pairs)}.");
    Check(all.All(set => set.ETag is { } tag && tag.ToString().Length > 0), "Each listed record set has an ETag.");
    var sent = SentRecords(name);
    foreach (var set in all)
    {
        var key = $"{set.ResourceType.GetLastType()} {set.Name}";
        if (sent.ContainsKey(key)) CheckSent(ReadListed(set), key, name, "The listed");
    }
    Check(all.All(set => set.Id == RecordSetId(name, set.ResourceType.GetLastType(), set.Name)),
        "Each listed record set's ID is in the zone.");
    var ns = all.Single(set => set.ResourceType.GetLastType() == "NS");
    Check(ns.TtlInSeconds == 172800, $"The listed NS @ has the TTL 172800, not {ns.TtlInSeconds}.");
    var soa = all.Single(set => set.ResourceType.GetLastType() == "SOA");
    Check(soa.TtlInSeconds == 3600, $"The listed SOA @ has the TTL 3600, not {soa.TtlInSeconds}.");
    Check(ns.DnsNSRecords.Select(record => record.DnsNSDomainName).ToHashSet().SetEquals(zone.Data.NameServers),
        "The listed NS @ has the zone's name servers.");
    Check(soa.DnsSoaRecordInfo.Host == zone.Data.NameServers[0] &&
        soa.DnsSoaRecordInfo.Email == "azuredns-hostmaster.microsoft.com",
        "The listed SOA @ has the zone's first name server and email.");
    var aList = zone.GetDnsARecords().GetAll().ToArray();
    Check(aList.Length == 1, $"The A list holds one record set, not {aList.Length}.");
    CheckSent(ReadA(aList[0].Data), "A www", name, "The A list's");
    var txtList = zone.GetDnsTxtRecords().GetAll().ToArray();
    Check(txtList.Length == 1, $"The TXT list holds one record set, not {txtList.Length}.");
    CheckSent(ReadTxt(txtList[0].Data), "TXT txt", name, "The TXT list's");
}

// Azure.ResourceManager.Dns has no method that calls RecordSets_ListAllByDnsZone, so this test reads
// the list with the client before it.
static void test_dns_record_sets_list_all()
{
    var name = ZoneName("record-list-all");
    var (zone, _) = CreateZone(name);
    CreateNames(zone, "a.dev", "b.dev", "c.dev", "www");
    using var client = Setup.ManagementClient();
    CheckPages(AllPages(client, name, 2, null), 2, ["A a.dev", "A b.dev", "A c.dev", "A www", "NS @", "SOA @"]);
    CheckPages(AllPages(client, name, 2, "dev"), 2, ["A a.dev", "A b.dev", "A c.dev"]);
}

// The type and name of each record set, page by page, as the client follows nextLink.
static IEnumerable<IEnumerable<string>> AllPages(DnsManagementClient client, string zone, int top, string? suffix)
{
    var page = client.RecordSets.ListAllByDnsZone(Setup.Group, zone, top, suffix);
    while (true)
    {
        yield return page.Select(set => $"{set.Type.Split('/').Last()} {set.Name}").ToArray();
        if (page.NextPageLink is not { } next) break;
        page = client.RecordSets.ListAllByDnsZoneNext(next);
    }
}

// Creates an A record set of each name.
static void CreateNames(DnsZoneResource zone, params string[] names)
{
    foreach (var name in names)
    {
        var a = new DnsARecordData { TtlInSeconds = 3600 };
        a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.1") });
        zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, name, a);
    }
}

static void test_dns_lists_paged()
{
    var (zone, _) = CreateZone(ZoneName("paged"));
    CreateZone(ZoneName("paged"));
    CreateNames(zone, "a.dev", "b.dev", "c.dev", "www");
    CheckPages(zone.GetAllRecordData(2).AsPages().Select(page => page.Values.Select(set => set.Name)),
        2, ["a.dev", "b.dev", "c.dev", "www", "@", "@"]);
    CheckPages(zone.GetAllRecordData(2, "dev").AsPages().Select(page => page.Values.Select(set => set.Name)),
        2, ["a.dev", "b.dev", "c.dev"]);
    CheckPages(zone.GetDnsARecords().GetAll(3).AsPages().Select(page => page.Values.Select(set => set.Data.Name)),
        3, ["a.dev", "b.dev", "c.dev", "www"]);
    CheckPages(zone.GetDnsARecords().GetAll(2, "dev").AsPages().Select(page => page.Values.Select(set => set.Data.Name)),
        2, ["a.dev", "b.dev", "c.dev"]);
    var all = Zones().GetAll().Select(item => item.Data.Name).ToArray();
    Check(all.Length >= 2, "The resource group holds both zones.");
    CheckPages(Zones().GetAll(1).AsPages().Select(page => page.Values.Select(item => item.Data.Name)), 1, all);
    var subscription = Setup.Arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Setup.Subscription));
    CheckPages(subscription.GetDnsZones(1).AsPages().Select(page => page.Values.Select(item => item.Data.Name)), 1, all);
}

// Checks that the pages hold exactly the expected names, in any order, with no page over the size.
static void CheckPages(IEnumerable<IEnumerable<string>> pages, int size, string[] expected)
{
    var read = pages.Select(page => page.ToArray()).ToArray();
    Check(read.Length > 1, "The list has more than one page.");
    Check(read.All(page => page.Length <= size), $"No page holds more than {size} items.");
    Check(read.SelectMany(page => page).Order().SequenceEqual(expected.Order()),
        "The pages hold each item once and no others.");
}

// Creates the A record set www with TTL 3600 and 192.0.2.1 and 192.0.2.2 in a new zone.
static DnsARecordResource CreateWww(string test)
{
    var (zone, _) = CreateZone(ZoneName(test));
    var a = new DnsARecordData { TtlInSeconds = 3600 };
    a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.1") });
    a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.2") });
    return zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, "www", a).Value;
}

static void test_dns_record_set_if_match_update()
{
    var www = CreateWww("if-match");
    var read = www.Get().Value;
    var e1 = read.Data.ETag ?? throw new ScenarioFailure("The record set has an ETag.");
    var updated = www.Update(new DnsARecordData { TtlInSeconds = 7200 }, ifMatch: e1);
    Check(updated.GetRawResponse().Status == 200, "The PATCH answers 200.");
    var data = updated.Value.Data;
    Check(data.TtlInSeconds == 7200, "The updated TTL is 7200.");
    Check(data.DnsARecords.Select(record => record.IPv4Address.ToString()).ToHashSet()
        .SetEquals(["192.0.2.1", "192.0.2.2"]), "The update leaves the A records unchanged.");
    var e2 = data.ETag ?? throw new ScenarioFailure("The updated record set has an ETag.");
    Check(e2.ToString().Length > 0 && e2 != e1, "The update gives a new ETag.");
    var after = www.Get().Value.Data;
    Check(after.TtlInSeconds == 7200 && after.ETag == e2, "The following GET returns TTL 7200 and the new ETag.");
}

static void test_dns_record_set_if_none_match_create()
{
    var (zone, _) = CreateZone(ZoneName("if-none-match"));
    var txt = new DnsTxtRecordData { TtlInSeconds = 3600 };
    var one = new DnsTxtRecordInfo();
    one.Values.Add("one");
    txt.DnsTxtRecords.Add(one);
    var created = zone.GetDnsTxtRecords().CreateOrUpdate(WaitUntil.Completed, "guarded", txt, ifNoneMatch: "*");
    Check(created.GetRawResponse().Status == 201, "The guarded PUT answers 201.");
    var data = created.Value.Data;
    Check(data.Name == "guarded" && data.TtlInSeconds == 3600 &&
        data.DnsTxtRecords.Single().Values.SequenceEqual(["one"]), "The guarded record set as sent.");
    Check(data.ETag is { } tag && tag.ToString().Length > 0, "The guarded record set has an ETag.");
    var read = zone.GetDnsTxtRecord("guarded");
    Check(read.GetRawResponse().Status == 200 && read.Value.Data.ETag == data.ETag &&
        read.Value.Data.TtlInSeconds == 3600 && read.Value.Data.DnsTxtRecords.Single().Values.SequenceEqual(["one"]),
        "The GET returns the same values and ETag.");
}

static void test_dns_record_set_if_match_stale()
{
    var www = CreateWww("if-match-stale");
    var stale = www.Get().Value.Data.ETag ?? throw new ScenarioFailure("The record set has an ETag.");
    var current = www.Update(new DnsARecordData { TtlInSeconds = 7200 }, ifMatch: stale).Value.Data.ETag;
    var records = Setup.Arm.GetDnsZoneResource(www.Id.Parent!).GetDnsARecords();
    var put = new DnsARecordData { TtlInSeconds = 60 };
    put.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.9") });
    Reject(() => records.CreateOrUpdate(WaitUntil.Completed, "www", put, ifMatch: stale), 412, "PreconditionFailed");
    Reject(() => www.Delete(WaitUntil.Completed, ifMatch: stale), 412, "PreconditionFailed");
    var kept = www.Get().Value.Data;
    Check(kept.ETag == current && kept.TtlInSeconds == 7200 &&
        kept.DnsARecords.Select(record => record.IPv4Address.ToString()).ToHashSet().SetEquals(["192.0.2.1", "192.0.2.2"]),
        "The refused requests leave the record set unchanged.");
}

static void test_dns_record_set_if_none_match_conflict()
{
    var www = CreateWww("if-none-match-conflict");
    var before = www.Get().Value.Data;
    var records = Setup.Arm.GetDnsZoneResource(www.Id.Parent!).GetDnsARecords();
    var put = new DnsARecordData { TtlInSeconds = 60 };
    put.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.9") });
    Reject(() => records.CreateOrUpdate(WaitUntil.Completed, "www", put, ifNoneMatch: "*"), 412, "PreconditionFailed");
    var kept = www.Get().Value.Data;
    Check(kept.ETag == before.ETag && kept.TtlInSeconds == before.TtlInSeconds &&
        kept.DnsARecords.Select(record => record.IPv4Address.ToString()).ToHashSet().SetEquals(["192.0.2.1", "192.0.2.2"]),
        "The refused create leaves the record set unchanged.");
}

static void test_dns_record_set_delete()
{
    var www = CreateWww("record-delete");
    var current = www.Get().Value.Data.ETag;
    Exchanges.Seen.Clear();
    www.Delete(WaitUntil.Completed, ifMatch: current);
    var deleted = Exchanges.Seen.FirstOrDefault(exchange => exchange.Method == "DELETE");
    Check(deleted != null && deleted.Status == 200, "The DELETE answers 200.");
    var zone = Setup.Arm.GetDnsZoneResource(www.Id.Parent!);
    Reject(() => zone.GetDnsARecords().Get("www"), 404, "NotFound");
}

// Creates the A record set www with TTL 3600 in a new zone, and the A record set alias, which
// references it and asks for no TTL. `created` is the answer to the alias's PUT.
static (DnsZoneResource Zone, string Name, DnsARecordResource Target, DnsARecordResource Alias, Response Created)
    CreateAlias(string test)
{
    var name = ZoneName(test);
    var (zone, _) = CreateZone(name);
    var a = new DnsARecordData { TtlInSeconds = 3600 };
    a.DnsARecords.Add(new DnsARecordInfo { IPv4Address = IPAddress.Parse("192.0.2.1") });
    var target = zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, "www", a).Value;
    var alias = zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, "alias",
        new DnsARecordData { TargetResourceId = target.Id });
    return (zone, name, target, alias.Value, alias.GetRawResponse());
}

static Func<(Response, RecordSet)> GetA(DnsARecordResource set) => () =>
{
    var read = set.Get();
    return (read.GetRawResponse(), ReadA(read.Value.Data));
};

static void test_dns_record_set_alias()
{
    var (_, name, target, alias, created) = CreateAlias("alias");
    Check(target.Data.TargetResourceId is null, "An ordinary record set references nothing.");
    CheckWritten(201, "A", 3600, [], name, created, ReadA(alias.Data), GetA(alias));
    Check(alias.Data.TargetResourceId == target.Id, "The PUT answers with the alias's target.");
    Check(alias.Get().Value.Data.TargetResourceId == target.Id, "The GET answers with the alias's target.");
}

static void test_dns_record_set_alias_clear()
{
    var (zone, name, target, alias, _) = CreateAlias("alias-clear");
    var cleared = zone.GetDnsARecords().CreateOrUpdate(WaitUntil.Completed, "alias",
        new DnsARecordData { TtlInSeconds = 60 });
    CheckWritten(200, "A", 60, [], name, cleared.GetRawResponse(), ReadA(cleared.Value.Data), GetA(alias));
    Check(cleared.Value.Data.TargetResourceId is null, "The record set references nothing.");
    Check(References(target.Id).All(reference => reference.DnsResources.Count == 0), "No alias references the target.");
}

static void test_dns_record_set_alias_target_delete()
{
    var (_, _, target, alias, _) = CreateAlias("alias-target");
    var before = alias.Data.ETag;
    Check(target.Delete(WaitUntil.Completed).GetRawResponse().Status == 200, "The DELETE answers 200.");
    var kept = alias.Get().Value.Data;
    Check(kept.TargetResourceId is null, "The alias no longer references the deleted record set.");
    Check(kept.DnsARecords.Count == 0, "The alias has no records.");
    Check(kept.ETag == before, "The alias keeps its ETag.");
    Check(kept.TtlInSeconds == 3600, $"The alias keeps the TTL 3600, not {kept.TtlInSeconds}.");
}

static IReadOnlyList<DnsResourceReference> References(ResourceIdentifier target)
{
    var content = new DnsResourceReferenceContent();
    content.TargetResources.Add(new WritableSubResource { Id = target });
    var found = Setup.Arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Setup.Subscription))
        .GetDnsResourceReferencesByTargetResources(content);
    Check(found.GetRawResponse().Status == 200, "The POST answers 200.");
    return found.Value.DnsResourceReferences;
}

static void test_dns_record_set_alias_references()
{
    var (_, _, target, alias, _) = CreateAlias("alias-references");
    var reference = References(target.Id).Single();
    Check(reference.TargetResourceId == target.Id, "The answer names the target the request sent.");
    Check(reference.DnsResources.Single().Id == alias.Id, "The answer holds the alias's ID alone.");
}

static void test_dns_record_set_cname_empty()
{
    var name = ZoneName("cname-empty");
    var (zone, _) = CreateZone(name);
    var set = zone.GetDnsCnameRecords().CreateOrUpdate(WaitUntil.Completed, "www",
        new DnsCnameRecordData { TtlInSeconds = 100, Cname = "" });
    CheckWritten(201, "CNAME", 100, [], name, set.GetRawResponse(), ReadCname(set.Value.Data), () =>
    {
        var read = zone.GetDnsCnameRecord("www");
        return (read.GetRawResponse(), ReadCname(read.Value.Data));
    });
}

sealed class ScenarioFailure(string message) : Exception(message);

// One record set as the client read it, with its records as text.
sealed record RecordSet(ResourceIdentifier Id, string Name, string? Fqdn, long? Ttl, ETag? ETag, string[] Records);

// The tenant, subscription and resource group every test uses, created once through the product's
// management API and Resource Manager. The tenant's application secret is generated here and never
// stored.
static class Setup
{
    internal static readonly string Subscription = Guid.NewGuid().ToString();
    internal const string Group = "dns-acceptance";
    static readonly Lazy<(ArmClient Arm, TokenCredential Credential)> Client = new(Create);
    internal static ArmClient Arm => Client.Value.Arm;

    // The .NET client before Azure.ResourceManager.Dns, with the same credential and transport.
    internal static DnsManagementClient ManagementClient()
    {
        var token = Client.Value.Credential.GetToken(
            new TokenRequestContext(["https://management.azure.com/.default"]), CancellationToken.None);
        var client = new DnsManagementClient(new TokenCredentials(token.Token), new Local.Delegate())
        {
            BaseUri = ResourceManager,
            SubscriptionId = Subscription,
        };
        client.SetRetryPolicy(new RetryPolicy<HttpStatusCodeErrorDetectionStrategy>(0));
        return client;
    }

    static Uri ResourceManager => Local.Endpoint("DNS_RESOURCE_MANAGER", "https://localhost:7401/");

    static (ArmClient, TokenCredential) Create()
    {
        Local.CheckRefusals();
        var portal = Local.Endpoint("DNS_PORTAL", "http://127.0.0.1:7400/");
        var authority = Local.Endpoint("DNS_AUTHORITY", "https://localhost:7402/");
        var tenant = Guid.NewGuid().ToString();
        var application = Guid.NewGuid().ToString();
        var secret = Convert.ToBase64String(System.Security.Cryptography.RandomNumberGenerator.GetBytes(32));
        var document = new JsonObject
        {
            ["organization"] = new JsonObject
            {
                ["id"] = tenant,
                ["displayName"] = "Synthetic DNS Tenant",
                ["verifiedDomains"] = new JsonArray(new JsonObject { ["name"] = "synthetic.example", ["isDefault"] = true }),
            },
            ["applications"] = new JsonArray(new JsonObject
            {
                ["id"] = Guid.NewGuid().ToString(),
                ["appId"] = application,
                ["passwordCredentials"] = new JsonArray(new JsonObject
                {
                    ["keyId"] = Guid.NewGuid().ToString(),
                    ["secretText"] = secret,
                    ["startDateTime"] = "2020-01-01T00:00:00Z",
                    ["endDateTime"] = "2099-01-01T00:00:00Z",
                }),
            }),
            ["servicePrincipals"] = new JsonArray(
                new JsonObject { ["id"] = Guid.NewGuid().ToString(), ["appId"] = application },
                new JsonObject
                {
                    ["id"] = Guid.NewGuid().ToString(),
                    ["appId"] = "797f4846-ba00-4fd7-ba43-dac1f8f63013",
                    ["servicePrincipalNames"] = new JsonArray(
                        "797f4846-ba00-4fd7-ba43-dac1f8f63013", "https://management.azure.com/", "https://management.azure.com"),
                }),
            ["subscriptions"] = new JsonArray(new JsonObject
            {
                ["subscriptionId"] = Subscription,
                ["displayName"] = "Synthetic DNS Subscription",
            }),
        };
        using (var imported = Local.Http.PostAsJsonAsync(new Uri(portal, "api/management/tenants"),
            new JsonObject { ["document"] = document }).GetAwaiter().GetResult())
        {
            if (!imported.IsSuccessStatusCode)
                throw new ScenarioFailure($"Setup: the tenant import answered {(int)imported.StatusCode}.");
        }
        var credentialOptions = new ClientSecretCredentialOptions
        {
            AuthorityHost = authority,
            Transport = Local.Transport,
#if AZURE_DOUBLE_TEST
            // WARNING: Don't keep this setting in production code. It turns off authority
            // validation, so the client doesn't confirm that its sign-in server is a genuine
            // Microsoft one. It's off here only because the client can't validate Azure
            // Double's authority:
            // https://github.com/Azure/double/blob/main/docs/services/entra/differences.md#client-validation
            // and https://github.com/Azure/double/issues/986
            DisableInstanceDiscovery = true,
#endif
        };
        credentialOptions.Retry.MaxRetries = 0;
        var credential = new ClientSecretCredential(tenant, application, secret, credentialOptions);
        var options = new ArmClientOptions
        {
            Environment = new ArmEnvironment(ResourceManager, "https://management.azure.com"),
            Transport = Local.Transport,
        };
        options.Retry.MaxRetries = 0;
        // Azure.ResourceManager 1.14.0 sends resource groups at 2022-09-01, and Azure Double serves
        // them at 2024-11-01.
        options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
        options.AddPolicy(new Exchanges(), HttpPipelinePosition.PerRetry);
        var arm = new ArmClient(credential, Subscription, options);
        arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(Subscription))
            .GetResourceGroups().CreateOrUpdate(WaitUntil.Completed, Group, new ResourceGroupData(AzureLocation.WestUS));
        return (arm, credential);
    }
}

// The only way out of this process. The tenant import, the sign-in and every Resource Manager request
// share one handler, which opens a connection to this machine or none. It refuses a remote host
// before it resolves the name or opens a socket, so an endpoint a server answer names, such as a
// polling link, can't take a request elsewhere either.
static class Local
{
    static int connections;
    static readonly SocketsHttpHandler Handler = new()
    {
        UseProxy = false,
        AllowAutoRedirect = false,
        ConnectCallback = Connect,
    };
    internal static readonly HttpClient Http = new(Handler) { Timeout = TimeSpan.FromSeconds(30) };
    internal static readonly HttpPipelineTransport Transport = new HttpClientTransport(Http);

    // Sends the requests of a client that takes only a delegating handler through the shared one.
    internal sealed class Delegate : DelegatingHandler
    {
        static readonly HttpMessageInvoker Shared = new(Handler, disposeHandler: false);

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellation) =>
            Shared.SendAsync(request, cancellation);
    }

    // Reads an endpoint setting, and refuses one that names another machine.
    internal static Uri Endpoint(string setting, string fallback) =>
        Accept(setting, Environment.GetEnvironmentVariable(setting) ?? fallback, new Uri(fallback).Scheme);

    static Uri Accept(string setting, string value, string scheme)
    {
        if (!Uri.TryCreate(value, UriKind.Absolute, out var endpoint) || endpoint.Scheme != scheme || Loopback(endpoint.IdnHost) is null)
            throw new ScenarioFailure($"Use a loopback {scheme} URL in {setting}.");
        return endpoint;
    }

    // The loopback address a host names, or null for another machine. Azure Double listens on
    // 127.0.0.1, which localhost stands for without a name lookup.
    static IPAddress? Loopback(string host) =>
        host.Equals("localhost", StringComparison.OrdinalIgnoreCase) ? IPAddress.Loopback
        : IPAddress.TryParse(host, out var address) && IPAddress.IsLoopback(address) ? address
        : null;

    static async ValueTask<Stream> Connect(SocketsHttpConnectionContext context, CancellationToken cancellation)
    {
        var address = Loopback(context.DnsEndPoint.Host) ?? throw new RemoteRefused();
        Interlocked.Increment(ref connections);
        var socket = new Socket(SocketType.Stream, ProtocolType.Tcp) { NoDelay = true };
        try
        {
            await socket.ConnectAsync(address, context.DnsEndPoint.Port, cancellation);
            return new NetworkStream(socket, ownsSocket: true);
        }
        catch
        {
            socket.Dispose();
            throw;
        }
    }

    // Checks, before the first request, that the address chosen for a loopback setting is the one it
    // names, and that the settings and the shared transport refuse another machine without opening a
    // connection. The remote names are reserved and reach no one.
    internal static void CheckRefusals()
    {
        foreach (var (local, address) in new[] { ("https://localhost/", "127.0.0.1"), ("https://127.0.0.2/", "127.0.0.2"), ("https://[::1]/", "::1") })
        {
            if (!IPAddress.Parse(address).Equals(Loopback(Accept("DNS_RESOURCE_MANAGER", local, "https").IdnHost)))
                throw new ScenarioFailure($"Setup: the driver doesn't connect to {address} for {local}.");
        }
        foreach (var remote in new[] { "https://azure.example/", "https://192.0.2.1/", "https://localhost.example/", "not a URL" })
        {
            var refused = false;
            try { Accept("DNS_RESOURCE_MANAGER", remote, "https"); }
            catch (ScenarioFailure) { refused = true; }
            if (!refused) throw new ScenarioFailure($"Setup: the driver accepts {remote} as an endpoint.");
        }
        foreach (var remote in new[] { "https://azure.example/", "http://192.0.2.1/", "https://localhost.example/" })
        {
            var refused = false;
            try
            {
                Http.GetAsync(remote).GetAwaiter().GetResult().Dispose();
            }
            catch (Exception error) when (Causes(error).Any(cause => cause is RemoteRefused))
            {
                refused = true;
            }
            if (!refused) throw new ScenarioFailure($"Setup: the transport sends a request to {remote}.");
        }
        if (connections != 0) throw new ScenarioFailure("Setup: a refused endpoint opened a connection.");
        CheckDestination();
    }

    // Checks that the shared transport opens its socket to the address a URL names: a request to
    // 127.0.0.2 reaches a listener there, and none on 127.0.0.1 at the same port.
    static void CheckDestination()
    {
        var (named, other) = ListenerPair(IPAddress.Parse("127.0.0.2"));
        try
        {
            var port = ((IPEndPoint)named.LocalEndpoint).Port;
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var request = Http.GetAsync($"http://127.0.0.2:{port}/", timeout.Token);
            var atNamed = named.AcceptTcpClientAsync(timeout.Token).AsTask();
            var atOther = other.AcceptTcpClientAsync(timeout.Token).AsTask();
            var first = Task.WhenAny(atNamed, atOther, request).GetAwaiter().GetResult();
            if (first != atNamed || !atNamed.IsCompletedSuccessfully)
                throw new ScenarioFailure($"Setup: the transport didn't connect to 127.0.0.2 for http://127.0.0.2:{port}/.");
            using (var client = atNamed.Result)
            {
                var stream = client.GetStream();
                var buffer = new byte[4096];
                var received = "";
                while (!received.Contains("\r\n\r\n"))
                {
                    var read = stream.ReadAsync(buffer, timeout.Token).AsTask().GetAwaiter().GetResult();
                    if (read == 0) break;
                    received += System.Text.Encoding.ASCII.GetString(buffer, 0, read);
                }
                stream.Write("HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"u8);
            }
            using (var answer = request.GetAwaiter().GetResult())
            {
                if (answer.StatusCode != HttpStatusCode.NoContent)
                    throw new ScenarioFailure($"Setup: the listener on 127.0.0.2 didn't answer the request, which got {(int)answer.StatusCode}.");
            }
            if (atOther.IsCompleted || other.Pending())
                throw new ScenarioFailure("Setup: the transport connected to 127.0.0.1 for a URL that names 127.0.0.2.");
        }
        finally
        {
            named.Stop();
            other.Stop();
        }
    }

    // A listener on the address, and one on 127.0.0.1 at the same port.
    static (TcpListener Named, TcpListener Other) ListenerPair(IPAddress address)
    {
        for (var attempt = 0; ; attempt++)
        {
            var named = new TcpListener(address, 0);
            named.Start();
            var other = new TcpListener(IPAddress.Loopback, ((IPEndPoint)named.LocalEndpoint).Port);
            try
            {
                other.Start();
                return (named, other);
            }
            catch (SocketException) when (attempt < 10)
            {
                named.Stop();
            }
        }
    }

    static IEnumerable<Exception> Causes(Exception? error)
    {
        for (; error != null; error = error.InnerException) yield return error;
    }
}

sealed class RemoteRefused() : Exception("The driver connects only to this machine.");

// One request the released client sent and the answer it read.
sealed record Exchange(string Method, string Uri, int Status, Dictionary<string, string> Headers, string? Body);

// Records each exchange of a test, so a test can check status codes and headers that the typed
// client doesn't expose.
sealed class Exchanges : HttpPipelineSynchronousPolicy
{
    internal static readonly List<Exchange> Seen = [];

    public override void OnReceivedResponse(HttpMessage message)
    {
        var response = message.Response;
        var headers = response.Headers.ToDictionary(header => header.Name, header => header.Value,
            StringComparer.OrdinalIgnoreCase);
        string? status = null;
        try
        {
            if (response.Content.ToString() is { Length: > 0 } text &&
                JsonNode.Parse(text) is JsonObject body && body["status"] is JsonValue value)
                status = value.GetValue<string>();
        }
        catch (JsonException)
        {
        }
        Seen.Add(new Exchange(message.Request.Method.ToString(), message.Request.Uri.ToString(),
            response.Status, headers, status));
    }
}
