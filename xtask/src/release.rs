//! What a release of Azure Double ships. Every task that builds or describes a
//! release reads these lists, so the release archive and its third-party
//! notices cover the same executables and targets.

/// The packages whose executables a release ships.
pub const PACKAGES: [&str; 1] = ["azure-double"];

/// The targets a release builds the executables for.
pub const TARGETS: [&str; 1] = ["x86_64-unknown-linux-gnu"];
