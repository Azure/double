//! The version that the executable under test reports in `--version` and `/api/status`.
//! `cargo xtask package` sets `AZURE_DOUBLE_VERSION` to the build's identity, and Cargo builds
//! the tests with the same environment as the executable. Without it, the executable reports
//! the manifest's version with `-dev`, or a stamped pre-release such as `0.1.0-next.3` as it is.

pub fn build_version() -> String {
    match option_env!("AZURE_DOUBLE_VERSION") {
        Some(version) => version.to_owned(),
        None if env!("CARGO_PKG_VERSION_PRE").is_empty() => {
            format!("{}-dev", env!("CARGO_PKG_VERSION"))
        }
        None => env!("CARGO_PKG_VERSION").to_owned(),
    }
}