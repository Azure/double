//! A cache behind a reader-writer lock, the C# `ReaderWriterLockSlim` habit.
// expect-lint: clippy::disallowed_types

use std::collections::BTreeMap;
use std::sync::RwLock;

/// Settings that many readers share.
#[derive(Debug, Default)]
pub struct SettingsCache {
    /// The settings by name.
    pub entries: RwLock<BTreeMap<String, String>>,
}
