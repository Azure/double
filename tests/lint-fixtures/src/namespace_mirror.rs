//! A namespace mirrored as nested modules, such as `storage::storage`.
// expect-lint: clippy::module_inception

/// Names in the namespace.
pub mod namespace_mirror {
    /// A container name.
    #[derive(Debug)]
    pub struct ContainerName(pub String);
}
