//! What a release of Azure Double ships. Every task that builds or describes a
//! release reads these lists, so the release archives and their third-party
//! notices cover the same executables and targets.

/// The packages whose executables a release ships.
pub const PACKAGES: [&str; 1] = ["azure-double"];

/// The Linux x86-64 target whose executable links musl statically, so it needs no C library on
/// the machine that runs it.
pub const STATIC_TARGET: &str = "x86_64-unknown-linux-musl";

/// The Linux arm64 target, whose executable also links musl statically. An arm64 Linux machine
/// builds it.
pub const STATIC_ARM64_TARGET: &str = "aarch64-unknown-linux-musl";

/// The targets a release builds the executables for: the static Linux targets, whose builds each
/// write an installer and an archive.
pub const STATIC_TARGETS: [&str; 2] = [STATIC_TARGET, STATIC_ARM64_TARGET];

/// The macOS target, for Macs with Apple silicon.
pub const MACOS_TARGET: &str = "aarch64-apple-darwin";

/// The Windows target. Its executable links the C runtime statically, so it runs on a machine
/// without the Visual C++ redistributable.
pub const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";

/// The targets outside Linux that a release builds the executables for, each on a machine of its
/// operating system. Each build writes an archive, and no installer.
pub const NATIVE_TARGETS: [&str; 2] = [MACOS_TARGET, WINDOWS_TARGET];

/// The targets of a release, in the order `SHA256SUMS` lists their files. The merge takes one
/// directory for each.
pub const RELEASE_TARGETS: [&str; STATIC_TARGETS.len() + NATIVE_TARGETS.len()] = {
    let [x86_64, arm64] = STATIC_TARGETS;
    let [macos, windows] = NATIVE_TARGETS;
    [x86_64, arm64, macos, windows]
};

/// The Linux target that `cargo xtask package` builds by default. Its executable links the build
/// machine's GNU C library, so it needs no musl tools to build and runs where it was built.
pub const LOCAL_TARGET: &str = "x86_64-unknown-linux-gnu";

/// Every target that `cargo xtask package` builds: the local target and the release targets. The
/// notices cover the crates that any of them links, so they hold for every build of the task.
pub const BUILD_TARGETS: [&str; RELEASE_TARGETS.len() + 1] = {
    let [x86_64, arm64, macos, windows] = RELEASE_TARGETS;
    [LOCAL_TARGET, x86_64, arm64, macos, windows]
};

/// Whether `text` is a release version: three numbers separated by dots, such as `1.2.3`, each
/// without a leading zero unless it is `0`, optionally followed by a pre-release, such as
/// `1.2.3-rc.1` or `0.1.0-next.14`. The pre-release is `-` and dot-separated identifiers of ASCII
/// letters, digits, and hyphens, and a numeric identifier has no leading zero. Build metadata,
/// such as `+build.1`, isn't part of a release version.
pub fn is_version(text: &str) -> bool {
    let (core, pre_release) = match text.split_once('-') {
        Some((core, pre_release)) => (core, Some(pre_release)),
        None => (text, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| is_number(part))
        && pre_release.is_none_or(|pre_release| {
            pre_release.split('.').all(|identifier| {
                !identifier.is_empty()
                    && identifier
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    && (!identifier.bytes().all(|byte| byte.is_ascii_digit())
                        || is_number(identifier))
            })
        })
}

/// Whether `text` is the version of a build: a release version, as [`is_version`] reads it,
/// optionally followed by build metadata, such as `0.1.0-dev+0123456789ab.dirty`. The build
/// metadata is `+` and dot-separated identifiers of ASCII letters, digits, and hyphens.
pub fn is_build_version(text: &str) -> bool {
    let (version, metadata) = match text.split_once('+') {
        Some((version, metadata)) => (version, Some(metadata)),
        None => (text, None),
    };
    is_version(version)
        && metadata.is_none_or(|metadata| {
            metadata.split('.').all(|identifier| {
                !identifier.is_empty()
                    && identifier
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        })
}

/// Whether `text` is a number without a leading zero, unless it is `0`.
fn is_number(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text.len() == 1 || !text.starts_with('0'))
}

#[cfg(test)]
mod tests {
    use super::{is_build_version, is_version};

    #[test]
    fn accepts_three_numbers_and_an_optional_pre_release() {
        for version in [
            "0.1.0",
            "1.2.3",
            "10.20.30",
            "1.2.3-rc.1",
            "0.1.0-next.14",
            "1.0.0-alpha-1.x",
            "1.0.0-0",
        ] {
            assert!(is_version(version), "{version} is a version");
        }
        for text in [
            "",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.x",
            "01.2.3",
            "1..3",
            "1.2.3-",
            "1.2.3-rc..1",
            "1.2.3-rc.01",
            "1.2.3-rc_1",
            "1.2.3+build.1",
            "1.2.3-rc.1+build.1",
            "1.2-rc.1",
        ] {
            assert!(!is_version(text), "{text:?} is not a version");
        }
    }

    #[test]
    fn a_build_version_may_carry_build_metadata() {
        for version in [
            "0.1.0",
            "0.1.0-next.14",
            "0.1.0-dev",
            "0.1.0-dev+0123456789ab",
            "0.1.0-dev+0123456789ab.dirty",
            "1.2.3+build-1.01",
        ] {
            assert!(is_build_version(version), "{version} is a build version");
        }
        for text in [
            "",
            "v0.1.0",
            "0.1.0+",
            "0.1.0-dev+abc..dirty",
            "0.1.0-dev+abc+def",
            "0.1.0-dev+abc_1",
            "0.1+abc",
        ] {
            assert!(!is_build_version(text), "{text:?} is not a build version");
        }
    }
}
