# Client endpoint probes

Azure Double's emulators serve released Azure clients on local endpoints, and some of those clients refuse an endpoint that uses plain HTTP. The client endpoint probes run released, unmodified clients against a plain-HTTP server and record, for each client and each kind of endpoint, whether the client sends its request, which documented settings it needs, and the exact error it raises when it refuses. The results decide which Azure Double endpoints need HTTPS, as the [values page](design/values.md#clients-that-refuse-http) describes. The suite is in [tests/acceptance/client-endpoints](../tests/acceptance/client-endpoints).

## What the probes cover

Each probe points one client at one kind of endpoint:

- The **authority** is the [Microsoft Entra ID](https://learn.microsoft.com/entra/fundamentals/whatis) sign-in address that a [Microsoft Authentication Library (MSAL)](https://learn.microsoft.com/entra/identity-platform/msal-overview) or Azure Identity credential requests tokens from.
- The **managed identity** endpoint is the local token endpoint that [managed identities for Azure resources](https://learn.microsoft.com/entra/identity/managed-identities-azure-resources/overview) provide. The probes cover the [Azure App Service](https://learn.microsoft.com/azure/app-service/overview-managed-identity) endpoint, the [Azure Instance Metadata Service (IMDS)](https://learn.microsoft.com/azure/virtual-machines/instance-metadata-service?tabs=linux) endpoint, and the [Azure Cloud Shell](https://learn.microsoft.com/azure/cloud-shell/overview) endpoint.
- **Graph** is the [Microsoft Graph](https://learn.microsoft.com/graph/overview) base URL that a [Microsoft Graph SDK](https://learn.microsoft.com/graph/sdks/sdks-overview) calls.
- **Resource Manager** is the [Azure Resource Manager](https://learn.microsoft.com/azure/azure-resource-manager/management/overview) endpoint, including the cloud metadata document that the [Azure CLI](https://learn.microsoft.com/cli/azure/what-is-azure-cli) reads when it registers a cloud.
- **Key Vault** is an [Azure Key Vault](https://learn.microsoft.com/azure/key-vault/general/overview) vault URI.

Most probes run twice: once with a **loopback** endpoint, `http://127.0.0.1:<port>`, and once with a **named host** endpoint, `http://double.test:<port>`, where `double.test` resolves to the same address. Some clients treat the loopback address differently from other host names, so the two forms can give different results.

The probes answer each request with a **stand-in**: a small plain-HTTP server that returns the responses those clients read, each taken from a published source. The stand-in is a test fixture and isn't part of Azure Double.

## Results

These are the results for the client versions in [cases.json](../tests/acceptance/client-endpoints/cases.json). A result is one of these outcomes:

- **Accepted**: the client sent the request over plain HTTP and returned the stand-in's result.
- **Refused**: the client raised the error shown and didn't send an authenticated request to that endpoint.
- **Unauthenticated**: the client sent the request without an `Authorization` header, so the caller sees the endpoint's `401` response.
- **Not probed**: the suite runs that probe with only the loopback endpoint.

In the error text, `<port>` is the port the run chose and `<tenant>` is the fixture tenant ID.

### Python

The Python clients are [MSAL for Python](https://learn.microsoft.com/entra/msal/python/) 1.40.0, the [Azure Identity client library for Python](https://learn.microsoft.com/python/api/overview/azure/identity-readme) 1.27.1, the Microsoft Graph SDK for Python 1.67.0 with `microsoft-kiota-authentication-azure` 1.19.1, the [Azure Resource Management client library for Python](https://learn.microsoft.com/python/api/overview/azure/mgmt-resource-readme) 26.0.0 with `azure-mgmt-core` 1.6.0 and `azure-core` 1.41.0, and the [Azure Key Vault Secrets client library for Python](https://learn.microsoft.com/python/api/overview/azure/keyvault-secrets-readme) 4.12.0.

| Client | Endpoint | Settings | Loopback | Named host | Error or result |
|---|---|---|---|---|---|
| `msal` | Authority | `ConfidentialClientApplication(authority=<endpoint>/<tenant>, validate_authority=False, instance_discovery=False)` | Refused | Refused | `ValueError: Your given address (http://127.0.0.1:<port>/<tenant>) should consist of an https url with hostname and a minimum of one segment in a path: e.g. https://login.microsoftonline.com/{tenant} ...` |
| `msal` | Authority | `ConfidentialClientApplication(oidc_authority=<endpoint>/<tenant>/v2.0)` | Refused | Not probed | The same `ValueError` for the address `http://127.0.0.1:<port>/<tenant>/v2.0` |
| `msal` | Managed identity, App Service | `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER`, `ManagedIdentityClient(SystemAssignedManagedIdentity())` | Accepted | Accepted | Token received |
| `msal` | Managed identity, IMDS | `AZURE_POD_IDENTITY_AUTHORITY_HOST=<endpoint>`, `ManagedIdentityClient(SystemAssignedManagedIdentity())` | Accepted | Accepted | Token received |
| `azure-identity` | Authority | `ClientSecretCredential(authority=<endpoint>, disable_instance_discovery=True)` | Refused | Refused | `ValueError: 'http://127.0.0.1:<port>' is an invalid authority. The value must be a TLS protected (https) URL.` |
| `azure-identity` | Authority | `AZURE_AUTHORITY_HOST=<endpoint>`, `ClientSecretCredential(disable_instance_discovery=True)` | Refused | Not probed | The same `ValueError` |
| `azure-identity` | Managed identity, App Service | `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER`, `ManagedIdentityCredential()` | Accepted | Accepted | Token received |
| `azure-identity` | Managed identity, IMDS | `AZURE_POD_IDENTITY_AUTHORITY_HOST=<endpoint>`, `ManagedIdentityCredential()` | Accepted | Accepted | Token received |
| `azure-identity` | Managed identity, Cloud Shell | `MSI_ENDPOINT=<endpoint>/msi/cloudshell`, `ManagedIdentityCredential()` | Accepted | Not probed | Token received |
| `msgraph-sdk` | Graph | `GraphRequestAdapter(AzureIdentityAuthenticationProvider(credential, scopes))`, `base_url=<endpoint>/v1.0` | Accepted | Refused | Loopback: user Adele Vance. Named host: `HTTPError: Only https is supported` |
| `azure-mgmt-resource` | Resource Manager | `ResourceManagementClient(credential, subscription, base_url=<endpoint>, credential_scopes=...)` | Refused | Refused | `ServiceRequestError: Bearer token authentication is not permitted for non-TLS protected (non-https) URLs.` |
| `azure-mgmt-resource` | Resource Manager | The same client, with `enforce_https=False` on each call | Accepted | Accepted | Resource group `stand-in-group` |
| `azure-keyvault-secrets` | Key Vault | `SecretClient(<endpoint>, credential, verify_challenge_resource=False)` | Refused | Refused | `ServiceRequestError: Bearer token authentication is not permitted for non-TLS protected (non-https) URLs.` |
| `azure-keyvault-secrets` | Key Vault | The same client, with `enforce_https=False` on `get_secret` | Refused | Not probed | The same `ServiceRequestError` |

### .NET

The .NET clients are [MSAL.NET](https://learn.microsoft.com/entra/msal/dotnet/) 4.93.0, the [Azure Identity client library for .NET](https://learn.microsoft.com/dotnet/api/overview/azure/identity-readme) 1.21.0 with `Azure.Core` 1.64.0, the Microsoft Graph .NET client library 6.12.0 with `Microsoft.Graph.Core` 4.0.1 and `Microsoft.Kiota.Authentication.Azure` 2.0.0, the [Azure Resource Manager client library for .NET](https://learn.microsoft.com/dotnet/api/overview/azure/resourcemanager-readme) 1.14.0, and the [Azure Key Vault Secrets client library for .NET](https://learn.microsoft.com/dotnet/api/overview/azure/security.keyvault.secrets-readme) 4.12.0.

| Client | Endpoint | Settings | Loopback | Named host | Error or result |
|---|---|---|---|---|---|
| `Microsoft.Identity.Client` | Authority | `ConfidentialClientApplicationBuilder.WithAuthority(<endpoint>/<tenant>, validateAuthority: false).WithInstanceDiscovery(false)` | Refused | Refused | `ArgumentException: The authority must use HTTPS scheme.  (Parameter 'authority')` |
| `Microsoft.Identity.Client` | Authority | `ConfidentialClientApplicationBuilder.WithOidcAuthority(<endpoint>/<tenant>/v2.0)` | Refused | Not probed | The same `ArgumentException` |
| `Microsoft.Identity.Client` | Managed identity, App Service | `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER`, `ManagedIdentityApplicationBuilder.Create(ManagedIdentityId.SystemAssigned)` | Accepted | Accepted | Token received |
| `Microsoft.Identity.Client` | Managed identity, IMDS | `AZURE_POD_IDENTITY_AUTHORITY_HOST=<endpoint>`, `ManagedIdentityApplicationBuilder.Create(ManagedIdentityId.SystemAssigned)` | Accepted | Accepted | Token received |
| `Azure.Identity` | Authority | `ClientSecretCredentialOptions { AuthorityHost = <endpoint>, DisableInstanceDiscovery = true }` | Refused | Refused | `ArgumentException: Authority host must be a TLS protected (https) endpoint.` |
| `Azure.Identity` | Authority | `AZURE_AUTHORITY_HOST=<endpoint>`, `ClientSecretCredentialOptions { DisableInstanceDiscovery = true }` | Refused | Not probed | The same `ArgumentException` |
| `Azure.Identity` | Managed identity, App Service | `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER`, `ManagedIdentityCredential(ManagedIdentityId.SystemAssigned)` | Accepted | Accepted | Token received |
| `Azure.Identity` | Managed identity, IMDS | `AZURE_POD_IDENTITY_AUTHORITY_HOST=<endpoint>`, `ManagedIdentityCredential(ManagedIdentityId.SystemAssigned)` | Accepted | Accepted | Token received |
| `Azure.Identity` | Managed identity, Cloud Shell | `MSI_ENDPOINT=<endpoint>/msi/cloudshell`, `ManagedIdentityCredential(ManagedIdentityId.SystemAssigned)` | Accepted | Not probed | Token received |
| `Microsoft.Graph` | Graph | `new GraphServiceClient(credential, scopes, baseUrl: <endpoint>/v1.0)` | Unauthenticated | Unauthenticated | `ODataError: Access token is empty.` |
| `Microsoft.Graph` | Graph | `new GraphServiceClient(new AzureIdentityAuthenticationProvider(credential, allowedHosts: [<host>], ...), <endpoint>/v1.0)` | Accepted | Refused | Loopback: user Adele Vance. Named host: `ArgumentException: Only https is supported` |
| `Azure.ResourceManager` | Resource Manager | `ArmClientOptions { Environment = new ArmEnvironment(<endpoint>, audience) }` | Refused | Refused | `InvalidOperationException: Bearer token authentication is not permitted for non TLS protected (https) endpoints.` |
| `Azure.Security.KeyVault.Secrets` | Key Vault | `new SecretClient(<endpoint>, credential, new SecretClientOptions { DisableChallengeResourceVerification = true })` | Refused | Refused | `InvalidOperationException: Bearer token authentication is not permitted for non TLS protected (https) endpoints.` |

### Azure CLI

The Azure CLI probes run the released `mcr.microsoft.com/azure-cli:2.94.1` image, which contains `msal` 1.39.0, `azure-core` 1.39.0, `azure-mgmt-core` 1.6.0, `azure-mgmt-resource` 24.0.0, and `azure-keyvault-secrets` 4.7.0. Each probe uses its own `AZURE_CONFIG_DIR`. Every probe after the first registers the stand-in as a cloud with `az cloud register --endpoint-resource-manager <endpoint>`, selects it with `az cloud set`, and runs `az config set core.instance_discovery=false`, as [managing clouds with the Azure CLI](https://learn.microsoft.com/cli/azure/manage-clouds-azure-cli) describes. A **recorded account** is a managed identity account that the probe writes to the configuration directory, so a command runs without a sign-in.

| Command | Endpoint | Settings | Loopback | Named host | Error or result |
|---|---|---|---|---|---|
| `az cloud register` | Resource Manager metadata | `--endpoint-resource-manager <endpoint>` | Accepted | Accepted | Cloud registered |
| `az login --service-principal` | Authority | The registered cloud | Refused | Refused | `ValueError: Your given address (http://127.0.0.1:<port>/<tenant>) should consist of an https url with hostname and a minimum of one segment in a path: ...` |
| `az login --identity` | Managed identity, App Service, then Resource Manager | `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER` | Refused | Refused | `ERROR: Bearer token authentication is not permitted for non-TLS protected (non-https) URLs.` |
| `az login --identity` | Managed identity, IMDS, then Resource Manager | `AZURE_POD_IDENTITY_AUTHORITY_HOST=<endpoint>` | Refused | Not probed | The same error |
| `az group show` | Resource Manager | A recorded account, `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER` | Refused | Refused | The same error |
| `az keyvault secret show --id <endpoint>/secrets/stand-in` | Key Vault | A recorded account, `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER` | Refused | Refused | The same error |
| `az rest --url <endpoint>/subscriptions/...` | Resource Manager | A recorded account, `IDENTITY_ENDPOINT=<endpoint>/msi/token`, `IDENTITY_HEADER` | Unauthenticated | Unauthenticated | `ERROR: Unauthorized({"error":{"code":"AuthenticationFailed","message":"Authentication failed. The 'Authorization' header is missing."}})` |

`az login --identity` gets its token from the managed identity endpoint over plain HTTP, and then refuses when it lists subscriptions from Resource Manager.

## Where each client checks the scheme

Each refusal comes from one check in the client's released source. The links point to the source at the commit tagged for each release, and each installed Python file matches the tagged file byte for byte. The .NET assemblies report their source commit in their version, and every commit matches its release tag except MSAL.NET, whose assembly reports `d7cbc6fd0a12c136f822bc38db743ba467bc588e`; its cited file is the same at that commit and at the `4.93.0` tag.

| Check | Clients | Source |
|---|---|---|
| MSAL for Python's `canonicalize` accepts only an `https` authority with a host and a tenant segment. No setting skips it. | `msal` 1.40.0, Azure CLI with `msal` 1.39.0 | [authority.py#L271-L292 at 1.40.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/authority.py#L271-L292), [authority.py#L260-L281 at 1.39.0](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/20fd4d9f541bcdf21f5d371648004b1548b15e63/msal/authority.py#L260-L281) |
| Azure Identity for Python's `normalize_authority` rejects a non-`https` authority, including the value of `AZURE_AUTHORITY_HOST`. | `azure-identity` 1.27.1 | [utils.py#L69-L90](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_internal/utils.py#L69-L90) |
| `azure-core`'s bearer token policy refuses a non-`https` URL unless the request carries `enforce_https=False`. Resource Manager's challenge policy derives from it. | `azure-mgmt-resource` 26.0.0, Azure CLI | [_authentication.py#L73-L85 and its call at L164 in azure-core 1.41.0](https://github.com/Azure/azure-sdk-for-python/blob/d32e9734264a0d7dd8daceba6effc3514a8fffbd/sdk/core/azure-core/azure/core/pipeline/policies/_authentication.py#L73-L85), [_authentication.py#L93-L105 in azure-core 1.39.0](https://github.com/Azure/azure-sdk-for-python/blob/27bf66d7ecfbf25d8a607467e7cd3123c61e4cc5/sdk/core/azure-core/azure/core/pipeline/policies/_authentication.py#L93-L105), [ARMChallengeAuthenticationPolicy in azure-mgmt-core 1.6.0](https://github.com/Azure/azure-sdk-for-python/blob/4e048f89a6e244a530d9d267883403197f7ab78a/sdk/core/azure-mgmt-core/azure/mgmt/core/policies/_authentication.py#L46) |
| The Python Key Vault challenge policy's `_enforce_tls` refuses a non-`https` URL and reads no option, so `enforce_https=False` has no effect. | `azure-keyvault-secrets` 4.12.0, Azure CLI with 4.7.0 | [challenge_auth_policy.py#L50-L56, called at L267 and L314, in 4.12.0](https://github.com/Azure/azure-sdk-for-python/blob/9030ffbf15e91548d736952546a2d881a77f2e36/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_shared/challenge_auth_policy.py#L50-L56), [challenge_auth_policy.py#L39-L41 in 4.7.0](https://github.com/Azure/azure-sdk-for-python/blob/365232a9df78dbe84911fb717e0687d4363495b2/sdk/keyvault/azure-keyvault-secrets/azure/keyvault/secrets/_shared/challenge_auth_policy.py#L39-L41) |
| The Kiota Azure token provider for Python allows `http` only for `localhost`, `127.0.0.1`, `::1`, and `[::1]`. | `msgraph-sdk` 1.67.0 | [azure_identity_access_token_provider.py#L30 and L86-L88](https://github.com/microsoft/kiota-python/blob/38537c0fec2d2754de099aa5652cccf40ce78dc6/packages/authentication/azure/kiota_authentication_azure/azure_identity_access_token_provider.py#L86-L88) |
| MSAL.NET's `AuthorityInfo` rejects a non-`https` authority for every authority type, including `WithOidcAuthority`. | `Microsoft.Identity.Client` 4.93.0 | [AuthorityInfo.cs#L368-L371](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/AppConfig/AuthorityInfo.cs#L368-L371), [MsalErrorMessage.cs#L177](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/MsalErrorMessage.cs#L177) |
| `Azure.Identity` 1.21.0 forwards its credential types to `Azure.Core` 1.64.0, whose `AuthorityHost` setter rejects a non-`https` host. | `Azure.Identity` 1.21.0 | [TypeForwarders.cs#L53](https://github.com/Azure/azure-sdk-for-net/blob/f7400e4471111bf7f2154834022786119acbdd77/sdk/identity/Azure.Identity/src/TypeForwarders.cs#L53), [TokenCredentialOptions.cs#L58](https://github.com/Azure/azure-sdk-for-net/blob/254a1b693af968afee40958e77d0762b44a1b13c/sdk/core/Azure.Core/src/Identity/Credentials/TokenCredentialOptions.cs#L58), [Validations.cs#L53-L55](https://github.com/Azure/azure-sdk-for-net/blob/254a1b693af968afee40958e77d0762b44a1b13c/sdk/core/Azure.Core/src/Identity/Validations.cs#L53-L55) |
| `Azure.Core`'s `BearerTokenAuthenticationPolicy` refuses a non-`https` request, with no option to allow it. `ArmClient` adds that policy to its pipeline. | `Azure.ResourceManager` 1.14.0 | [BearerTokenAuthenticationPolicy.cs#L191-L193](https://github.com/Azure/azure-sdk-for-net/blob/254a1b693af968afee40958e77d0762b44a1b13c/sdk/core/Azure.Core/src/Pipeline/BearerTokenAuthenticationPolicy.cs#L191-L193), [ArmClient.cs#L79](https://github.com/Azure/azure-sdk-for-net/blob/20650984a4054fe812c415898c0593415c97da06/sdk/resourcemanager/Azure.ResourceManager/src/ArmClient.cs#L79) |
| The .NET Key Vault challenge policy refuses a non-`https` request before and after the challenge. | `Azure.Security.KeyVault.Secrets` 4.12.0 | [ChallengeBasedAuthenticationPolicy.cs#L39-L41 and L223-L225](https://github.com/Azure/azure-sdk-for-net/blob/fb1d070c608ad8b8696470024a2bb100e3565142/sdk/keyvault/Azure.Security.KeyVault.Shared/src/ChallengeBasedAuthenticationPolicy.cs#L39-L41) |
| `GraphServiceClient(credential, ...)` passes no allowed hosts, so `Microsoft.Graph.Core` limits tokens to the Microsoft Graph host names. The Kiota provider checks the host first and returns an empty token for any other host, then allows `http` only for loopback names. | `Microsoft.Graph` 6.12.0 | [GraphServiceClient.cs#L46-L50](https://github.com/microsoftgraph/msgraph-sdk-dotnet/blob/318b019e7b6382d6b8e98a6e73ee5660ae271e38/src/Microsoft.Graph/GraphServiceClient.cs#L46-L50), [AzureIdentityAccessTokenProvider.cs#L21-L22 in Microsoft.Graph.Core](https://github.com/microsoftgraph/msgraph-sdk-dotnet-core/blob/b68cd878daf44528f2bc34af61ee4e885e678170/src/Microsoft.Graph.Core/Authentication/AzureIdentityAccessTokenProvider.cs#L21-L22), [AzureIdentityAccessTokenProvider.cs#L70-L91 in Kiota](https://github.com/microsoft/kiota-dotnet/blob/9d99bb1efdf7fb98b6c37dfc9a78ced5b13e321c/src/authentication/azure/AzureIdentityAccessTokenProvider.cs#L70-L91) |
| `az rest` adds a token only to an `https` URL. `az login --identity` reads the tenant from the managed identity token and then lists subscriptions through the `azure-core` policy above. | Azure CLI 2.94.1 | [util.py#L1044](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/util.py#L1044), [_profile.py#L265-L271](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L265-L271) |

The managed identity clients accept plain HTTP because the endpoints they're built for use it: IMDS listens on `http://169.254.169.254` in [Azure Identity for Python](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_credentials/imds.py#L22), [MSAL for Python](https://github.com/AzureAD/microsoft-authentication-library-for-python/blob/58efb896bd5d332d0afc5c74230a1682187a4087/msal/managed_identity.py#L641), and [MSAL.NET](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs#L26).

## What the results mean for Azure Double

Unmodified clients need HTTPS for the authority, Resource Manager, and Key Vault endpoints. Every tested client refuses plain HTTP for them. The one setting that lets a request through, `enforce_https=False` in the Python Resource Manager client, turns off a production security check, and both the [Security value](design/values.md#values) and the [acceptance environment](factory/README.md#acceptance-environment) keep those checks enabled. Managed identity endpoints work over plain HTTP in every tested client. The Azure CLI registers a cloud over plain HTTP, but signs in, calls Resource Manager and Key Vault, and authenticates `az rest` only over HTTPS. Microsoft Graph accepts plain HTTP only on a loopback address. The .NET Graph client created with a credential sends no token to a host outside its Microsoft Graph host list, and it checks the host before the scheme, so HTTPS alone doesn't give that client a token for a host such as `double.test`. These results agree with the [No setup friction value](design/values.md#values): plain HTTP where the client's security checks allow it, and HTTPS otherwise.

The probes don't establish how these clients behave over HTTPS, how the real services respond, or how other client versions and languages behave. A probe that accepts plain HTTP shows that the client sends its request and reads the stand-in's response. The next section shows which of those responses a recorded Azure response confirms.

## How the stand-in answers

The stand-in is [stand_in.py](../tests/acceptance/client-endpoints/python/stand_in.py). It answers only the requests the accepting clients send, and returns a plain-text `404` for any other request, so a client release that starts sending a new request fails its probe. Each response follows a published source or a response recorded from Azure without credentials on 2026-12-12. A response that no recorded Azure run confirms is **open**.

| Request | Response | Source | Checked against Azure |
|---|---|---|---|
| `GET /metadata/endpoints?api-version=2022-09-01` | The recorded cloud metadata document, with `authentication.loginEndpoint` and `resourceManager` set to the stand-in | Recorded from `https://management.azure.com/metadata/endpoints?api-version=2022-09-01`; the Azure CLI reads it in [custom.py#L38](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli/azure/cli/command_modules/cloud/custom.py#L38) and [cloud.py#L254-L290](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/cloud.py#L254-L290) | Yes |
| `GET /metadata/identity/oauth2/token` with `Metadata: true` | Token response with `access_token`, an empty `refresh_token`, `expires_in`, `expires_on`, `not_before`, `resource`, and `token_type` | [IMDS specification 2018-02-01](https://github.com/Azure/azure-rest-api-specs/blob/99aa1b09f5ef59e56dedd40d56a1c76c756afcb5/specification/imds/data-plane/InstanceMetadataService/stable/2018-02-01/imds.json#L113) and the [sample response](https://learn.microsoft.com/entra/identity/managed-identities-azure-resources/how-to-use-vm-token) | Open |
| `GET /msi/token` with `X-IDENTITY-HEADER` | Token response with `access_token`, `expires_on`, `resource`, `token_type`, and `client_id` | [App Service REST endpoint reference](https://learn.microsoft.com/azure/app-service/overview-managed-identity#rest-endpoint-reference) | Open |
| `POST /msi/cloudshell` with `Metadata: true` | The IMDS token response | No public reference. The fields follow the parsers in [Azure Identity for Python](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_internal/managed_identity_client.py#L62) and MSAL.NET | Open |
| `GET /subscriptions/<subscription>/resourcegroups/stand-in-group` without a token | `401` with the recorded `AuthenticationFailed` body and `WWW-Authenticate` header | Recorded from `GET https://management.azure.com/subscriptions?api-version=2022-12-01` without a token. The same request for this resource group returned `404 SubscriptionNotFound`, because the fixture subscription doesn't exist in Azure | Body and header only, on another path |
| The same request with a token | `200` with `id`, `name`, `type`, `location`, and `properties.provisioningState` | [ResourceGroups_Get in resources.json 2025-04-01](https://github.com/Azure/azure-rest-api-specs/blob/99aa1b09f5ef59e56dedd40d56a1c76c756afcb5/specification/resources/resource-manager/Microsoft.Resources/resources/stable/2025-04-01/resources.json#L1062) | Open |
| `GET /v1.0/users/<user>` without a token | `401` with the recorded `InvalidAuthenticationToken` body, which echoes `client-request-id` | Recorded from `GET https://graph.microsoft.com/v1.0/users/<user>` without a token, with and without a `client-request-id` header | Yes |
| The same request with a token | `200` with Example 1's body and the fixture user ID | [Get user, Example 1](https://learn.microsoft.com/graph/api/user-get?view=graph-rest-1.0&tabs=http) | Open |

Every token the stand-in issues is a JWT with the claims in the [access token claims reference](https://learn.microsoft.com/entra/identity-platform/access-token-claims-reference) and a placeholder signature. The `iss` claim has the v1.0 form `https://sts.windows.net/<tenant>/`, as the recorded Entra OpenID configuration shows. The Azure CLI decodes the token's `tid` claim without checking the signature, as [_profile.py#L267-L268](https://github.com/Azure/azure-cli/blob/4e50574c20036bc712cf918e63d211c2a35eb32a/src/azure-cli-core/azure/cli/core/_profile.py#L267-L268) shows.

## Code paths the probes don't reach

These client paths read the response but no probe reaches them, listed with the most commonly used first.

- The Key Vault challenge flow, which reads the `401` response's `WWW-Authenticate` header and checks the challenge resource, runs only after a client accepts the vault URI, so it needs HTTPS.
- `DefaultAzureCredential` in Azure Identity for Python probes IMDS before it requests a token when it runs in a credential chain, as [imds.py#L83-L107](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_credentials/imds.py#L83-L107) shows. The probes create `ManagedIdentityCredential` directly.
- Azure Identity for Python sets an early refresh time when a token's lifetime is at least two hours, as [managed_identity_client.py#L75-L78](https://github.com/Azure/azure-sdk-for-python/blob/213c45ae6c142c67b527d18ffa34ab79aa9d5b95/sdk/identity/azure-identity/azure/identity/_internal/managed_identity_client.py#L75-L78) shows. The stand-in's tokens last 3,599 seconds.
- MSAL.NET's IMDS probe sends a request without the `Metadata` header and treats a `400` response as an available endpoint, as [ImdsManagedIdentitySource.cs#L252-L335](https://github.com/AzureAD/microsoft-authentication-library-for-dotnet/blob/a7bf1f70e8c3292c0d3eff38595190dc33570b90/src/client/Microsoft.Identity.Client/ManagedIdentity/ImdsManagedIdentitySource.cs#L252-L335) shows. The probes' token requests don't run it: the stand-in log has no IMDS request without that header.

## Run the probes

The probes run as the [cargo xtask client-endpoints](xtask.md#cargo-xtask-client-endpoints) development task on Linux or macOS and need [Podman](https://podman.io/) and `sh` on `PATH`. A run builds a Python image and a .NET image from released packages, pulls the Azure CLI image, and then starts a Podman pod with no network. Inside the pod, the stand-in listens on `127.0.0.1`, the name `double.test` resolves to the same address, and a boundary check confirms that the stand-in is reachable and Resource Manager isn't. The diagram shows the pod and its one permitted connection target.

```mermaid
graph LR
    subgraph pod["Podman pod with no network"]
        standin["Stand-in on 127.0.0.1"]
        boundary["Boundary check"]
        python["Python probes"]
        dotnet[".NET probes"]
        cli["Azure CLI probes"]
    end
    arm["management.azure.com"]
    boundary -->|connects| standin
    boundary -.->|connection fails| arm
    python -->|plain HTTP| standin
    dotnet -->|plain HTTP| standin
    cli -->|plain HTTP| standin
```

1. From the repository root, run the suite:

   ```sh
   cargo xtask client-endpoints
   ```

   To install packages from a different Python package index or NuGet source, pass `--pip-index-url` or `--nuget-source`. These options, like `--build-option`, take effect only when the run builds an image, so a run that reuses an unchanged image ignores them. Pass `--build-option` to add an option to each `podman build` command, once for each option, and `--output-directory` to choose where the run writes its files. By default, the run writes them to a new directory under the system temporary directory. An empty value means the same as leaving the option out, and a value that starts with `--` is refused, except after `--build-option`.

2. Check the last line. A passing run prints `All 60 probes matched cases.json, and every client reported the expected versions.` and exits with status 0. A failing run prints a `FAIL` line for each probe or version that differs from [cases.json](../tests/acceptance/client-endpoints/cases.json) and exits with status 1. Any other failure, such as an image that doesn't build, a failed boundary check, or a JSON line from a suite that is neither a probe result nor a version report, prints the reason and exits with status 1.

3. Read the output directory for detail. After a complete run, it holds `results.json` with each probe's outcome and detail, one log per suite, `boundary.log`, `stand-in.log` with one line for each request the stand-in received, and the `hosts` file the containers mount. A run that stops early, from a failure or from Ctrl+C, can leave any files it already wrote, and the log of the step it stopped in can be partial or empty. Which files exist depends on when it stopped.

This run used the default package sources on macOS, with Podman 6.2.1 running an arm64 Linux virtual machine:

```console
$ cargo xtask client-endpoints --output-directory <output directory>
Building localhost/client-endpoints-python:c71cb5b0e7dc
Building localhost/client-endpoints-dotnet:17317b42c1a3
Boundary: stand-in reachable
Boundary: management.azure.com unreachable: gaierror
Boundary: 4.150.240.10 unreachable: OSError
Running python probes
Running dotnet probes
Running azure-cli probes

Probe                                                                  Expected        Outcome         Match
-----                                                                  --------        -------         -----
python-msal.authority.loopback                                         refused         refused          True
python-msal.authority.named                                            refused         refused          True
...
azure-cli.rest-seeded-account.named                                    unauthenticated unauthenticated  True
azure-cli.managed-identity-login-imds.loopback                         refused         refused          True


azure-cli: azure-cli 2.94.1, azure-core 1.39.0, azure-keyvault-secrets 4.7.0, azure-mgmt-core 1.6.0, azure-mgmt-resource 24.0.0, msal 1.39.0
dotnet: Azure.Core 1.64.0+254a1b693af968afee40958e77d0762b44a1b13c, Azure.Identity 1.21.0+f7400e4471111bf7f2154834022786119acbdd77, Azure.ResourceManager 1.14.0+20650984a4054fe812c415898c0593415c97da06, Azure.Security.KeyVault.Secrets 4.12.0+fb1d070c608ad8b8696470024a2bb100e3565142, Microsoft.Graph 6.12.0+318b019e7b6382d6b8e98a6e73ee5660ae271e38, Microsoft.Graph.Core 4.0.1+b68cd878daf44528f2bc34af61ee4e885e678170, Microsoft.Identity.Client 4.93.0+d7cbc6fd0a12c136f822bc38db743ba467bc588e, Microsoft.Kiota.Authentication.Azure 2.0.0+9d99bb1efdf7fb98b6c37dfc9a78ced5b13e321c
python: azure-core 1.41.0, azure-identity 1.27.1, azure-keyvault-secrets 4.12.0, azure-mgmt-core 1.6.0, azure-mgmt-resource 26.0.0, microsoft-kiota-authentication-azure 1.19.1, msal 1.40.0, msgraph-core 1.5.2, msgraph-sdk 1.67.0
Results: <output directory>
All 60 probes matched cases.json, and every client reported the expected versions.
$ echo $?
0
```

The run tags each image with a hash of its build directory, so a later run reuses an unchanged image. The pod's name includes an ID unique to the run. The run keeps the ID that Podman gives the pod when the run creates it, and it removes only the pod with that ID. When creating the pod fails, the run removes nothing.

After the probes, whether they pass or fail, the run asks Podman to remove the pod. When Podman refuses, the run reports the refusal and exits with status 1. The run doesn't check afterward that the pod is gone.

When Ctrl+C stops the run, cleanup is best effort. A watcher process asks Podman to remove the pod after it receives the pod's ID from the run. If Ctrl+C arrives before the watcher receives the pod ID, the pod can remain. The run has already exited, so nothing reports a refusal. After an interrupted run, check `podman pod ls`. Other runs, including runs in progress, use the same `client-endpoints-` prefix, so confirm that a pod belongs to that run before you remove it by hand.

## Change a client version

1. Change the version in [requirements.txt](../tests/acceptance/client-endpoints/python/requirements.txt) for Python, which pins every dependency and is checked by `pip check` during the image build. For .NET, change [ClientProbes.csproj](../tests/acceptance/client-endpoints/dotnet/ClientProbes.csproj) and regenerate `packages.lock.json` with `dotnet restore --force-evaluate`, because the image restores in locked mode. The Azure CLI has no package list: its `azure-cli` version in `cases.json` selects the image.
2. Change the matching entries under `versions` in `cases.json`. For the Azure CLI, also change the versions of the libraries the new image contains.
3. Run the suite. A probe whose outcome changes prints a `FAIL` line with the new outcome and detail.
4. Find the check in the new release's tagged source, change the probe's `expect` and `detail` in `cases.json`, and update the tables and links on this page.
