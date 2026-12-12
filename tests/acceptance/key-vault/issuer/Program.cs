using System.Text.Json.Nodes;

using var authority = new Authority(secure: false);
Console.WriteLine(new JsonObject
{
  ["origin"] = authority.Origin, ["time"] = Authority.Time
}.ToJsonString());
await Task.Delay(Timeout.Infinite);
