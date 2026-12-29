//! The `compute-microsoft-compute` provider for Azure Double.
//!
//! Registration declares the service before its build. It serves no route, so a request
//! for it is answered `501` until the build adds its routes.

use azure_double_provider::registry::{Built, Declaration};

/// The service's short name in `docs/services/services.yaml`.
const NAME: &str = "compute-microsoft-compute";

/// The service's one-line summary.
const SUMMARY: &str = "Azure Compute (Microsoft.Compute).";

/// The service `compute-microsoft-compute`. It serves no route.
#[must_use]
pub fn declaration() -> Declaration {
    Declaration::new(NAME, SUMMARY, |_| Ok(Built::new()))
}
