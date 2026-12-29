//! Feature flags for Azure Double functionality in preview.
//!
//! [`FLAGS`] declares every flag once: its name, what it guards, the version that added it, the
//! version that turned it on by default, if any, and the version by which it and the code it
//! guards must be gone. Everything that lists, reads, or checks flags reads this declaration.
//! [Feature flags](https://github.com/Azure/double/blob/main/docs/design/feature-flags.md)
//! describes the lifetime rule that [`cargo xtask flags`](https://github.com/Azure/double/blob/main/docs/xtask.md#cargo-xtask-flags)
//! enforces against the workspace version.
//!
//! [`Flags`] holds whether each flag is on in one running instance, and keeps each flag in an
//! `azure-double-state` store. A flag starts on
//! when the declaration says it's on by default, and a test can turn it on or off at run time.
//! Code reads a flag with [`Flags::is_on`] and names it with a string literal, which is how
//! `cargo xtask flags` finds each read.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use azure_double_provider::registry::Handle;
use azure_double_state::{Precondition, Store};

/// The instance's one flag store, supplied by the platform to services that need it.
pub const FEATURE_FLAGS: Handle<Flags> = Handle::new("flags.instance");

/// A release version, `MAJOR.MINOR.PATCH`.
///
/// Versions compare numerically by major version, then minor version, then patch version, so
/// `0.10.0` is later than `0.9.3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseVersion {
    /// The major version.
    pub major: u64,
    /// The minor version.
    pub minor: u64,
    /// The patch version.
    pub patch: u64,
}

impl ReleaseVersion {
    /// Creates the version `major.minor.patch`.
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The declaration of one feature flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flag {
    /// The flag's name: lowercase ASCII letters, digits, and hyphens, starting with a letter.
    pub name: &'static str,
    /// What the flag guards, in one or two sentences.
    pub description: &'static str,
    /// The workspace version when the flag was added.
    pub added: ReleaseVersion,
    /// The workspace version when the flag turned on by default, or `None` while it's off by
    /// default.
    pub on_by_default: Option<ReleaseVersion>,
    /// The version by which the flag and the code it guards are removed. `cargo xtask flags`
    /// fails once the workspace version reaches it.
    pub remove_by: ReleaseVersion,
}

/// The name of the test flag, which guards no functionality.
pub const TEST: &str = "test";

/// Every feature flag, declared once.
pub const FLAGS: &[Flag] = &[Flag {
    name: TEST,
    description: "Guards no functionality. Tests and people turn it on and off to try the flag system.",
    added: ReleaseVersion::new(0, 1, 0),
    on_by_default: None,
    remove_by: ReleaseVersion::new(1, 0, 0),
}];

/// Whether each declared flag is on in one running instance.
///
/// Every clone reads and changes the same flag values and versions. Each call to [`Flags::new`]
/// starts a separate store with independent values and versions. Each flag is one entry in an
/// `azure-double-state` store, so a change can require the version its caller last read, and no
/// change takes a lock.
///
/// # Examples
///
/// Turn the test flag on at the version just read. A second change at that old version fails and
/// changes nothing.
///
/// ```
/// use azure_double_flags::{FlagError, Flags, TEST};
///
/// let flags = Flags::new();
/// let reader = flags.clone();
/// let read = flags.get(TEST).expect("the test flag is declared");
/// assert!(!read.on);
///
/// let changed = flags.set(TEST, true, Some(read.version))?;
/// assert!(reader.is_on("test"));
///
/// let stale = flags.set(TEST, false, Some(read.version));
/// assert_eq!(stale, Err(FlagError::Stale { current: changed.version }));
/// # Ok::<(), FlagError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Flags {
    declared: &'static [Flag],
    store: Arc<Store<bool>>,
}

/// One flag's declaration, whether it's on, and the version of that state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagState {
    /// The flag's declaration.
    pub flag: &'static Flag,
    /// Whether the flag is on.
    pub on: bool,
    /// The version of the flag's state, which a later change can require.
    pub version: u64,
}

