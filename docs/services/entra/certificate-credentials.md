# Sign in with a certificate

[Microsoft Entra ID authority](README.md) / Sign in with a certificate

Register a test certificate for an application, get application tokens with it, and pass them to another Azure Double service.

An application that authenticates with a certificate over HTTPS uses two separate certificates. The listener's certificate, the authority's leaf from the installation root or one from `--host-certificate` as [Serve a listener over HTTPS](../../start-azure-double.md#serve-a-listener-over-https) describes, proves the authority's endpoint to the browser and the application, and both verify it.

The application's certificate in `keyCredentials` proves the application to the token endpoint: the application signs a client assertion with its own private key, and the authority checks the signature with the registered public certificate. Keep the two keys separate, and keep the private key in the test client process.

The [Contoso Expenses sample](../../samples/contoso-dotnet.md) runs the whole browser flow in a dev container and redeems the code with a client secret. To use a certificate there instead, register its public certificate in `keyCredentials` and give the application the certificate and private key in place of the secret.

## Register the certificate

1. [Import a tenant](seed.md#import-a-certificate) with the application's public certificate in `keyCredentials`. Set `type` to `AsymmetricX509Cert`, `usage` to `Verify`, and `key` to the base64-encoded DER certificate.
2. Import a service principal for the application and one for the resource. Include the resource identifier in the resource's `servicePrincipalNames`.
3. Start Azure Double with an HTTPS authority, such as `--authority-origin https://localhost:0`. If you limit the services with `--service`, include `authority`.

## Connect a released client

### .NET

**Sample:** [`test_dotnet_certificate_client_credentials`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L17) gets a token with [`ClientCertificateCredential`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.clientcertificatecredential) from `Azure.Identity` 1.21.0, and sets and reads a secret in Key Vault. Run it with [`cargo xtask acceptance-suite key-vault`](../../xtask.md#cargo-xtask-acceptance-suite) on Linux with Podman.

**Configure the client.** Create the credential with the tenant ID, the application's `appId`, and the test certificate with its private key. Set [`ClientCertificateCredentialOptions.AuthorityHost`](https://learn.microsoft.com/en-us/dotnet/api/azure.identity.tokencredentialoptions.authorityhost) to `endpoints.authority` from the startup output. Leave instance discovery on. Pass the credential to the resource client.

**What the sample does:**

1. Creates a throwaway certificate for the run.
2. Imports a tenant whose application registers only the public certificate, with a service principal for the application and one for the vault with the vault's audience in `servicePrincipalNames`.
3. [Configures the vault](../key-vault/connect.md#configure-the-vault) with the local authority and grants the application `set` and `get`. Key Vault trusts the authority's certificate through the installation root, with no vault certificate setting.
4. Creates a `SecretClient` with the credential, sets a secret, and reads it back.
5. Checks that every request to the authority is a successful token request.

[`test_dotnet_unregistered_certificate`](../../../tests/acceptance/key-vault/dotnet/Certificates.cs#L53) signs in with a certificate that the application doesn't register, and gets HTTP 401 with `invalid_client` and [error code 700027](https://learn.microsoft.com/en-us/entra/identity-platform/reference-error-codes).

Azure.Identity 1.21.0 uses MSAL.NET 4.90.0. Its instance discovery request gets no response because the suite permits only loopback connections, and MSAL.NET continues without network metadata. A successful request therefore doesn't establish authority validation, as [Differences from Azure](differences.md#certificate-credentials) describes.

### Python

[`CertificateCredential`](https://learn.microsoft.com/en-us/python/api/azure-identity/azure.identity.certificatecredential) from azure-identity 1.27.1 with MSAL for Python 1.40.0 gets no token offline, as [`test_python_certificate_needs_instance_discovery`](../../../tests/acceptance/key-vault/run.py#L1014) shows. The client stops before it sends an authenticated request to the vault. [Differences from Azure](differences.md#certificate-credentials) describes why.

[Client assertions](operations.md#client-assertions) gives the assertion forms the token endpoint accepts.
