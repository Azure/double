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
}
