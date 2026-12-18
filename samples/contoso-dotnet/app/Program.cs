using Microsoft.AspNetCore.Authentication;
using Microsoft.AspNetCore.Authentication.Cookies;
using Microsoft.AspNetCore.Authentication.OpenIdConnect;
using Microsoft.Identity.Web;

var builder = WebApplication.CreateBuilder(args);

// Sign-in is the authorization-code flow against the Microsoft Entra ID authority in
// appsettings.json. Authority is the tenant's v2.0 issuer, Microsoft.Identity.Web's generic OpenID
// Connect form, so the app reads the authority's metadata and signing keys from Azure Double.
builder.Services.AddAuthentication(OpenIdConnectDefaults.AuthenticationScheme)
    .AddMicrosoftIdentityWebApp(builder.Configuration.GetSection("AzureAd"));
// Microsoft.Identity.Web 4.18.0 copies Authority into Instance and then warns that it ignores
// Authority because Instance is set. The app uses the authority as given, so it hides that one
// category's warnings.
builder.Logging.AddFilter("Microsoft.Identity.Web.MergedOptions", LogLevel.Error);
builder.Services.AddAuthorization();
builder.Services.AddRazorPages();

var app = builder.Build();
app.UseStaticFiles();
app.UseRouting();
app.UseAuthentication();
app.UseAuthorization();
app.MapRazorPages();

app.MapGet("/signin", () => Results.Challenge(
    new AuthenticationProperties { RedirectUri = "/account" },
    [OpenIdConnectDefaults.AuthenticationScheme]));

// Signing out ends the app's cookie session and, through the authority's sign-out endpoint, the
// sign-in page's session too.
app.MapGet("/signout", () => Results.SignOut(
    new AuthenticationProperties { RedirectUri = "/" },
    [CookieAuthenticationDefaults.AuthenticationScheme, OpenIdConnectDefaults.AuthenticationScheme]));

app.Run();