/// Why a change to a flag changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagError {
    /// No flag has the name.
    Undeclared,
    /// The change required a version the flag no longer has.
    Stale {
        /// The flag's version when the change checked it.
        current: u64,
    },
}

impl fmt::Display for FlagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undeclared => f.write_str("no flag has that name"),
            Self::Stale { current } => write!(f, "the flag is at version {current}"),
        }
    }
}

impl Error for FlagError {}

impl Default for Flags {
    fn default() -> Self {
        Self::new()
    }
}

impl Flags {
    /// Creates the flags of [`FLAGS`], each on when it's on by default.
    #[must_use]
    pub fn new() -> Self {
        Self::declared(FLAGS)
    }

    fn declared(declared: &'static [Flag]) -> Self {
        let store = Store::new();
        for flag in declared {
            // `cargo xtask flags` refuses a name declared twice, so each write is the first.
            let _ = store.put(
                flag.name,
                flag.on_by_default.is_some(),
                Precondition::Absent,
            );
        }
        Self {
            declared,
            store: Arc::new(store),
        }
    }

    /// Returns whether the flag `name` is on.
    ///
    /// Name the flag with a string literal, such as `flags.is_on("test")`, so `cargo xtask flags`
    /// finds the read. A name that no flag has is off.
    #[must_use]
    pub fn is_on(&self, name: &str) -> bool {
        self.store.get(name).is_some_and(|entry| *entry.value)
    }

