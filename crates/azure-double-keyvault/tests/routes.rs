//! Route declarations, separate from service behavior evidence.

use azure_double_keyvault::KeyVault;
use azure_double_provider::Provider;

#[test]
fn declares_secret_lifecycle_routes() {
    let provider = KeyVault::default();
    let routes = provider.routes();

    for route in [
        "set-secret",
        "get-secret",
        "get-secret-version",
        "update-secret",
        "list-secrets",
        "list-secret-versions",
        "delete-secret",
        "backup-secret",
        "restore-secret",
        "list-deleted",
        "get-deleted",
        "recover-secret",
        "purge-secret",
    ] {
        assert!(routes.iter().any(|candidate| candidate.id == route));
    }

    assert!(
        routes
            .iter()
            .any(|route| { route.id == "update-secret" && route.path == "/secrets/{name}/" })
    );

    // `get-secret`'s trailing-slash route is not justified by `Azure.Security.KeyVault.Secrets`
    // 4.12.0 (its `RestClient.CreateGetSecretRequest` appends a version segment only
    // `if (secretVersion != null)`), but the pinned `azure-keyvault-secrets` 4.12.0 Python client
    // does send it: `SecretClient.get_secret` passes `secret_version=version or ""`, and the
    // generated `build_key_vault_get_secret_request` always formats
    // `_url = "/secrets/{secret-name}/{secret-version}"`, collapsing an unset version to a literal
    // trailing slash. Keep the route for that client's "get latest version" call.
    assert!(
        routes
            .iter()
            .any(|route| { route.id == "get-secret" && route.path == "/secrets/{name}/" })
    );
}
