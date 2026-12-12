// Requests a URL with HttpClient, then builds a chain for the first unexpired certificate in a
// PEM bundle, so a test can show which roots .NET trusts. Usage: dotnet run https_get.cs -- <url>
// <bundle>
#:property PublishAot=false

using System.Security.Cryptography.X509Certificates;

using var client = new HttpClient();
try
{
    Console.WriteLine($"response: {await client.GetStringAsync(args[0])}");
}
catch (HttpRequestException error)
{
    Console.WriteLine($"request failed: {error.HttpRequestError}: {error.InnerException?.Message}");
}

var bundle = new X509Certificate2Collection();
bundle.ImportFromPemFile(args[1]);
var root = bundle.First(certificate => certificate.NotAfter > DateTime.Now);
using var chain = new X509Chain();
chain.ChainPolicy.RevocationMode = X509RevocationMode.NoCheck;
Console.WriteLine($"bundle root trusted: {chain.Build(root)}");