    /// Returns the state of the flag `name`, or `None` when no flag has that name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<FlagState> {
        self.declared
            .iter()
            .find(|flag| flag.name == name)
            .and_then(|flag| self.state(flag))
    }

    /// Returns the state of every flag, in the order of the declaration.
    #[must_use]
    pub fn list(&self) -> Vec<FlagState> {
        self.declared
            .iter()
            .filter_map(|flag| self.state(flag))
            .collect()
    }

    /// Turns the flag `name` on or off and returns its new state.
    ///
    /// Without `if_match`, the change applies at any version, because every flag always exists.
    /// With it, the change applies only while the flag is at that version.
    ///
    /// # Errors
    ///
    /// Returns [`FlagError::Undeclared`] when no flag has the name, and [`FlagError::Stale`]
    /// when the flag isn't at the version `if_match` requires. The flag is then unchanged.
    pub fn set(&self, name: &str, on: bool, if_match: Option<u64>) -> Result<FlagState, FlagError> {
        let flag = self
            .declared
            .iter()
            .find(|flag| flag.name == name)
            .ok_or(FlagError::Undeclared)?;
        let precondition = if_match.map_or(Precondition::Exists, |version| {
            Precondition::Matches(azure_double_state::Version::new(version))
        });
        let version = self
            .store
            .put(flag.name, on, precondition)
            .map_err(|failed| FlagError::Stale {
                current: failed.current.map_or(0, azure_double_state::Version::get),
            })?;
        Ok(FlagState {
            flag,
            on,
            version: version.get(),
        })
    }

    fn state(&self, flag: &'static Flag) -> Option<FlagState> {
        self.store.get(flag.name).map(|entry| FlagState {
            flag,
            on: *entry.value,
            version: entry.version.get(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    const FIXTURE: &[Flag] = &[
        Flag {
            name: "preview-off",
            description: "A fixture flag that is off by default.",
            added: ReleaseVersion::new(0, 3, 0),
            on_by_default: None,
            remove_by: ReleaseVersion::new(0, 6, 0),
        },
        Flag {
            name: "preview-on",
            description: "A fixture flag that is on by default.",
            added: ReleaseVersion::new(0, 3, 0),
            on_by_default: Some(ReleaseVersion::new(0, 4, 0)),
            remove_by: ReleaseVersion::new(0, 6, 0),
        },
    ];

    #[test]
    fn versions_compare_numerically_by_major_then_minor_then_patch() {
        assert!(ReleaseVersion::new(0, 10, 0) > ReleaseVersion::new(0, 9, 3));
        assert!(ReleaseVersion::new(1, 0, 0) > ReleaseVersion::new(0, 99, 99));
        assert!(ReleaseVersion::new(0, 4, 1) > ReleaseVersion::new(0, 4, 0));
        assert_eq!(ReleaseVersion::new(0, 10, 2).to_string(), "0.10.2");
    }

    #[test]
    fn each_flag_starts_as_the_declaration_says() {
        let flags = Flags::declared(FIXTURE);

        assert!(!flags.is_on("preview-off"));
        assert!(flags.is_on("preview-on"));
        let listed: Vec<(&str, bool)> = flags
            .list()
            .iter()
            .map(|state| (state.flag.name, state.on))
            .collect();
        assert_eq!(listed, [("preview-off", false), ("preview-on", true)]);
    }

    #[test]
    fn the_declaration_has_only_the_test_flag() {
        let flags = Flags::new();

        let names: Vec<&str> = flags.list().iter().map(|state| state.flag.name).collect();
        assert_eq!(names, [TEST]);
        assert!(!flags.is_on(TEST));
    }

    #[test]
    fn a_change_reaches_every_clone() {
        let flags = Flags::declared(FIXTURE);
        let reader = flags.clone();

        let off = flags
            .set("preview-on", false, None)
            .expect("the flag is declared");
        assert!(!reader.is_on("preview-on"));
        assert_eq!(reader.get("preview-on"), Some(off));

        let on = flags
            .set("preview-off", true, None)
            .expect("the flag is declared");
        assert!(reader.is_on("preview-off"));
        assert!(on.version > off.version);
    }

    #[test]
    fn a_change_at_a_stale_version_changes_nothing() {
        let flags = Flags::declared(FIXTURE);
        let read = flags.get("preview-off").expect("the flag is declared");
        let changed = flags
            .set("preview-off", true, Some(read.version))
            .expect("the flag is at the version read");

        let stale = flags.set("preview-off", false, Some(read.version));

        assert_eq!(
            stale,
            Err(FlagError::Stale {
                current: changed.version
            })
        );
        assert_eq!(flags.get("preview-off"), Some(changed));
    }

    #[test]
    fn an_undeclared_flag_is_off_and_refuses_a_change() {
        let flags = Flags::declared(FIXTURE);

        assert!(!flags.is_on("no-such-flag"));
        assert_eq!(flags.get("no-such-flag"), None);
        assert_eq!(
            flags.set("no-such-flag", true, None),
            Err(FlagError::Undeclared)
        );
        assert!(!flags.is_on("no-such-flag"));
    }

    /// Every change is one compare-and-swap in the store, so of the changes that require the same
    /// version, exactly one applies, however the threads interleave.
    #[test]
    fn of_concurrent_changes_at_one_version_exactly_one_applies() {
        let flags = Flags::declared(FIXTURE);
        let read = flags.get("preview-off").expect("the flag is declared");

        let results: Vec<Result<FlagState, FlagError>> = thread::scope(|scope| {
            let changes: Vec<_> = (0..8)
                .map(|index| {
                    let flags = flags.clone();
                    scope
                        .spawn(move || flags.set("preview-off", index % 2 == 0, Some(read.version)))
                })
                .collect();
            changes
                .into_iter()
                .map(|change| change.join().expect("the change doesn't panic"))
                .collect()
        });

        let applied: Vec<&FlagState> = results
            .iter()
            .filter_map(|result| result.as_ref().ok())
            .collect();
        assert_eq!(applied.len(), 1, "{results:?}");
        let current = applied[0].version;
        assert!(
            results
                .iter()
                .filter(|result| result.is_err())
                .all(|result| *result == Err(FlagError::Stale { current })),
            "{results:?}"
        );
        assert_eq!(flags.get("preview-off"), Some(*applied[0]));
    }
}
