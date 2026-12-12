using System.Text.Json.Nodes;

using var authority = new Authority(secure: false);
Console.WriteLine(new JsonObject { ["origin"] = authority.Origin, ["root"] = authority.Root }.ToJsonString());
await Task.Delay(Timeout.Infinite);
