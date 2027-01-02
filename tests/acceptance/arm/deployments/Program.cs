using System.Net.Http.Json;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Azure;
using Azure.Core;
using Azure.Core.Pipeline;
using Azure.Identity;
using Azure.ResourceManager;
using Azure.ResourceManager.KeyVault;
using Azure.ResourceManager.KeyVault.Models;
using Azure.ResourceManager.Resources;
using Azure.ResourceManager.Resources.Deployments;
using Azure.ResourceManager.Resources.Deployments.Models;

if (args is ["--versions", ..])
{
    foreach (var name in args.Skip(1)) Console.WriteLine(Version(name));
    return 0;
}

var tests = new Dictionary<string, Action>
{
    ["rg-create-at-override-version"] = test_rg_create_at_override_version,
    ["deployment-create-succeeds"] = test_deployment_create_succeeds,
    ["vault-read-back-after-deployment"] = test_vault_read_back_after_deployment,
    ["deployment-get-by-name"] = test_deployment_get_by_name,
    ["deployment-get-not-found"] = test_deployment_get_not_found,
    ["deployment-list-by-resource-group"] = test_deployment_list_by_resource_group,
    ["deployment-validate-succeeds"] = test_deployment_validate_succeeds,
    ["validate-creates-no-vault"] = test_validate_creates_no_vault,
    ["deployment-redeploy-same-template"] = test_deployment_redeploy_same_template,
    ["incremental-keeps-other-vault"] = test_incremental_keeps_other_vault,
    ["deployment-template-syntax-error"] = test_deployment_template_syntax_error,
    ["deployment-validate-syntax-error"] = test_deployment_validate_syntax_error,
    ["deployment-missing-required-parameter"] = test_deployment_missing_required_parameter,
    ["deployment-missing-resource-group"] = test_deployment_missing_resource_group,
    ["deployment-unsupported-type"] = test_deployment_unsupported_type,
    ["deployment-unsupported-function"] = test_deployment_unsupported_function,
    ["refused-templates-create-no-vault"] = test_refused_templates_create_no_vault,
    ["deployment-bearer-token"] = test_deployment_bearer_token,
    ["deployment-bearer-token-no-vault"] = test_deployment_bearer_token_no_vault,
    ["uniquestring-matches-azure"] = test_uniquestring_matches_azure,
};
if (args is ["--results", var results])
{
    var cases = tests.Select(test =>
    {
        try
        {
            test.Value();
            return Result(test.Key, "passed", "The released Azure.ResourceManager.Resources.Deployments client matched the expected result.");
        }
        catch (RequestFailedException error)
        {
            var detail = error.Status == 0
                ? $"The SDK received no HTTP response. {Describe(error)}"
                : $"Unexpected SDK status {error.Status}, code {error.ErrorCode}.";
            return Result(test.Key, "failed", detail);
        }
        catch (ScenarioFailure error)
        {
            return Result(test.Key, "failed", error.Message);
        }
        catch (Exception error)
        {
            return Result(test.Key, "failed", Describe(error));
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

static object Result(string id, string outcome, string detail) =>
    new { id, outcome, detail, tests = new[] { $"tests/acceptance/arm/deployments/Program.cs::{TestName(id)}" } };

// An exception and each one inside it, on one line, so a failed case says why it got no answer.
static string Describe(Exception error) =>
    $"{error.GetType().Name}: {error.Message}".ReplaceLineEndings(" ") +
    (error.InnerException is { } inner ? $" Inner: {Describe(inner)}" : "");

static string Version(string assembly) =>
    Assembly.Load(assembly).GetCustomAttribute<AssemblyInformationalVersionAttribute>()!
        .InformationalVersion.Split('+')[0];

static void Check(bool success, string detail)
{
    if (!success) throw new ScenarioFailure(detail);
}

// The address in a setting, or the default. It must be a loopback address with the default's scheme.
static Uri Local(string setting, string fallback)
{
    var endpoint = new Uri(Environment.GetEnvironmentVariable(setting) ?? fallback);
    Check(endpoint.Scheme == new Uri(fallback).Scheme && endpoint.IsLoopback,
        $"Use a loopback URL such as {fallback} in {setting}.");
    return endpoint;
}

// Creates, through Azure Double's management API, a tenant with a subscription, an application that
// has a secret, and the service principal of Azure Resource Manager that the token's audience names.
// Test setup, not a released client.
static Tenant CreateTenant(string subscription)
{
    var tenant = new Tenant(NewId(), NewId(), Convert.ToBase64String(RandomNumberGenerator.GetBytes(24)), subscription);
    var document = new
    {
        organization = new { id = tenant.Id, displayName = "Synthetic Tenant" },
        subscriptions = new[] { new { subscriptionId = tenant.Subscription, displayName = "Synthetic Subscription" } },
        applications = new[]
        {
            new
            {
                id = NewId(),
                appId = tenant.Application,
                passwordCredentials = new[]
                {
                    new
                    {
                        keyId = NewId(),
                        secretText = tenant.Secret,
                        startDateTime = "2020-01-01T00:00:00Z",
                        endDateTime = "2099-01-01T00:00:00Z",
                    },
                },
            },
        },
        servicePrincipals = new object[]
        {
            new { id = NewId(), appId = tenant.Application },
            new
            {
                id = NewId(),
                appId = "797f4846-ba00-4fd7-ba43-dac1f8f63013",
                servicePrincipalNames = new[] { "https://management.azure.com/", "https://management.azure.com" },
            },
        },
    };
    using var http = new HttpClient(new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false })
    {
        BaseAddress = Local("DEPLOYMENT_PORTAL", "http://127.0.0.1:7400/"),
        Timeout = TimeSpan.FromSeconds(30),
    };
    using var response = http.PostAsJsonAsync("api/management/tenants", new { document }).GetAwaiter().GetResult();
    Check(response.IsSuccessStatusCode, $"Setup: importing the tenant answered {(int)response.StatusCode}.");
    return tenant;
}

static string NewId() => Guid.NewGuid().ToString();

// The released ArmClient, signed in with the released Azure.Identity client as the application of
// `tenant`. The credential asks the local authority.
static ArmClient Arm(Tenant tenant, StatusRecorder statuses)
{
    var credential = new ClientSecretCredential(tenant.Id, tenant.Application, tenant.Secret,
        new ClientSecretCredentialOptions
        {
            AuthorityHost = Local("DEPLOYMENT_AUTHORITY", "https://localhost:7402/"),
#if AZURE_DOUBLE_TEST
            // WARNING: Don't keep this setting in production code. It turns off authority
            // validation, so the client doesn't confirm that its sign-in server is a genuine
            // Microsoft one. It's off here only because the client can't validate Azure
            // Double's authority:
            // https://github.com/Azure/double/blob/main/docs/services/entra/differences.md#client-validation
            // and https://github.com/Azure/double/issues/986
            DisableInstanceDiscovery = true,
#endif
        });
    var options = new ArmClientOptions
    {
        Environment = new ArmEnvironment(
            Local("DEPLOYMENT_RESOURCE_MANAGER", "https://localhost:7401/"), "https://management.azure.com/"),
    };
    // Azure Double serves resource groups at api-version 2024-11-01, the version Azure CLI 2.94.1
    // sends; this client's default for resource groups is older.
    options.SetApiVersion(ResourceGroupResource.ResourceType, "2024-11-01");
    // It serves deployments at 2025-04-01, the version Azure CLI 2.94.1 sends; this client's default
    // is newer.
    options.SetApiVersion(ArmDeploymentResource.ResourceType, "2025-04-01");
    options.AddPolicy(statuses, HttpPipelinePosition.PerRetry);
    return new ArmClient(credential, tenant.Subscription, options);
}

// A new tenant and subscription, with the resource group rg-deploy in westus. Each test makes its own,
// so no test sees another one's deployments.
static Setup Start(string? subscription = null)
{
    var tenant = CreateTenant(subscription ?? NewId());
    var statuses = new StatusRecorder();
    var arm = Arm(tenant, statuses);
    var group = Subscription(arm, tenant).GetResourceGroups().CreateOrUpdate(
        WaitUntil.Completed, "rg-deploy", new ResourceGroupData(AzureLocation.WestUS)).Value;
    return new Setup(tenant, arm, group, statuses);
}

static SubscriptionResource Subscription(ArmClient arm, Tenant tenant) =>
    arm.GetSubscriptionResource(SubscriptionResource.CreateResourceIdentifier(tenant.Subscription));

// Template T-fixed of the cases, with `vaultName` as its variable of that name.
static JsonNode Template(string vaultName) => JsonNode.Parse($$$$"""
    {"$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#",
     "contentVersion": "1.0.0.0",
     "parameters": {"vaultPrefix": {"type": "string", "defaultValue": "kv"},
       "skuName": {"type": "string", "defaultValue": "standard"},
       "nameSeed": {"type": "string"}, "tenantId": {"type": "string"}},
     "variables": {"vaultName": "{{{{vaultName}}}}"},
     "resources": [{"type": "Microsoft.KeyVault/vaults", "apiVersion": "2026-05-15",
       "name": "[variables('vaultName')]", "location": "[resourceGroup().location]",
       "properties": {"tenantId": "[parameters('tenantId')]",
         "sku": {"family": "A", "name": "[parameters('skuName')]"},
         "enableRbacAuthorization": true, "accessPolicies": []}}],
     "outputs": {"vaultName": {"type": "string", "value": "[variables('vaultName')]"},
       "vaultId": {"type": "string", "value": "[resourceId('Microsoft.KeyVault/vaults', variables('vaultName'))]"},
       "subscriptionId": {"type": "string", "value": "[subscription().subscriptionId]"},
       "location": {"type": "string", "value": "[resourceGroup().location]"},
       "skuName": {"type": "string", "value": "[parameters('skuName')]"}}}
    """)!;

static JsonNode TemplateT() =>
    Template("[concat(parameters('vaultPrefix'), uniqueString(subscription().subscriptionId, parameters('nameSeed')))]");

static JsonNode TemplateFixed() => Template("[concat(parameters('vaultPrefix'), parameters('nameSeed'))]");

static JsonNode TemplateBad() => Template("[concat(parameters('vaultPrefix'), parameters('nameSeed')]");

static JsonNode TemplateFunction() => Template("[concat(toLower(parameters('vaultPrefix')), parameters('nameSeed'))]");

static JsonNode TemplateType()
{
    var template = TemplateFixed();
    template["resources"]!.AsArray().Add(JsonNode.Parse("""
        {"type": "Microsoft.Storage/storageAccounts", "apiVersion": "2025-01-01", "name": "stunsupported01",
         "location": "[resourceGroup().location]", "sku": {"name": "Standard_LRS"}, "kind": "StorageV2"}
        """));
    return template;
}

static ArmDeploymentContent Content(JsonNode template, params (string Name, string Value)[] parameters) =>
    new(new ArmDeploymentProperties(ArmDeploymentMode.Incremental)
    {
        Template = BinaryData.FromString(template.ToJsonString()),
        Parameters = BinaryData.FromObjectAsJson(parameters.ToDictionary(
            parameter => parameter.Name, parameter => new { value = parameter.Value })),
    });

static ArmDeploymentContent Seeded(Setup setup, JsonNode template, string seed) =>
    Content(template, ("nameSeed", seed), ("tenantId", setup.Tenant.Id));

static ArmOperation<ArmDeploymentResource> Deploy(Setup setup, string name, ArmDeploymentContent content) =>
    setup.Group.GetArmDeployments().CreateOrUpdate(WaitUntil.Completed, name, content);

// Deploys template T as deploy-vault and waits for the operation to finish.
static ArmDeploymentData DeployVault(Setup setup)
{
    var operation = Deploy(setup, "deploy-vault", Content(TemplateT(),
        ("skuName", "premium"), ("nameSeed", "rg-deploy"), ("tenantId", setup.Tenant.Id)));
    Check(operation.HasCompleted, "CreateOrUpdate of deploy-vault completes.");
    return operation.Value.Data;
}

static ArmDeploymentResource Deployment(Setup setup, string name) => setup.Arm.GetArmDeploymentResource(
    ArmDeploymentResource.CreateResourceIdentifier($"/subscriptions/{setup.Tenant.Subscription}/resourceGroups/rg-deploy", name));

static JsonObject Outputs(ArmDeploymentData deployment) =>
    JsonNode.Parse(deployment.Properties.Outputs.ToString())!.AsObject();

static string Output(ArmDeploymentData deployment, string name)
{
    var output = Outputs(deployment)[name] ?? throw new ScenarioFailure($"The deployment has no output {name}.");
    Check(string.Equals((string?)output["type"], "string", StringComparison.OrdinalIgnoreCase),
        $"The type of output {name} is {output["type"]}, not String.");
    return (string)output["value"]!;
}

static void Same(string expected, string? actual, string what) =>
    Check(expected == actual, $"{what} is {actual}, not {expected}.");

static void SucceededDeployment(ArmDeploymentData deployment)
{
    Same("deploy-vault", deployment.Name, "The name");
    Same("Succeeded", deployment.Properties.ProvisioningState?.ToString(), "The provisioning state");
    Same("Incremental", deployment.Properties.Mode?.ToString(), "The mode");
}

static KeyVaultResource Vault(Setup setup, string name) => setup.Group.GetKeyVaults().Get(name).Value;

static void VaultIs(Setup setup, KeyVaultResource vault, string name, KeyVaultSkuName sku)
{
    Same(name, vault.Data.Name, "The vault's name");
    Same("westus", vault.Data.Location.Name, "The vault's location");
    Same(setup.Tenant.Id, vault.Data.Properties.TenantId.ToString(), "The vault's tenant ID");
    Same("A", vault.Data.Properties.Sku.Family.ToString(), "The vault's SKU family");
    Check(vault.Data.Properties.Sku.Name == sku, $"The vault's SKU is {vault.Data.Properties.Sku.Name}, not {sku}.");
    Check(vault.Data.Properties.EnableRbacAuthorization == true, "The vault uses role-based access control.");
}

static void NoVault(Setup setup, string name) =>
    Check(!setup.Group.GetKeyVaults().Exists(name).Value, $"No vault {name} exists.");

// Runs `action`, which must fail with an answer from Resource Manager, and returns the failure.
static RequestFailedException Refused(Action action, string what)
{
    try
    {
        action();
    }
    catch (RequestFailedException error)
    {
        return error;
    }
    throw new ScenarioFailure($"{what} succeeded.");
}

static void test_rg_create_at_override_version()
{
    var setup = Start();
    var data = setup.Group.Data;
    Check(string.Equals($"/subscriptions/{setup.Tenant.Subscription}/resourceGroups/rg-deploy", data.Id.ToString(),
        StringComparison.OrdinalIgnoreCase), $"The group's id is {data.Id}.");
    Same("rg-deploy", data.Name, "The group's name");
    Same("westus", data.Location.Name, "The group's location");
    Same("Succeeded", data.ResourceGroupProvisioningState, "The group's provisioning state");
    var put = setup.Statuses.Seen.Single(seen => seen.Method == "PUT");
    Check(put.Status is 200 or 201, $"The PUT answers 200 or 201, not {put.Status}.");
}

static void test_deployment_create_succeeds()
{
    var setup = Start();
    var deployment = DeployVault(setup);
    SucceededDeployment(deployment);
    var name = Output(deployment, "vaultName");
    Check(System.Text.RegularExpressions.Regex.IsMatch(name, "^kv[a-z2-7]{13}$"),
        $"vaultName is {name}, not kv and the 13 characters of uniqueString.");
    Same($"/subscriptions/{setup.Tenant.Subscription}/resourceGroups/rg-deploy/providers/Microsoft.KeyVault/vaults/{name}",
        Output(deployment, "vaultId"), "vaultId");
    Same(setup.Tenant.Subscription, Output(deployment, "subscriptionId"), "subscriptionId");
    Same("westus", Output(deployment, "location"), "location");
    Same("premium", Output(deployment, "skuName"), "skuName");
}

static void test_vault_read_back_after_deployment()
{
    var setup = Start();
    var name = Output(DeployVault(setup), "vaultName");
    VaultIs(setup, Vault(setup, name), name, KeyVaultSkuName.Premium);
}

static void test_deployment_get_by_name()
{
    var setup = Start();
    var before = DateTimeOffset.UtcNow;
    var created = DeployVault(setup);
    var after = DateTimeOffset.UtcNow;
    var read = setup.Group.GetArmDeployments().Get("deploy-vault");
    Check(read.GetRawResponse().Status == 200, $"The GET answers 200, not {read.GetRawResponse().Status}.");
    var deployment = read.Value.Data;
    SucceededDeployment(deployment);
    // The client and Azure Double run on one machine, so they share a clock.
    Check(deployment.Properties.Timestamp >= before.AddSeconds(-1) && deployment.Properties.Timestamp <= after.AddSeconds(1),
        $"The timestamp {deployment.Properties.Timestamp:O} is the time the deployment ran.");
    Check(JsonNode.DeepEquals(Outputs(created), Outputs(deployment)), "The outputs equal those of the create.");
}

static void test_deployment_get_not_found()
{
    var setup = Start();
    var error = Refused(() => setup.Group.GetArmDeployments().Get("deploy-absent"), "Get of deploy-absent");
    Check(error.Status == 404, $"The GET answers 404, not {error.Status}.");
}

static void test_deployment_list_by_resource_group()
{
    var setup = Start();
    var created = DeployVault(setup);
    var listed = setup.Group.GetArmDeployments().GetAll().Single(found => found.Data.Name == "deploy-vault").Data;
    SucceededDeployment(listed);
    Check(listed.Properties.Timestamp is not null, "The listed deployment has a timestamp.");
    Check(JsonNode.DeepEquals(Outputs(created), Outputs(listed)), "The outputs equal those of the create.");
}

static void ValidateFixed(Setup setup, string name, string seed)
{
    var validated = Deployment(setup, name).Validate(WaitUntil.Completed, Seeded(setup, TemplateFixed(), seed));
    Check(validated.HasCompleted, "Validate completes.");
    Check(validated.Value.Error is null, $"Validate reports the error {validated.Value.Error?.Code}.");
}

static void test_deployment_validate_succeeds() => ValidateFixed(Start(), "validate-only", "validate01");

static void test_validate_creates_no_vault()
{
    var setup = Start();
    ValidateFixed(setup, "validate-only", "validate01");
    NoVault(setup, "kvvalidate01");
}

static void test_deployment_redeploy_same_template()
{
    var setup = Start();
    var first = DeployVault(setup);
    var second = DeployVault(setup);
    SucceededDeployment(second);
    Same(Output(first, "vaultName"), Output(second, "vaultName"), "The second vaultName");
    Same(Output(first, "vaultId"), Output(second, "vaultId"), "The second vaultId");
    var puts = setup.Statuses.Deployments().Where(seen => seen.Method == "PUT").ToArray();
    Check(puts.Length == 2 && puts.All(put => put.Status is 200 or 201),
        $"Both PUTs answer 200 or 201, not {string.Join(", ", puts.Select(put => put.Status))}.");
}

static void test_incremental_keeps_other_vault()
{
    var setup = Start();
    setup.Group.GetKeyVaults().CreateOrUpdate(WaitUntil.Completed, "kvother01", new KeyVaultCreateOrUpdateContent(
        AzureLocation.WestUS,
        new KeyVaultProperties(Guid.Parse(setup.Tenant.Id), new KeyVaultSku(KeyVaultSkuFamily.A, KeyVaultSkuName.Standard))
        {
            EnableRbacAuthorization = true,
        }));
    var first = Output(DeployVault(setup), "vaultName");
    var second = Output(DeployVault(setup), "vaultName");
    VaultIs(setup, Vault(setup, "kvother01"), "kvother01", KeyVaultSkuName.Standard);
    Same(first, second, "The second vaultName");
    VaultIs(setup, Vault(setup, second), second, KeyVaultSkuName.Premium);
}

static void test_deployment_template_syntax_error()
{
    var setup = Start();
    var error = Refused(() => Deploy(setup, "deploy-syntax", Seeded(setup, TemplateBad(), "syntax01")), "The create of T-bad");
    Same("InvalidTemplate", error.ErrorCode, "The error code");
}

static void test_deployment_validate_syntax_error()
{
    var setup = Start();
    var error = Refused(() => Deployment(setup, "validate-syntax")
        .Validate(WaitUntil.Completed, Seeded(setup, TemplateBad(), "syntax02")), "The validate of T-bad");
    Same("InvalidTemplate", error.ErrorCode, "The error code");
}

static void test_deployment_missing_required_parameter()
{
    var setup = Start();
    var error = Refused(() => Deploy(setup, "deploy-noparam", Content(TemplateFixed(), ("nameSeed", "noparam01"))),
        "The create without tenantId");
    Check(error.Status == 400, $"The PUT answers 400, not {error.Status}.");
    Same("InvalidTemplate", error.ErrorCode, "The error code");
    Check(error.Message.Contains("tenantId"), "The message names the parameter tenantId.");
    NoVault(setup, "kvnoparam01");
}

static void test_deployment_missing_resource_group()
{
    var setup = Start();
    var absent = setup.Arm.GetResourceGroupResource(
        ResourceGroupResource.CreateResourceIdentifier(setup.Tenant.Subscription, "rg-absent"));
    var error = Refused(() => absent.GetArmDeployments().CreateOrUpdate(WaitUntil.Completed, "deploy-norg",
        Seeded(setup, TemplateFixed(), "norg01")), "The create in rg-absent");
    Same("ResourceGroupNotFound", error.ErrorCode, "The error code");
    Check(!Subscription(setup.Arm, setup.Tenant).GetResourceGroups().Exists("rg-absent").Value, "No group rg-absent exists.");
}

static RequestFailedException RefuseType(Setup setup) =>
    Refused(() => Deploy(setup, "deploy-type", Seeded(setup, TemplateType(), "unsupportedtype")), "The create of T-type");

static RequestFailedException RefuseFunction(Setup setup) => Refused(
    () => Deploy(setup, "deploy-function", Seeded(setup, TemplateFunction(), "unsupportedfn")), "The create of T-function");

static void test_deployment_unsupported_type()
{
    var error = RefuseType(Start());
    Check(error.Status == 501, $"The PUT answers 501, not {error.Status}.");
    Same("NotImplemented", error.ErrorCode, "The error code");
    Check(error.Message.Contains("Microsoft.Storage/storageAccounts"), $"The message names the type: {error.ErrorCode}.");
}

static void test_deployment_unsupported_function()
{
    var error = RefuseFunction(Start());
    Check(error.Status == 501, $"The PUT answers 501, not {error.Status}.");
    Same("NotImplemented", error.ErrorCode, "The error code");
    Check(error.Message.Contains("toLower"), $"The message names the function: {error.ErrorCode}.");
}

static void test_refused_templates_create_no_vault()
{
    var setup = Start();
    RefuseType(setup);
    RefuseFunction(setup);
    NoVault(setup, "kvunsupportedtype");
    NoVault(setup, "kvunsupportedfn");
}

static void test_deployment_bearer_token()
{
    var setup = Start();
    ValidateFixed(setup, "deploy-auth", "auth01");
    var deployments = setup.Group.GetArmDeployments();
    var operation = deployments.CreateOrUpdate(WaitUntil.Started, "deploy-auth", Seeded(setup, TemplateFixed(), "auth01"));
    for (var attempt = 0; !operation.HasCompleted; attempt++)
    {
        Check(attempt < 60, "The deployment finishes within 60 polls.");
        if (attempt > 0) Thread.Sleep(TimeSpan.FromSeconds(1));
        operation.UpdateStatus();
    }
    Same("deploy-auth", deployments.Get("deploy-auth").Value.Data.Name, "The name");
    Check(deployments.GetAll().Any(found => found.Data.Name == "deploy-auth"), "The list includes deploy-auth.");

    var seen = setup.Statuses.Deployments();
    Check(seen.All(answer => answer.Status != 401), "No request is answered 401.");
    Check(seen.First(answer => answer.Method == "POST").Status is 200 or 202, "The validate answers 200 or 202.");
    Check(seen.First(answer => answer.Method == "PUT").Status is 200 or 201, "The PUT answers 200 or 201.");
    Check(seen.Last(answer => answer.Path.EndsWith("/deployments/deploy-auth")).Status == 200, "The GET answers 200.");
    Check(seen.Last(answer => answer.Path.EndsWith("/deployments")).Status == 200, "The list answers 200.");
}

static void test_deployment_bearer_token_no_vault()
{
    var setup = Start();
    var deployments = setup.Group.GetArmDeployments();
    ValidateFixed(setup, "validate-auth", "auth02");
    var syntax = Refused(() => Deploy(setup, "deploy-auth-syntax", Seeded(setup, TemplateBad(), "auth03")), "The create of T-bad");
    Same("InvalidTemplate", syntax.ErrorCode, "The create's error code");
    var absent = Refused(() => deployments.Get("deploy-auth-absent"), "Get of deploy-auth-absent");
    Check(absent.Status == 404, $"The GET answers 404, not {absent.Status}.");
    Check(!deployments.GetAll().Any(), "The list is empty.");

    var seen = setup.Statuses.Deployments();
    Check(seen.Count >= 4 && seen.All(answer => answer.Status != 401), "No request is answered 401.");
    Check(seen.First(answer => answer.Method == "POST").Status is 200 or 202, "The validate answers 200 or 202.");
    Check(seen.Last(answer => answer.Path.EndsWith("/deployments")).Status == 200, "The list answers 200.");
}

static void test_uniquestring_matches_azure()
{
    // uniqueString depends on the subscription's ID, so this test fixes it. The expected value is what
    // the released Bicep CLI 0.50.24 gives for the ID and rg-deploy.
    var setup = Start("aaaaaaaa-0000-4000-8000-000000000001");
    Same("kvvjxf52zxly5rc", Output(DeployVault(setup), "vaultName"), "vaultName");
}

sealed class ScenarioFailure(string message) : Exception(message);

// The tenant a test creates. Its secret is new for each run.
sealed record Tenant(string Id, string Application, string Secret, string Subscription);

sealed record Setup(Tenant Tenant, ArmClient Arm, ResourceGroupResource Group, StatusRecorder Statuses);

// Records the status of every response the Resource Manager clients receive.
sealed class StatusRecorder : HttpPipelineSynchronousPolicy
{
    internal List<(string Method, string Path, int Status)> Seen { get; } = [];

    // The answers about deployments, without their operations.
    internal List<(string Method, string Path, int Status)> Deployments() => Seen.Where(seen =>
        seen.Path.Contains("/providers/Microsoft.Resources/deployments", StringComparison.OrdinalIgnoreCase)).ToList();

    public override void OnReceivedResponse(HttpMessage message) =>
        Seen.Add((message.Request.Method.ToString(), message.Request.Uri.Path, message.Response.Status));
}
