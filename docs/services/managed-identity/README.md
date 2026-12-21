# Managed identities for Azure resources

The managed identity provider gives unchanged applications local token endpoints for development and testing. It serves the Azure Instance Metadata Service (IMDS) path and the App Service path on the managed identity listener, and it issues signed tokens through the local Microsoft Entra ID authority.

## Configure a host identity

Import a tenant containing managed identity service principals, then configure the host through the management API. The configuration has one tenant ID, one system-assigned service principal object ID, and a list of user-assigned service principal object IDs. Replacing the configuration uses the returned `ETag` in `If-Match`.

The configuration is Azure Double setup data, not an Azure API. The service validates that every assigned object is a managed identity service principal in the configured tenant. A request without `client_id` selects `systemAssigned`; a request with `client_id` selects the assigned user identity whose `appId` matches it.

## Token endpoints

The provider serves `GET /metadata/identity/oauth2/token` with `Metadata: true` and `GET /MSI/token` with `X-IDENTITY-HEADER`. The listener checks those headers before the provider runs. IMDS requests use `api-version=2018-02-01`; App Service requests use `api-version=2019-08-01`. Both endpoints require `resource` and return the signed access token and documented response fields as JSON strings.

Without a host identity configuration, a token request that passes the listener's header check returns HTTP 400 with string `error` and `error_description` fields, following the [IMDS HTTP response reference](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token#http-response-reference).

The authority signs version 1.0 access tokens with the tenant's issuer and publishes the matching signing key through its local OpenID Connect metadata. A resource can validate the signature, issuer, audience, and lifetime without an outbound request. Azure Double runs both paths on the managed identity listener, including the local App Service demonstration endpoint.

## Specification operations

The selected token endpoints come from Microsoft Learn and released client sources. The service page does not pin a REST specification because the selected sources do not define a specification operation for the complete IMDS path or the App Service path. The provider therefore marks both routes with no `operation`.

<!-- operations:start -->
<!-- operations:end -->

## Supported client cases

The acceptance suite runs Azure.Identity 1.21.0 with MSAL.NET 4.93.0 and azure-identity 1.27.1 with MSAL Python 1.40.0. It covers system-assigned and client-ID-selected user-assigned identities through IMDS, system-assigned App Service acquisition, wrong-header rejection, local token validation with Microsoft.IdentityModel.JsonWebTokens 8.23.0, PyJWT 2.15.1, and Key Vault SecretClient 4.12.0 acceptance.

The behavior follows the [Microsoft Learn managed identity token documentation](https://learn.microsoft.com/en-us/entra/identity/managed-identities-azure-resources/how-to-use-vm-token), the [App Service managed identity endpoint reference](https://learn.microsoft.com/en-us/azure/app-service/overview-managed-identity#rest-endpoint-reference), and the released client sources recorded by the factory run.
